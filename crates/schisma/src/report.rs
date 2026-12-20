//! The inspection surface: one evaluation, two renderings.
//!
//! - [`verdict_json`] — the machine record (schema
//!   `schisma/verdict/1`), consumed by tooling.
//! - [`parse_verdict_record`] — the reader. It also accepts the
//!   pre-rename schema `proving/verdict/1`: records written under
//!   it are historical, are never rewritten, and stay readable
//!   (Owner ruling 2026-12-09, the phlowgard rename pattern).
//! - [`render_text`] / [`render_markdown`] — the human report. Both
//!   lead with the out-of-family items (FAIL and ERROR), each with
//!   its expectation, observed value, and note — the highlight of
//!   the source add-on, generalised: what is out of family is named
//!   first, with evidence, and the passing set is summarised after.
//!
//! The Markdown rendering carries a `## Gate verdicts` section whose
//! lines use the estate verdict tokens (PASS / FAIL), so
//! `lane_record_check` classifies a verdict report PRESENT under its
//! existing contract — the instrument speaks the gate culture's
//! vocabulary instead of inventing a parallel one (DESIGN.md §4).

use crate::checks::Evaluation;
use crate::clock;
use crate::json::JsonValue;
use crate::{Error, Result};

/// The verdict schema this crate writes: `schisma/verdict/1`.
pub const SCHEMA: &str = "schisma/verdict/1";

/// The pre-rename verdict schema: `proving/verdict/1`. The
/// instrument was built under the proposed name "proving" before
/// the Owner named it schisma (2026-12-09). Records written under
/// this string are historical records of record: they are never
/// rewritten, and the reader accepts them alongside [`SCHEMA`].
pub const LEGACY_SCHEMA: &str = "proving/verdict/1";

/// Whether `schema` names a verdict record this crate can read:
/// the current schema, or the legacy pre-rename one.
pub fn schema_accepted(schema: &str) -> bool {
    schema == SCHEMA || schema == LEGACY_SCHEMA
}

/// Parse and validate a verdict record: the text must be a JSON
/// object whose `schema` field is one the reader accepts
/// ([`SCHEMA`] or [`LEGACY_SCHEMA`]). Returns the parsed record
/// unchanged — a legacy record reads back exactly as written.
///
/// # Errors
/// [`Error::Limit`] / [`Error::Invalid`] from the JSON parser on
/// malformed input; [`Error::Invalid`] when the value is not an
/// object, has no string `schema` field, or names a schema the
/// reader does not accept.
pub fn parse_verdict_record(text: &str) -> Result<JsonValue> {
    let value = JsonValue::parse(text)?;
    let JsonValue::Obj(map) = &value else {
        return Err(Error::Invalid(
            "verdict record is not a JSON object".to_string(),
        ));
    };
    match map.get("schema") {
        Some(JsonValue::Str(s)) if schema_accepted(s) => Ok(value),
        Some(JsonValue::Str(s)) => Err(Error::Invalid(format!(
            "verdict record schema {s:?} is not accepted (want {SCHEMA} or legacy {LEGACY_SCHEMA})"
        ))),
        _ => Err(Error::Invalid(
            "verdict record has no string \"schema\" field".to_string(),
        )),
    }
}

