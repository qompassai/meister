//! Acceptance tests for the Group 11 UI reference corpus
//! (`meister_uiref_*`), in the ardor leg's shape: a planted-bad
//! control returning honest empty results, did-you-mean on a
//! misspelt facet and silence on nonsense, unnamed-argument
//! refusal naming the accepted set, a paging partition checked
//! against a mechanical parser count over the seed corpus, and
//! refusal paths that leave the corpus byte-identical. Driven over
//! stdio against the real binary, like `tests/conformance.rs`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "meister-uiref-test-store-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn request(id: i64, method: &str, params: Value) -> String {
    let mut params = params;
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "meister-uiref-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}});
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn discover() -> String {
    request(
        0,
        "server/discover",
        json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "meister-uiref-test", "version": "0"},
            "io.modelcontextprotocol/clientCapabilities": {}
        }),
    )
}

/// One session under `profile` against `store`: discover, then the
/// given tool calls. Returns the calls' result bodies in order.
fn call_json(store: &Path, profile: &str, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut requests = vec![discover()];
    for (index, (tool, args)) in calls.iter().enumerate() {
        requests.push(request(
            (index + 1) as i64,
            "tools/call",
            json!({"name": tool, "arguments": args}),
        ));
    }
    let bin = env!("CARGO_BIN_EXE_meister");
    let mut child = Command::new(bin)
        .current_dir(std::env::temp_dir())
        .env("MEISTER_PROJECTS_ROOT", store)
        .env("MEISTER_PROFILE", profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for req in &requests {
            writeln!(stdin, "{req}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "server exit: {:?}", out.status);
    let mut resps: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    resps.sort_by_key(|resp| resp["id"].as_i64().unwrap_or(i64::MAX));
    resps
        .into_iter()
        .filter(|resp| resp["id"].as_i64() != Some(0))
        .map(|resp| {
            let text = resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string();
            serde_json::from_str(&text).unwrap_or(Value::Null)
        })
        .collect()
}

fn list_tools(store: &Path, profile: &str) -> Vec<String> {
    let bin = env!("CARGO_BIN_EXE_meister");
    let requests = [
        discover(),
        request(1, "tools/list", json!({})),
    ];
    let mut child = Command::new(bin)
        .current_dir(std::env::temp_dir())
        .env("MEISTER_PROJECTS_ROOT", store)
        .env("MEISTER_PROFILE", profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for req in &requests {
            writeln!(stdin, "{req}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "server exit: {:?}", out.status);
    let mut resps: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    resps.sort_by_key(|resp| resp["id"].as_i64().unwrap_or(i64::MAX));
    resps[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or("").to_string())
        .collect()
}

fn envelope(label: &str) -> Value {
    json!({"record_id": "rec-uiref-test-1", "origin_lane": "qompass",
           "content_label": label, "evidence": "uiref acceptance test"})
}

fn seed_corpus() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("uiref.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn hash64(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn test_set() -> Value {
    json!({
        "slug": "test-harbour",
        "title": "Test Harbour",
        "project": null,
        "style": "2d",
        "genres": ["puzzle"],
        "platforms": ["desktop"],
        "stack_class": "single",
        "view": "side",
        "look": "A harbour at dawn, drawn for the acceptance tests.",
        "avg_colour": null,
        "clip": null,
        "screens": [
            {"slug": "title", "type": "title", "label": "Test Harbour title",
             "media_hash": hash64('a'),
             "generated_with": {"tool": "uiref-acceptance-test", "version": "1"}},
            {"slug": "gameplay", "type": "gameplay", "label": "Test Harbour board",
             "media_hash": hash64('b'),
             "generated_with": {"tool": "uiref-acceptance-test", "version": "1"}}
        ]
    })
}

// ---------- the planted-bad control ----------

#[test]
fn planted_bad_control_returns_honest_empty_results() {
    let store = fresh_store();
    let resps = call_json(
        &store,
        "uiref",
        &[
            (
                "meister_uiref_search_sets",
                json!({"query": "zzz-no-such-set-qqq"}),
            ),
            (
                "meister_uiref_search_screens",
                json!({"query": "zzz-no-such-set-qqq"}),
            ),
        ],
    );
    assert_eq!(resps[0]["total_sets"], 0);
    assert_eq!(resps[0]["results"], json!([]));
    assert!(
        resps[0]["licence"].as_str().is_some_and(|l| !l.is_empty()),
        "even an empty answer carries the licence line"
    );
    assert_eq!(resps[1]["total_screens"], 0);
    assert_eq!(resps[1]["results"], json!([]));
}

// ---------- did-you-mean ----------

#[test]
fn did_you_mean_suggests_close_and_stays_silent_on_nonsense() {
    let store = fresh_store();
    let resps = call_json(
        &store,
        "uiref",
        &[
            ("meister_uiref_search_screens", json!({})),
            (
                "meister_uiref_search_screens",
                json!({"type": ["inventori"]}),
            ),
            (
                "meister_uiref_search_screens",
                json!({"type": ["zzzzzz"]}),
            ),
        ],
    );
    let unfiltered_total = resps[0]["total_screens"].as_u64().unwrap();
    assert!(unfiltered_total > 0, "the seed serves screens");
    let misspelt = &resps[1];
    assert_eq!(
        misspelt["not_understood"],
        json!(["type \"inventori\""]),
        "the misspelt value is reported as not understood"
    );
    assert_eq!(
        misspelt["did_you_mean"]["inventori"], "inventory",
        "a close match is suggested"
    );
    assert_eq!(
        misspelt["total_screens"].as_u64().unwrap(),
        unfiltered_total,
        "an unrecognised value is excluded from the filter, not fatal"
    );
    let nonsense = &resps[2];
    assert_eq!(nonsense["not_understood"], json!(["type \"zzzzzz\""]));
    assert!(
        nonsense["did_you_mean"].get("zzzzzz").is_none(),
        "no suggestion is invented for nonsense"
    );
}

// ---------- argument discipline ----------

#[test]
fn argument_discipline_refuses_by_name() {
    let store = fresh_store();
    let resps = call_json(
        &store,
        "uiref",
        &[
            ("meister_uiref_search_sets", json!({"q": "harbour"})),
            ("meister_uiref_search_sets", json!({"limit": "twenty"})),
        ],
    );
    let unnamed = &resps[0];
    assert_eq!(unnamed["error"]["code"], "uiref_unknown_argument");
    let message = unnamed["error"]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("unknown argument: q") && message.contains("query"),
        "the refusal names the argument and the accepted set: {message}"
    );
    assert_eq!(resps[1]["error"]["code"], "uiref_invalid_argument");
}

// ---------- paging against a parser count ----------

#[test]
fn paging_partitions_the_facet_total() {
    let seed = seed_corpus();
    let expected: Vec<&str> = seed["sets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|set| {
            set["genres"]
                .as_array()
                .unwrap()
                .iter()
                .any(|genre| genre == "educational")
        })
        .map(|set| set["slug"].as_str().unwrap())
        .collect();
    assert!(expected.len() >= 5, "the seed carries a pageable facet");
    let store = fresh_store();
    let resps = call_json(
        &store,
        "uiref",
        &[
            (
                "meister_uiref_search_sets",
                json!({"genre": "educational", "limit": 2, "offset": 0}),
            ),
            (
                "meister_uiref_search_sets",
                json!({"genre": "educational", "limit": 2, "offset": 2}),
            ),
            (
                "meister_uiref_search_sets",
                json!({"genre": "educational", "limit": 2, "offset": 4}),
            ),
            (
                "meister_uiref_search_sets",
                json!({"genre": "educational", "limit": 2, "offset": 99}),
            ),
        ],
    );
    for resp in &resps {
        assert_eq!(
            resp["total_sets"].as_u64().unwrap(),
            expected.len() as u64,
            "every page reports the full facet total"
        );
    }
    let mut seen: Vec<String> = Vec::new();
    for resp in &resps[..3] {
        for result in resp["results"].as_array().unwrap() {
            let slug = result["slug"].as_str().unwrap().to_string();
            assert!(!seen.contains(&slug), "pages are disjoint at {slug}");
            seen.push(slug);
        }
    }
    let mut sorted_seen = seen.clone();
    sorted_seen.sort();
    let mut sorted_expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    sorted_expected.sort();
    assert_eq!(sorted_seen, sorted_expected, "the pages partition the facet");
    assert_eq!(
        resps[3]["results"],
        json!([]),
        "a page past the end is honestly empty"
    );
}

// ---------- counts reconciliation ----------

#[test]
fn counts_reconcile_with_a_parser_count_over_the_seed() {
    let seed = seed_corpus();
    let seed_sets = seed["sets"].as_array().unwrap();
    let seed_screens: usize = seed_sets
        .iter()
        .map(|set| set["screens"].as_array().unwrap().len())
        .sum();
    let seed_clips = seed_sets
        .iter()
        .filter(|set| !set["clip"].is_null())
        .count();
    let store = fresh_store();
    let resps = call_json(&store, "uiref", &[("meister_uiref_list_types", json!({}))]);
    let body = &resps[0];
    assert_eq!(body["counts"]["sets"].as_u64().unwrap(), seed_sets.len() as u64);
    assert_eq!(
        body["counts"]["screens"].as_u64().unwrap(),
        seed_screens as u64
    );
    assert_eq!(
        body["counts"]["sets_with_video"].as_u64().unwrap(),
        seed_clips as u64
    );
    let type_count: usize = body["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|category| category["types"].as_array().unwrap().len())
        .sum();
    assert_eq!(type_count, 29, "the taxonomy carries 29 types");
    // Every type the seed uses is a taxonomy type (coverage is
    // asserted in full by the module's own seed test).
    let taxonomy_types: Vec<&str> = body["categories"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|category| category["types"].as_array().unwrap().iter())
        .map(|t| t["key"].as_str().unwrap())
        .collect();
    for set in seed_sets {
        for screen in set["screens"].as_array().unwrap() {
            assert!(
                taxonomy_types.contains(&screen["type"].as_str().unwrap()),
                "seed screen type {} is in the served taxonomy",
                screen["type"]
            );
        }
    }
}

// ---------- clips and provenance ----------

#[test]
fn clip_records_ride_the_set_and_the_video_filter() {
    let store = fresh_store();
    let resps = call_json(
        &store,
        "uiref",
        &[
            (
                "meister_uiref_search_sets",
                json!({"has_video": true, "limit": 100}),
            ),
            ("meister_uiref_get_set", json!({"set": "niflheim"})),
            (
                "meister_uiref_get_screen",
                json!({"set": "versemend", "screen": "gameplay"}),
            ),
        ],
    );
    assert_eq!(resps[0]["total_sets"], 3, "the seed carries three clip sets");
    for result in resps[0]["results"].as_array().unwrap() {
        assert_eq!(result["has_video"], true);
    }
    let niflheim = &resps[1];
    assert_eq!(niflheim["clip"]["source_screen"], "gameplay");
    assert_eq!(niflheim["clip"]["seconds"], 96);
    assert!(
        niflheim["clip"]["media"]["1080"]
            .as_str()
            .is_some_and(|addr| addr.ends_with("-1080.mp4")),
        "clip addresses derive from the record hash"
    );
    assert_eq!(
        niflheim["clip"]["generated_with"]["tool"], "meister-uiref-seed",
        "the clip's provenance stamp rides the answer"
    );
    let screen = &resps[2];
    assert_eq!(screen["type"], "gameplay");
    assert_eq!(screen["category"], "in-play");
    assert_eq!(
        screen["media_present"], false,
        "no media files ship with the seed, and the answer says so"
    );
    assert_eq!(screen["generated_with"]["tool"], "meister-uiref-seed");
}

// ---------- enrolment and refusal purity ----------

#[test]
fn refusals_leave_the_corpus_byte_identical() {
    let store = fresh_store();
    let corpus_file = store.join("uiref.json");
    let enrolled = call_json(
        &store,
        "uiref",
        &[(
            "meister_uiref_enrol_set",
            json!({"envelope": envelope("sfw"), "set": test_set()}),
        )],
    );
    assert_eq!(enrolled[0]["status"], "enrolled");
    assert_eq!(enrolled[0]["slug"], "test-harbour");
    let before = std::fs::read(&corpus_file).unwrap();

    let mut bad_type = test_set();
    bad_type["slug"] = json!("test-bad-type");
    bad_type["screens"][0]["type"] = json!("hologram");
    let mut bad_style = test_set();
    bad_style["slug"] = json!("test-bad-style");
    bad_style["style"] = json!("oil-paint");
    let mut no_stamp = test_set();
    no_stamp["slug"] = json!("test-no-stamp");
    no_stamp["screens"][0].as_object_mut().unwrap().remove("generated_with");
    let mut bad_clip = test_set();
    bad_clip["slug"] = json!("test-bad-clip");
    bad_clip["clip"] = json!({
        "source_screen": "not-a-screen",
        "media_hash": hash64('c'),
        "seconds": 30,
        "has_sound": false,
        "generated_with": {"tool": "uiref-acceptance-test", "version": "1"}
    });
    let mut dup_screen = test_set();
    dup_screen["slug"] = json!("test-dup-screen");
    dup_screen["screens"][1]["slug"] = json!("title");
    let mut unknown_field = test_set();
    unknown_field["slug"] = json!("test-unknown-field");
    unknown_field["rating"] = json!("everyone");

    let refusals = call_json(
        &store,
        "uiref",
        &[
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": test_set()}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": bad_type}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": bad_style}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": no_stamp}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": bad_clip}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": dup_screen}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("sfw"), "set": unknown_field}),
            ),
            (
                "meister_uiref_enrol_set",
                json!({"envelope": envelope("nsfw"), "set": test_set()}),
            ),
            ("meister_uiref_enrol_set", json!({"set": test_set()})),
        ],
    );
    let codes: Vec<&str> = refusals
        .iter()
        .map(|resp| resp["error"]["code"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        codes,
        [
            "uiref_set_duplicate",
            "uiref_type_unknown",
            "uiref_facet_invalid",
            "generated_with_required",
            "uiref_clip_source_unknown",
            "uiref_screen_duplicate",
            "uiref_set_invalid",
            "lane_mismatch",
            "lane_unclassified",
        ],
        "every refusal path names its fault"
    );
    let after = std::fs::read(&corpus_file).unwrap();
    assert_eq!(
        before, after,
        "nine refusals later the corpus is byte-identical"
    );
    let check = call_json(
        &store,
        "uiref",
        &[("meister_uiref_get_set", json!({"set": "test-harbour"}))],
    );
    assert_eq!(check[0]["screen_count"], 2);
    assert_eq!(check[0]["screens"][0]["generated_with"]["tool"], "uiref-acceptance-test");
}

// ---------- the profile surface ----------

#[test]
fn uiref_profile_serves_core_plus_uiref_only() {
    let store = fresh_store();
    let names = list_tools(&store, "uiref");
    assert_eq!(names.len(), 10, "core four plus the six uiref tools");
    for tool in [
        "meister_uiref_list_types",
        "meister_uiref_search_sets",
        "meister_uiref_search_screens",
        "meister_uiref_get_set",
        "meister_uiref_get_screen",
        "meister_uiref_enrol_set",
    ] {
        assert!(names.iter().any(|name| name == tool), "{tool} is served");
    }
    let refused = call_json(
        &store,
        "core",
        &[("meister_uiref_search_sets", json!({}))],
    );
    assert_eq!(refused[0]["error"]["code"], "group_not_loaded");
    assert!(
        refused[0]["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("uiref"),
        "the refusal names the carrying profile"
    );
}
