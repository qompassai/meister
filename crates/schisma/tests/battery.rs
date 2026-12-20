//! The schisma battery: half validation (the mechanism does what
//! the design says), half adversarial (bounds hold against hostile
//! or broken input — oversize events, deep JSON, panicking probes,
//! duplicate registrations).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use schisma::checks::{CheckResult, Outcome};
use schisma::json::JsonValue;
use schisma::{Check, Error, Evaluation, Expect, Registry, Retention, Store};

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("schisma-test-{}-{tag}-{n}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn ok_probe(value: JsonValue) -> impl Fn() -> schisma::Result<JsonValue> {
    move || Ok(value.clone())
}

// ---------------------------------------------------------------- json

#[test]
fn v_json_roundtrip_is_deterministic_and_sorted() {
    let value = JsonValue::object(vec![
        ("b", JsonValue::from(1i64)),
        ("a", JsonValue::Str("x\"y\\z\n".to_string())),
        (
            "c",
            JsonValue::Arr(vec![JsonValue::Bool(true), JsonValue::Null]),
        ),
    ]);
    let text = value.to_json();
    assert_eq!(text, "{\"a\":\"x\\\"y\\\\z\\n\",\"b\":1,\"c\":[true,null]}");
    let back = JsonValue::parse(&text).expect("roundtrip parse");
    assert_eq!(back, value);
}

#[test]
fn v_json_unicode_and_surrogate_pairs() {
    let parsed = JsonValue::parse("\"\\u0041\\ud83d\\ude00\"").expect("parse");
    assert_eq!(parsed, JsonValue::Str("A\u{1f600}".to_string()));
    assert_eq!(parsed.to_json(), "\"A\u{1f600}\"");
}

#[test]
fn v_json_numbers_render_exactly() {
    assert_eq!(JsonValue::from(2026i64).to_json(), "2026");
    assert_eq!(JsonValue::number(1.5).expect("finite").to_json(), "1.5");
    assert!(JsonValue::number(f64::NAN).is_err());
    assert!(JsonValue::number(f64::INFINITY).is_err());
}

#[test]
fn a_json_rejects_trailing_content_and_duplicate_keys() {
    assert!(JsonValue::parse("{} {}").is_err());
    assert!(JsonValue::parse("{\"a\":1,\"a\":2}").is_err());
    assert!(JsonValue::parse("").is_err());
    assert!(JsonValue::parse("[1,]").is_err());
}

#[test]
fn a_json_rejects_deep_nesting_and_bad_strings() {
    let deep = "[".repeat(64) + &"]".repeat(64);
    assert!(matches!(JsonValue::parse(&deep), Err(Error::Limit(_))));
    assert!(JsonValue::parse("\"\\ud800\"").is_err()); // lone high surrogate
    assert!(JsonValue::parse("\"\\udc00\"").is_err()); // lone low surrogate
    assert!(JsonValue::parse("\"a\u{0001}b\"").is_err()); // raw control char
    assert!(JsonValue::parse("1e999").is_err()); // non-finite
    assert!(JsonValue::parse("\"unterminated").is_err());
}

// ---------------------------------------------------------------- clock

