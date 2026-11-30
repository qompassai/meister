//! ink-JSON interchange (VN-2, ruled 2026-11-30): conversion
//! between meister dialogue records and the estate's ink-JSON
//! profile, `meister-ink-json/1`.
//!
//! The profile is shaped on ink's compiled JSON — a versioned
//! root, one knot per dialogue, diverts for choices, variables
//! for story flags — so narrative can move between estate tools
//! and outside ink tooling without canon ever living in `.ink`.
//! The full spec is `docs/INK-INTERCHANGE.md`. Byte-level
//! acceptance by inkle's own compiler (inklecate/Inky) is
//! UNVERIFIED: it settles at the first real exchange with
//! outside tooling, and the profile's version string is the
//! migration handle when it does.
//!
//! The mapping is deliberately near-isomorphic: a dialogue line
//! becomes one `say` item carrying the line's own fields
//! verbatim (plus `kind`), so a round trip dialogue -> ink-JSON
//! -> dialogue reproduces the authored lines exactly. Anything
//! outside the profile is refused by name, never dropped.

use serde_json::{Map, Value, json};

/// The profile identifier carried in every document.
pub const INK_PROFILE: &str = "meister-ink-json/1";

/// The ink format generation this profile is shaped on.
pub const INK_VERSION: u64 = 21;

/// A named refusal: a stable code plus a human detail.
#[derive(Debug)]
pub struct InkError {
    pub code: &'static str,
    pub message: String,
}

impl InkError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        InkError {
            code,
            message: message.into(),
        }
    }
}

type InkResult<T> = Result<T, InkError>;

fn invalid(message: impl Into<String>) -> InkError {
    InkError::new("ink_invalid", message)
}

/// One dialogue record -> its knot: an array of `say` items,
/// each the authored line verbatim plus `"kind": "say"`.
fn dialogue_to_knot(record: &Value) -> InkResult<(String, Value)> {
    let dialogue_id = record["dialogue_id"]
        .as_str()
        .ok_or_else(|| invalid("dialogue record carries no dialogue_id"))?;
    let lines = record["lines"]
        .as_array()
        .ok_or_else(|| invalid(format!("dialogue {dialogue_id} carries no lines array")))?;
    let mut items = Vec::with_capacity(lines.len());
    for line in lines {
        let obj = line
            .as_object()
            .ok_or_else(|| invalid(format!("dialogue {dialogue_id} holds a non-object line")))?;
        let mut item = Map::new();
        item.insert("kind".to_string(), json!("say"));
        for (key, value) in obj {
            item.insert(key.clone(), value.clone());
        }
        items.push(Value::Object(item));
    }
    Ok((dialogue_id.to_string(), Value::Array(items)))
}

/// Assemble a full profile document from dialogue records and
/// the project's flag declarations (`variables` maps flag id ->
/// `{type, initial}`; pass an empty object when unknown).
pub fn dialogues_to_ink_json(dialogues: &[&Value], variables: &Value) -> InkResult<Value> {
    let mut knots = Map::new();
    for record in dialogues {
        let (id, knot) = dialogue_to_knot(record)?;
        if knots.insert(id.clone(), knot).is_some() {
            return Err(invalid(format!("duplicate dialogue knot {id}")));
        }
    }
    Ok(json!({
        "inkVersion": INK_VERSION,
        "format": INK_PROFILE,
        "root": {"knots": Value::Object(knots)},
        "variables": variables,
        "listDefs": {},
    }))
}

