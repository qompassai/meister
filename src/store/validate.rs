//! Record-shape validators: unlock lists, dialogue lines, story beats. (Split from `store.rs`, 2026-12-25.)

use super::support::req_text;
use super::*;

/// Validate a record-level `unlock` list (FRZ-03): every entry
/// names a declared flag. Undeclared -> `unlock_undeclared`.
pub(super) fn validate_unlock(args: &Value, flags: &BTreeSet<String>) -> StoreResult<Vec<String>> {
    let mut out = Vec::new();
    if let Some(list) = args.get("unlock") {
        let arr = list
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("unlock must be an array of flag ids"))?;
        for entry in arr {
            let flag = entry.as_str().ok_or_else(|| {
                StoreError::invalid_record("unlock entries must be flag id strings")
            })?;
            if !flags.contains(flag) {
                return Err(StoreError::new(
                    "unlock_undeclared",
                    format!("unlock condition names undeclared flag {flag}"),
                ));
            }
            out.push(flag.to_string());
        }
    }
    Ok(out)
}

/// Validate dialogue lines (NAR-01): structured lines whose
/// speakers resolve to cast, whose conditions and continuity
/// effects name declared flags, and whose choices and
/// prerequisites resolve inside the record.
pub(super) fn validate_dialogue_lines(
    store: &Store,
    project_id: &str,
    lines: &[Value],
    flags: &BTreeSet<String>,
) -> StoreResult<()> {
    if lines.is_empty() {
        return Err(StoreError::invalid_record(
            "a dialogue record needs at least one line",
        ));
    }
    if lines.len() > 2048 {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("dialogue has {} lines; the bound is 2048", lines.len()),
        ));
    }
    let mut ids: Vec<String> = Vec::new();
    for line in lines {
        if !line.is_object() {
            return Err(StoreError::invalid_record(
                "dialogue lines must be objects (structured data, never loose prose)",
            ));
        }
        let id = req_text(line, "id", MAX_ID_CHARS)?;
        if ids.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "duplicate dialogue line id {id}"
            )));
        }
        ids.push(id);
    }
    for line in lines {
        let speaker = req_text(line, "speaker", MAX_ID_CHARS)?;
        if !store.cast_file(project_id, &speaker).exists() {
            return Err(StoreError::new(
                "speaker_unknown",
                format!("speaker {speaker} is not a cast character of this project"),
            ));
        }
        let text = line
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| StoreError::invalid_record("dialogue line text must be a string"))?;
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(StoreError::new(
                "bound_exceeded",
                "dialogue line text exceeds 500 chars",
            ));
        }
        if text.trim().is_empty() {
            return Err(StoreError::invalid_record(
                "dialogue line text must not be empty",
            ));
        }
        if let Some(choices) = line.get("choices") {
            let choices = choices
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("line choices must be an array"))?;
            if choices.len() > 16 {
                return Err(StoreError::new(
                    "bound_exceeded",
                    "a dialogue line has more than 16 choices",
                ));
            }
            for choice in choices {
                req_text(choice, "label", MAX_NAME_CHARS)?;
                let target = req_text(choice, "target", MAX_ID_CHARS)?;
                if !ids.contains(&target) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("choice target {target} is not a line of this dialogue"),
                    ));
                }
            }
        }
        for key in ["conditions", "effects"] {
            if let Some(list) = line.get(key) {
                let list = list.as_array().ok_or_else(|| {
                    StoreError::invalid_record(format!("line {key} must be an array"))
                })?;
                for entry in list {
                    let flag = req_text(entry, "flag", MAX_ID_CHARS)?;
                    if !flags.contains(&flag) {
                        return Err(StoreError::new(
                            "flag_undeclared",
                            format!("flag {flag} is not declared"),
                        ));
                    }
                }
            }
        }
        if let Some(prereqs) = line.get("prerequisites") {
            let prereqs = prereqs
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("line prerequisites must be an array"))?;
            for prereq in prereqs {
                let target = prereq.as_str().ok_or_else(|| {
                    StoreError::invalid_record("prerequisites must be line id strings")
                })?;
                if !ids.iter().any(|i| i == target) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("prerequisite {target} is not a line of this dialogue"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Validate story beats (NAR-03): references resolve to the
/// project's scenes, dialogues, and progression nodes; quest
/// objectives name declared flags. An ending no beat leads to
/// is NOT refused here — playtest reports it (NAR-06).
pub(super) fn validate_story_beats(
    store: &Store,
    project_id: &str,
    beats: &[Value],
    flags: &BTreeSet<String>,
) -> StoreResult<()> {
    if beats.is_empty() {
        return Err(StoreError::invalid_record(
            "a story arc needs at least one beat",
        ));
    }
    if beats.len() > crate::graph::MAX_NODES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("story has {} beats; the bound is 512", beats.len()),
        ));
    }
    let mut ids: Vec<String> = Vec::new();
    for beat in beats {
        if !beat.is_object() {
            return Err(StoreError::invalid_record("story beats must be objects"));
        }
        let id = req_text(beat, "id", MAX_ID_CHARS)?;
        if ids.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "duplicate story beat id {id}"
            )));
        }
        ids.push(id);
    }
    let scene_ids: Vec<String> = store
        .read_family_records(project_id, "scenes")?
        .into_iter()
        .filter_map(|(_, r)| {
            r.get("scene_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let dialogue_ids: Vec<String> = store
        .read_family_records(project_id, "narrative")?
        .into_iter()
        .filter(|(_, r)| r.get("record_type").and_then(Value::as_str) == Some("meister_dialogue"))
        .filter_map(|(_, r)| {
            r.get("dialogue_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let mut progression_nodes: Vec<String> = Vec::new();
    for (_, record) in store.read_family_records(project_id, "systems")? {
        if record.get("kind").and_then(Value::as_str) == Some("progression_dag")
            && let Some(nodes) = record
                .get("spec")
                .and_then(|s| s.get("nodes"))
                .and_then(Value::as_array)
        {
            for node in nodes {
                if let Some(id) = node.get("id").and_then(Value::as_str) {
                    progression_nodes.push(id.to_string());
                }
            }
        }
    }
    for beat in beats {
        if let Some(choices) = beat.get("choices") {
            let choices = choices
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("beat choices must be an array"))?;
            for choice in choices {
                let target = req_text(choice, "target", MAX_ID_CHARS)?;
                if !ids.contains(&target) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("beat choice target {target} is not a beat of this arc"),
                    ));
                }
            }
        }
        if let Some(refs) = beat.get("refs") {
            for (key, known, what) in [
                ("scenes", &scene_ids, "scene"),
                ("dialogues", &dialogue_ids, "dialogue"),
                ("progression", &progression_nodes, "progression node"),
            ] {
                if let Some(list) = refs.get(key) {
                    let list = list.as_array().ok_or_else(|| {
                        StoreError::invalid_record(format!("beat refs {key} must be an array"))
                    })?;
                    for entry in list {
                        let target = entry.as_str().ok_or_else(|| {
                            StoreError::invalid_record("beat refs must be id strings")
                        })?;
                        if !known.iter().any(|k| k == target) {
                            return Err(StoreError::new(
                                "graph_dangling_ref",
                                format!("beat references undeclared {what} {target}"),
                            ));
                        }
                    }
                }
            }
        }
        if let Some(quests) = beat.get("quests") {
            let quests = quests
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("beat quests must be an array"))?;
            for quest in quests {
                req_text(quest, "id", MAX_ID_CHARS)?;
                req_text(quest, "title", MAX_NAME_CHARS)?;
                if let Some(flag) = quest.get("objective_flag") {
                    let flag = flag.as_str().ok_or_else(|| {
                        StoreError::invalid_record("quest objective_flag must be a string")
                    })?;
                    if !flags.contains(flag) {
                        return Err(StoreError::new(
                            "flag_undeclared",
                            format!("flag {flag} is not declared"),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}