#[test]
fn v_clock_known_epochs() {
    assert_eq!(schisma::clock::iso8601_utc(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(
        schisma::clock::iso8601_utc(951_782_400_000),
        "2000-02-29T00:00:00.000Z"
    );
    assert_eq!(
        schisma::clock::iso8601_utc(1_767_225_600_000),
        "2026-01-01T00:00:00.000Z"
    );
    assert_eq!(schisma::clock::iso8601_utc(-1), "1969-12-31T23:59:59.999Z");
}

// ---------------------------------------------------------------- checks

#[test]
fn v_each_expectation_kind_passes_and_fails() {
    let mut reg = Registry::new("test-host").expect("registry");
    let cases: Vec<(&str, Expect, JsonValue, bool)> = vec![
        (
            "eq",
            Expect::Equals(JsonValue::from(3i64)),
            JsonValue::from(3i64),
            true,
        ),
        (
            "eq-f",
            Expect::Equals(JsonValue::from(3i64)),
            JsonValue::from(4i64),
            false,
        ),
        (
            "range",
            Expect::InRange { min: 1.0, max: 2.0 },
            JsonValue::number(1.5).expect("n"),
            true,
        ),
        (
            "range-f",
            Expect::InRange { min: 1.0, max: 2.0 },
            JsonValue::number(2.5).expect("n"),
            false,
        ),
        ("least", Expect::AtLeast(10.0), JsonValue::from(10i64), true),
        (
            "least-f",
            Expect::AtLeast(10.0),
            JsonValue::from(9i64),
            false,
        ),
        ("most", Expect::AtMost(0.0), JsonValue::from(0i64), true),
        ("most-f", Expect::AtMost(0.0), JsonValue::from(1i64), false),
        ("true", Expect::IsTrue, JsonValue::Bool(true), true),
        ("true-f", Expect::IsTrue, JsonValue::Bool(false), false),
        (
            "has",
            Expect::Contains("needle".to_string()),
            JsonValue::Str("a needle in text".to_string()),
            true,
        ),
        (
            "has-f",
            Expect::Contains("needle".to_string()),
            JsonValue::Str("haystack".to_string()),
            false,
        ),
        (
            "shape-f",
            Expect::InRange { min: 0.0, max: 1.0 },
            JsonValue::Str("not a number".to_string()),
            false,
        ),
    ];
    for (id, expect, value, _want) in &cases {
        reg.register(
            Check::new(id, "case", expect.clone(), ok_probe(value.clone())).expect("check"),
        )
        .expect("register");
    }
    let ev = reg.evaluate();
    for ((_, _, _, want), result) in cases.iter().zip(ev.results.iter()) {
        let got = result.outcome == Outcome::Pass;
        assert_eq!(
            got, *want,
            "check {} outcome {:?}",
            result.id, result.outcome
        );
    }
}

#[test]
fn a_probe_error_and_panic_are_error_outcomes_not_unwinds() {
    let mut reg = Registry::new("test-host").expect("registry");
    reg.register(
        Check::new("errs", "errors", Expect::IsTrue, || {
            Err(Error::Invalid("cannot observe".to_string()))
        })
        .expect("check"),
    )
    .expect("register");
    reg.register(
        Check::new(
            "panics",
            "panics",
            Expect::IsTrue,
            || -> schisma::Result<JsonValue> {
                panic!("probe blew up");
            },
        )
        .expect("check"),
    )
    .expect("register");
    let ev = reg.evaluate();
    assert_eq!(ev.results[0].outcome, Outcome::Error);
    assert_eq!(ev.results[1].outcome, Outcome::Error);
    assert_eq!(ev.results[1].note.as_deref(), Some("probe panicked"));
    // An ERROR fails the run: "could not measure" is never a pass.
    assert_eq!(ev.verdict(), "FAIL");
    assert_eq!(ev.counts(), (0, 0, 2));
}

#[test]
fn a_registry_rejects_duplicates_bad_ids_and_overflow() {
    let mut reg = Registry::new("test-host").expect("registry");
    let make = |id: &str| Check::new(id, "d", Expect::IsTrue, ok_probe(JsonValue::Bool(true)));
    reg.register(make("one").expect("check")).expect("register");
    assert!(reg.register(make("one").expect("check")).is_err());
    assert!(make("Not A Slug").is_err());
    assert!(make("-leading").is_err());
    assert!(make("double--hyphen").is_err());
    assert!(Registry::new("Bad Host").is_err());
    for i in 1..schisma::MAX_CHECKS {
        reg.register(make(&format!("c-{i}")).expect("check"))
            .expect("register up to cap");
    }
    assert!(matches!(
        reg.register(make("one-too-many").expect("check")),
        Err(Error::Limit(_))
    ));
}

#[test]
fn a_oversize_observation_is_capped_with_a_summary() {
    let big = JsonValue::Arr((0..5000i64).map(JsonValue::from).collect::<Vec<_>>());
    let mut reg = Registry::new("test-host").expect("registry");
    reg.register(Check::new("big", "big", Expect::AtLeast(0.0), ok_probe(big)).expect("check"))
        .expect("register");
    let ev = reg.evaluate();
    match &ev.results[0].observed {
        Some(JsonValue::Str(s)) => assert!(s.starts_with("<oversize observed value:")),
        other => panic!("expected capped summary, got {other:?}"),
    }
}

// ---------------------------------------------------------------- store

#[test]
fn v_events_append_parse_and_continue_across_sessions() {
    let dir = temp_dir("events");
    {
        let mut store = Store::open(&dir, Retention::default()).expect("open");
        store
            .record(
                "test-host",
                "boot",
                JsonValue::object(vec![("n", JsonValue::from(1i64))]),
            )
            .expect("record");
        store
            .record("test-host", "tick", JsonValue::Null)
            .expect("record");
    }
    // A second session continues the sequence instead of restarting.
    let mut store = Store::open(&dir, Retention::default()).expect("reopen");
    store
        .record("test-host", "tick", JsonValue::Null)
        .expect("record");
    let text = fs::read_to_string(dir.join("events.jsonl")).expect("read log");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    for (i, line) in lines.iter().enumerate() {
        let value = JsonValue::parse(line).expect("line parses");
        let JsonValue::Obj(map) = &value else {
            panic!("event line is not an object");
        };
        assert_eq!(
            map.get("host"),
            Some(&JsonValue::Str("test-host".to_string()))
        );
        assert_eq!(map.get("seq"), Some(&JsonValue::from((i + 1) as u64)));
        assert!(map.contains_key("ts_ms") && map.contains_key("ts"));
    }
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_events_rotate_under_a_tiny_retention_bound() {
    let dir = temp_dir("rotate");
    let retention = Retention {
        event_file_max_bytes: 400,
        event_files_max: 3,
        verdict_files_max: 2,
    };
    let mut store = Store::open(&dir, retention).expect("open");
    for i in 0..20 {
        store
            .record(
                "test-host",
                "tick",
                JsonValue::object(vec![("i", JsonValue::from(i as u64))]),
            )
            .expect("record");
    }
    let mut total: u64 = 0;
    for name in ["events.jsonl", "events.1.jsonl", "events.2.jsonl"] {
        let path = dir.join(name);
        assert!(path.exists(), "{name} should exist after rotation");
        let len = fs::metadata(&path).expect("metadata").len();
        assert!(len <= 400, "{name} is {len} bytes, over the 400 cap");
        total += len;
    }
    assert!(
        !dir.join("events.3.jsonl").exists(),
        "a fourth file must not exist"
    );
    assert!(total <= 1200, "total footprint {total} exceeds 3 x 400");
    // The newest event survives in the active file.
    let active = fs::read_to_string(dir.join("events.jsonl")).expect("read active");
    assert!(
        active.contains("\"i\":19"),
        "newest event missing: {active}"
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_oversize_event_is_rejected_whole() {
    let dir = temp_dir("oversize");
    let mut store = Store::open(&dir, Retention::default()).expect("open");
    let huge = JsonValue::Str("x".repeat(schisma::MAX_EVENT_LINE_BYTES + 1));
    let outcome = store.record("test-host", "tick", huge);
    assert!(matches!(outcome, Err(Error::Limit(_))));
    assert_eq!(
        fs::metadata(dir.join("events.jsonl"))
            .map(|m| m.len())
            .unwrap_or(0),
        0,
        "a rejected event must leave no partial line"
    );
    assert!(
        store
            .record("test-host", "Bad Kind", JsonValue::Null)
            .is_err()
    );
    fs::remove_dir_all(&dir).ok();
}

fn verdict_fixture(started: i64, outcome: Outcome) -> Evaluation {
    Evaluation {
        host: "test-host".to_string(),
        started_unix_ms: started,
        finished_unix_ms: started + 5,
        results: vec![CheckResult {
            id: "only-check".to_string(),
            description: "the one check".to_string(),
            outcome,
            expected: "is true".to_string(),
            observed: Some(JsonValue::Bool(outcome == Outcome::Pass)),
            note: None,
        }],
    }
}

#[test]
fn v_verdict_records_are_wellformed_and_gate_shaped() {
    let dir = temp_dir("verdict");
    let mut store = Store::open(&dir, Retention::default()).expect("open");
    let (json_path, md_path) = store
        .write_verdict(&verdict_fixture(1_767_225_600_000, Outcome::Pass))
        .expect("write verdict");
    let text = fs::read_to_string(&json_path).expect("read verdict");
    let value = JsonValue::parse(text.trim_end()).expect("verdict parses");
    let JsonValue::Obj(map) = &value else {
        panic!("verdict is not an object");
    };
    assert_eq!(
        map.get("schema"),
        Some(&JsonValue::Str("schisma/verdict/1".to_string()))
    );
    assert_eq!(
        map.get("verdict"),
        Some(&JsonValue::Str("PASS".to_string()))
    );
    assert_eq!(
        map.get("host"),
        Some(&JsonValue::Str("test-host".to_string()))
    );
    let md = fs::read_to_string(&md_path).expect("read md twin");
    assert!(
        md.contains("## Gate verdicts"),
        "md twin lacks a gate section:\n{md}"
    );
    assert!(md.contains("PASS"), "md twin lacks a verdict token:\n{md}");
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn v_verdict_record_under_legacy_schema_still_reads() {
    // A record written before the 2026-12-09 schema rename carries
    // `proving/verdict/1`. History is not rewritten; the reader
    // accepts it and returns it exactly as written.
    let dir = temp_dir("legacy-schema");
    let mut store = Store::open(&dir, Retention::default()).expect("open");
    let (json_path, _) = store
        .write_verdict(&verdict_fixture(1_767_225_600_000, Outcome::Pass))
        .expect("write verdict");
    let text = fs::read_to_string(&json_path).expect("read verdict");
    let legacy_text = text.replace("schisma/verdict/1", "proving/verdict/1");
    assert_ne!(legacy_text, text, "fixture must actually be re-schemed");
    let value = schisma::report::parse_verdict_record(legacy_text.trim_end())
        .expect("legacy-schema verdict record must still read");
    let JsonValue::Obj(map) = &value else {
        panic!("verdict is not an object");
    };
    assert_eq!(
        map.get("schema"),
        Some(&JsonValue::Str("proving/verdict/1".to_string()))
    );
    // And a fresh record, carrying the new schema, reads too.
    schisma::report::parse_verdict_record(text.trim_end())
        .expect("current-schema verdict record must read");
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_verdict_record_with_unaccepted_schema_is_rejected() {
    let dir = temp_dir("bad-schema");
    let mut store = Store::open(&dir, Retention::default()).expect("open");
    let (json_path, _) = store
        .write_verdict(&verdict_fixture(1_767_225_600_000, Outcome::Pass))
        .expect("write verdict");
    let text = fs::read_to_string(&json_path).expect("read verdict");
    let foreign = text.replace("schisma/verdict/1", "other/verdict/9");
    assert!(
        schisma::report::parse_verdict_record(foreign.trim_end()).is_err(),
        "a foreign schema must be rejected, not silently read"
    );
    assert!(
        schisma::report::parse_verdict_record("{}").is_err(),
        "a record with no schema field must be rejected"
    );
    assert!(
        schisma::report::parse_verdict_record("[1,2]").is_err(),
        "a non-object must be rejected"
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_verdict_pruning_keeps_only_the_newest() {
    let dir = temp_dir("prune");
    let retention = Retention {
        verdict_files_max: 2,
        ..Retention::default()
    };
    let mut store = Store::open(&dir, retention).expect("open");
    for i in 0..4 {
        store
            .write_verdict(&verdict_fixture(
                1_767_225_600_000 + i * 1000,
                Outcome::Fail,
            ))
            .expect("write verdict");
    }
    let verdicts = dir.join("verdicts");
    let mut jsons: Vec<String> = fs::read_dir(&verdicts)
        .expect("read dir")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.ends_with(".json"))
        .collect();
    jsons.sort();
    assert_eq!(
        jsons.len(),
        2,
        "expected exactly the newest 2 verdicts, got {jsons:?}"
    );
    assert!(
        jsons[0].contains("1767225602000"),
        "oldest kept is wrong: {jsons:?}"
    );
    assert!(
        jsons[1].contains("1767225603000"),
        "newest kept is wrong: {jsons:?}"
    );
    fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------- xdg

#[test]
fn v_xdg_data_dir_validates_and_resolves() {
    assert!(schisma::xdg_data_dir("Bad App").is_err());
    assert!(schisma::xdg_data_dir("").is_err());
    let dir = schisma::xdg_data_dir("schisma-selftest").expect("resolve");
    assert!(dir.is_absolute());
    assert!(dir.ends_with("schisma-selftest"));
}