/// Parse a profile document back into (dialogue_id, lines)
/// pairs, sorted by dialogue id. Every structural surprise is a
/// named refusal; choice targets must resolve inside their own
/// knot (the v1 profile's divert scope).
pub fn ink_json_to_dialogues(doc: &Value) -> InkResult<Vec<(String, Vec<Value>)>> {
    let format = doc["format"].as_str().ok_or_else(|| {
        invalid("document carries no format string; not an ink interchange document")
    })?;
    if format != INK_PROFILE {
        return Err(InkError::new(
            "ink_format_unsupported",
            format!("format {format} is not {INK_PROFILE}"),
        ));
    }
    if doc["inkVersion"].as_u64() != Some(INK_VERSION) {
        return Err(InkError::new(
            "ink_format_unsupported",
            format!("inkVersion {:?} is not {INK_VERSION}", doc["inkVersion"]),
        ));
    }
    let knots = doc["root"]["knots"]
        .as_object()
        .ok_or_else(|| invalid("document root carries no knots object"))?;
    let mut ids: Vec<&String> = knots.keys().collect();
    ids.sort();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let items = knots[id]
            .as_array()
            .ok_or_else(|| invalid(format!("knot {id} is not an array of items")))?;
        let mut lines = Vec::with_capacity(items.len());
        for item in items {
            lines.push(item_to_line(id, item)?);
        }
        // Divert scope: every choice target resolves in-knot.
        let line_ids: Vec<&str> = lines.iter().filter_map(|l| l["id"].as_str()).collect();
        for line in &lines {
            if let Some(choices) = line["choices"].as_array() {
                for choice in choices {
                    let target = choice["target"].as_str().unwrap_or("");
                    if !line_ids.contains(&target) {
                        return Err(InkError::new(
                            "ink_dangling_divert",
                            format!("knot {id}: choice target {target} is not a line of this knot"),
                        ));
                    }
                }
            }
        }
        out.push((id.clone(), lines));
    }
    Ok(out)
}

/// One profile item -> one authored dialogue line (the item's
/// own fields, `kind` stripped). Unknown kinds refuse by name.
fn item_to_line(knot: &str, item: &Value) -> InkResult<Value> {
    let obj = item
        .as_object()
        .ok_or_else(|| invalid(format!("knot {knot} holds a non-object item")))?;
    match obj.get("kind").and_then(Value::as_str) {
        Some("say") => {}
        Some(other) => {
            return Err(InkError::new(
                "ink_item_unsupported",
                format!("knot {knot}: item kind {other} is outside {INK_PROFILE}"),
            ));
        }
        None => {
            return Err(invalid(format!("knot {knot} holds an item with no kind")));
        }
    }
    for required in ["id", "speaker", "text"] {
        if !obj.get(required).is_some_and(Value::is_string) {
            return Err(invalid(format!(
                "knot {knot}: say item carries no string {required}"
            )));
        }
    }
    let mut line = Map::new();
    for (key, value) in obj {
        if key != "kind" {
            line.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialogue() -> Value {
        json!({
            "record_type": "meister_dialogue",
            "dialogue_id": "gate-words",
            "lines": [
                {"id": "open", "speaker": "warden", "text": "State your errand.",
                 "choices": [
                     {"label": "Ask about the gate", "target": "gate"},
                     {"label": "Leave", "target": "leave"}],
                 "effects": [{"flag": "met-warden", "set": true}]},
                {"id": "gate", "speaker": "warden", "text": "It opens for the proven.",
                 "conditions": [{"flag": "met-warden", "equals": true}]},
                {"id": "leave", "speaker": "warden", "text": "Then go."}
            ]
        })
    }

    #[test]
    fn round_trip_reproduces_the_authored_lines() {
        let record = dialogue();
        let doc = dialogues_to_ink_json(&[&record], &json!({})).unwrap();
        assert_eq!(doc["format"], INK_PROFILE);
        let back = ink_json_to_dialogues(&doc).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].0, "gate-words");
        assert_eq!(Value::Array(back[0].1.clone()), record["lines"]);
    }

    #[test]
    fn adv_foreign_format_is_refused() {
        let err =
            ink_json_to_dialogues(&json!({"format": "inklecate", "inkVersion": 21})).unwrap_err();
        assert_eq!(err.code, "ink_format_unsupported");
    }

    #[test]
    fn adv_unknown_item_kind_is_refused() {
        let doc = json!({
            "format": INK_PROFILE, "inkVersion": INK_VERSION,
            "root": {"knots": {"d": [{"kind": "warp", "id": "a",
                                      "speaker": "s", "text": "t"}]}}
        });
        let err = ink_json_to_dialogues(&doc).unwrap_err();
        assert_eq!(err.code, "ink_item_unsupported");
    }

    #[test]
    fn adv_dangling_divert_is_refused() {
        let doc = json!({
            "format": INK_PROFILE, "inkVersion": INK_VERSION,
            "root": {"knots": {"d": [
                {"kind": "say", "id": "a", "speaker": "s", "text": "t",
                 "choices": [{"label": "x", "target": "ghost"}]}]}}
        });
        let err = ink_json_to_dialogues(&doc).unwrap_err();
        assert_eq!(err.code, "ink_dangling_divert");
    }
}