/// The verdict record as a JSON value (serialise with
/// [`JsonValue::to_json`]). Field set is the [`SCHEMA`]
/// schema; keys sort deterministically at serialisation.
pub fn verdict_json(ev: &Evaluation) -> JsonValue {
    let (pass, fail, error) = ev.counts();
    let checks: Vec<JsonValue> = ev
        .results
        .iter()
        .map(|r| {
            JsonValue::object(vec![
                ("description", JsonValue::Str(r.description.clone())),
                ("expected", JsonValue::Str(r.expected.clone())),
                ("id", JsonValue::Str(r.id.clone())),
                (
                    "note",
                    r.note
                        .clone()
                        .map(JsonValue::Str)
                        .unwrap_or(JsonValue::Null),
                ),
                ("observed", r.observed.clone().unwrap_or(JsonValue::Null)),
                ("outcome", JsonValue::Str(r.outcome.as_str().to_string())),
            ])
        })
        .collect();
    JsonValue::object(vec![
        ("checks", JsonValue::Arr(checks)),
        (
            "counts",
            JsonValue::object(vec![
                ("error", JsonValue::from(error as u64)),
                ("fail", JsonValue::from(fail as u64)),
                ("pass", JsonValue::from(pass as u64)),
            ]),
        ),
        (
            "finished_ts",
            JsonValue::Str(clock::iso8601_utc(ev.finished_unix_ms)),
        ),
        ("finished_unix_ms", JsonValue::from(ev.finished_unix_ms)),
        ("host", JsonValue::Str(ev.host.clone())),
        ("schema", JsonValue::Str(SCHEMA.to_string())),
        (
            "started_ts",
            JsonValue::Str(clock::iso8601_utc(ev.started_unix_ms)),
        ),
        ("started_unix_ms", JsonValue::from(ev.started_unix_ms)),
        ("verdict", JsonValue::Str(ev.verdict().to_string())),
    ])
}

fn summary_line(ev: &Evaluation) -> String {
    let (pass, fail, error) = ev.counts();
    format!(
        "{} — {} pass, {} fail, {} error — {} .. {}",
        ev.verdict(),
        pass,
        fail,
        error,
        clock::iso8601_utc(ev.started_unix_ms),
        clock::iso8601_utc(ev.finished_unix_ms),
    )
}

/// Plain-text report for terminals and logs.
pub fn render_text(ev: &Evaluation) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "schisma verdict for {}: {}\n",
        ev.host,
        summary_line(ev)
    ));
    let out_of_family: Vec<_> = ev.out_of_family().collect();
    if !out_of_family.is_empty() {
        out.push_str("\nOUT OF FAMILY:\n");
        for r in &out_of_family {
            out.push_str(&format!(
                "!! {} [{}] — expected {}; observed {}",
                r.id,
                r.outcome.as_str(),
                r.expected,
                r.observed
                    .as_ref()
                    .map(JsonValue::to_json)
                    .unwrap_or_else(|| "<not observed>".to_string()),
            ));
            if let Some(note) = &r.note {
                out.push_str(&format!("; note: {note}"));
            }
            out.push('\n');
        }
    }
    out.push_str("\nCHECKS:\n");
    for r in &ev.results {
        out.push_str(&format!("  {} {}\n", r.outcome.as_str(), r.id));
    }
    out
}

/// Markdown report — the verdict record's human twin, written beside
/// the JSON by [`crate::Store::write_verdict`].
pub fn render_markdown(ev: &Evaluation) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Self-verification verdict — {}\n\n", ev.host));
    out.push_str(&format!("**{}**\n\n", summary_line(ev)));
    out.push_str("## Gate verdicts\n\n");
    for r in &ev.results {
        out.push_str(&format!(
            "- `{}`: {} — {} (expected {}; observed {})\n",
            r.id,
            r.outcome.as_str(),
            r.description,
            r.expected,
            r.observed
                .as_ref()
                .map(JsonValue::to_json)
                .unwrap_or_else(|| "<not observed>".to_string()),
        ));
    }
    let out_of_family: Vec<_> = ev.out_of_family().collect();
    if !out_of_family.is_empty() {
        out.push_str("\n## Out of family\n\n");
        for r in &out_of_family {
            out.push_str(&format!(
                "- `{}` [{}]: expected {}; observed {}",
                r.id,
                r.outcome.as_str(),
                r.expected,
                r.observed
                    .as_ref()
                    .map(JsonValue::to_json)
                    .unwrap_or_else(|| "<not observed>".to_string()),
            ));
            if let Some(note) = &r.note {
                out.push_str(&format!(" — note: {note}"));
            }
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "\nSchema: `{SCHEMA}` · Host: `{}` · Verdict: {}\n",
        ev.host,
        ev.verdict()
    ));
    out
}
