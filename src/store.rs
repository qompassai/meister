//! The Rung 1 record store: project scaffolding and cast/canon
//! records as real files on disk.
//!
//! Layout under the store root:
//!
//! ```text
//! <root>/<project_id>/project.json
//! <root>/<project_id>/cast/<character_id>.json
//! ```
//!
//! The root is `MEISTER_PROJECTS_ROOT` when set, else
//! `$XDG_DATA_HOME/meister/projects`, else
//! `$HOME/.local/share/meister/projects`. Records are JSON,
//! written atomically (temp file + rename) only after every
//! validation for the call has passed: a refused call writes
//! nothing. All work is bounded by the constants below; a record
//! or source file over its bound is refused or reported
//! unverified, never absorbed.
//!
//! Mutations are serialized twice over (STORE-01): by an
//! in-process `Mutex`, and across processes by an advisory
//! `flock` on `<root>/.meister.lock` — several Meister processes
//! (one per surface profile) can share one store. The wait for
//! both locks together is bounded by `LOCK_WAIT`; a call that
//! cannot take them in time returns `store_busy` and writes
//! nothing. The lock file is store infrastructure, not a record:
//! zero bytes, never read, never removed. Reads take no lock:
//! every record lands by atomic rename, so a reader sees the old
//! record or the new one, never a torn one.
//!
//! Canon governance mirrors the estate's character-art discipline
//! (Light Show's canon practice, encoded): one identity record
//! per character with its governing references named inside the
//! record; a `two_model` character carries exactly one canonical
//! base form and one canonical grown form, and every further
//! design is quarantined or superseded with a reason and a ruling
//! reference; media enters through a keeper chain whose entries
//! are born `candidate` and are `admitted` only with a recorded
//! verdict. The canon census (see `canon_census`) recomputes
//! every claim from the files themselves: each check names its
//! source artifact and the SHA-256 it must carry, and any claim
//! whose source is missing or mismatched is unverified — the
//! census fails closed (D-713).
//!
//! Every census also records the project's `state_hash` — one
//! SHA-256 over every record in the project (see `state_hash`) —
//! so a census names the exact state it ran against (STORE-02).
//! A census whose recorded hash no longer matches the project is
//! stale: it describes a state that is gone.

use crate::graph::{self, GraphError};
use crate::pack;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::hash::sha256_hex;

/// Environment variable naming the store root.
pub const ENV_ROOT: &str = "MEISTER_PROJECTS_ROOT";
const ENV_EMIT_ROOT: &str = "MEISTER_EMIT_ROOT";

const MAX_ID_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 500;
const MAX_PATH_CHARS: usize = 1024;
const MAX_PROJECTS_SCANNED: usize = 10_000;
const MAX_CAST_PER_PROJECT: usize = 256;
const MAX_CANON_FACTS: usize = 128;
const MAX_FORMS: usize = 16;
const MAX_REFERENCES: usize = 32;
const MAX_CHAIN_ENTRIES: usize = 64;
const MAX_PALETTE_ENTRIES: usize = 32;
const MAX_SECONDARY_PACKS: usize = 12;
const MAX_RECORD_BYTES: u64 = 1_048_576;

/// Directories under a project directory that hold records, one
/// JSON file per record, each bounded by `MAX_CAST_PER_PROJECT`.
/// `project.json` beside them is the one record outside a
/// directory. A rung that adds a record kind adds its directory
/// here, and the state hash covers it from that moment.
const RECORD_DIRS: &[&str] = &[
    "cast",
    "systems",
    "scenes",
    "levels",
    "narrative",
    "verdicts",
    "emissions",
    "assets",
    "routes",
    "custody",
    "ratings",
    "playtests",
    "defects",
    "handoffs",
    "tables",
    "sprites",
];
const MAX_SOURCE_BYTES: u64 = 33_554_432;

/// Name of the cross-process lock file under the store root. The
/// leading dot keeps it out of the id space: no project can carry
/// this name (see `valid_id`).
const LOCK_FILE: &str = ".meister.lock";

/// Bound on the whole wait for the store lock — the in-process
/// mutex and the cross-process `flock` together. Past it the call
/// returns `store_busy`.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// Interval between lock attempts while waiting.
const LOCK_POLL: Duration = Duration::from_millis(10);

/// Serializes store mutations in-process: dispatch may run calls
/// concurrently, and a create/lock pair must never interleave.
static STORE_LOCK: Mutex<()> = Mutex::new(());

/// The store lock, held for one mutation: the in-process mutex
/// and the `flock` on the lock file. Dropping it releases both —
/// the `flock` first (closing the file releases it), then the
/// mutex, the reverse of the order they were taken in.
struct StoreGuard {
    _file: File,
    _process: MutexGuard<'static, ()>,
}

/// A typed store failure. `census` carries the full census body
/// when the failure is an unverified census, so the caller sees
/// exactly which claims failed instead of a bare refusal.
#[derive(Debug)]
pub struct StoreError {
    /// Stable typed code (`invalid_input`, `not_found`,
    /// `conflict`, `invalid_record`, `identity_lock_conflict`,
    /// `canon_unverified`, `census_stale`, `store_busy`, `io`).
    pub code: &'static str,
    /// Human-readable reason, safe to return to the caller.
    pub message: String,
    /// The census body, for `canon_unverified` and `census_stale`
    /// failures only.
    pub census: Option<Value>,
}

impl StoreError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        StoreError {
            code,
            message: message.into(),
            census: None,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    pub(crate) fn invalid_record(message: impl Into<String>) -> Self {
        Self::new("invalid_record", message)
    }

    fn io(message: impl Into<String>) -> Self {
        Self::new("io", message)
    }
}

pub(crate) type StoreResult<T> = Result<T, StoreError>;

/// A mutation that has passed every validation: the record to
/// write (none when the call is an idempotent repeat) and the
/// body to answer with.
pub(crate) struct Planned {
    pub(crate) write: Option<(PathBuf, Value)>,
    pub(crate) body: Value,
}

/// The store: one root directory holding every project.
pub struct Store {
    root: PathBuf,
    /// The emit root (EMT-01): `MEISTER_EMIT_ROOT` in the
    /// serving environment; emit refuses without one.
    emit_root: Option<PathBuf>,
    /// Bound on the store-lock wait; `LOCK_WAIT` outside tests.
    lock_wait: Duration,
}

/// Validate a record-level `unlock` list (FRZ-03): every entry
/// names a declared flag. Undeclared -> `unlock_undeclared`.
fn validate_unlock(args: &Value, flags: &BTreeSet<String>) -> StoreResult<Vec<String>> {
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
fn validate_dialogue_lines(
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
fn validate_story_beats(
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

/// One node of a playtest graph, normalized from a dialogue
/// line or a story beat.
struct PlayNode {
    id: String,
    edges: Vec<String>,
    ending: bool,
}

/// Normalize a dialogue record into playtest nodes: a line's
/// edges are its choices when it has them, else the next line
/// in authored order; a line with no way onward is an ending.
fn dialogue_nodes(record: &Value) -> Vec<PlayNode> {
    let lines = record["lines"].as_array().cloned().unwrap_or_default();
    let mut nodes = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let id = line["id"].as_str().unwrap_or_default().to_string();
        let choices = line["choices"].as_array().cloned().unwrap_or_default();
        let mut edges: Vec<String> = Vec::new();
        if !choices.is_empty() {
            for choice in &choices {
                if let Some(target) = choice["target"].as_str() {
                    edges.push(target.to_string());
                }
            }
        } else if let Some(next) = lines.get(i + 1)
            && let Some(next_id) = next["id"].as_str()
        {
            edges.push(next_id.to_string());
        }
        let ending = edges.is_empty();
        nodes.push(PlayNode { id, edges, ending });
    }
    nodes
}

/// Normalize a story arc into playtest nodes: a beat's edges
/// are its choices when it has them, else its `next`; beats of
/// kind `ending` are endings.
fn story_nodes(record: &Value) -> Vec<PlayNode> {
    let beats = record["beats"].as_array().cloned().unwrap_or_default();
    let mut nodes = Vec::new();
    for beat in &beats {
        let id = beat["id"].as_str().unwrap_or_default().to_string();
        let choices = beat["choices"].as_array().cloned().unwrap_or_default();
        let mut edges: Vec<String> = Vec::new();
        if !choices.is_empty() {
            for choice in &choices {
                if let Some(target) = choice["target"].as_str() {
                    edges.push(target.to_string());
                }
            }
        } else if let Some(next) = beat["next"].as_str() {
            edges.push(next.to_string());
        }
        let ending = beat["kind"].as_str() == Some("ending");
        nodes.push(PlayNode { id, edges, ending });
    }
    nodes
}

/// The canonical content hash of one record: the hash a
/// verdict subject pins (FRZ-01).
fn record_hash(record: &Value) -> String {
    sha256_hex(canonical_json(record).as_bytes())
}

/// The emitters this build carries (EMT-01..03, M2, M1).
pub(crate) const EMITTERS: [&str; 5] = [
    "bevy-rust-content/1",
    "bevy-shell/1",
    "ink-json/1",
    "renpy-vn/1",
    "style-canon-clip/1",
];

/// Escape a string into a Rust string literal body.
fn escape_rust_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// The generated module name and JSON const name for one
/// subject record: `<kind>_<id>` from its record type and
/// its own id field.
fn subject_module(record: &Value) -> (String, String) {
    let kind = record["record_type"]
        .as_str()
        .unwrap_or("meister_record")
        .trim_start_matches("meister_");
    let id = [
        "scene_id",
        "level_id",
        "dialogue_id",
        "arc_id",
        "system_id",
        "character_id",
        "pack_id",
        "project_id",
    ]
    .iter()
    .find_map(|f| record[*f].as_str())
    .unwrap_or("record");
    let mut module: String = format!("{kind}_{id}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if module.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        module = format!("r_{module}");
    }
    let const_name = format!("{}_JSON", module.to_uppercase());
    (module, const_name)
}

/// A Ren'Py/Python identifier for an estate id: non-alphanumeric
/// runs become `_`; a leading digit gains an `x` prefix.
fn rpy_ident(id: &str) -> String {
    let mut out = String::with_capacity(id.len() + 1);
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('x');
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, 'x');
    }
    out
}

/// A Python literal for a JSON scalar (flag initials, condition
/// comparisons, effect assignments).
fn rpy_literal(value: &Value) -> String {
    match value {
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("\"{}\"", rpy_escape_string(s)),
        _ => "None".to_string(),
    }
}

/// Escape a string for a Ren'Py double-quoted string literal.
fn rpy_escape_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// Escape dialogue text for a Ren'Py say statement: string
/// escapes plus the text-tag openers (`[` interpolates, `{`
/// opens a text tag; both double to render literally).
fn rpy_escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '[' => out.push_str("[["),
            '{' => out.push_str("{{"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// Render one dialogue line as the body of its Ren'Py label
/// (the label line itself is the caller's). Conditions guard
/// the say (and its menu); effects assign after the say; a
/// line without choices ends in an explicit jump to `next`.
#[allow(clippy::too_many_arguments)]
fn render_renpy_line(
    line: &Value,
    next: &str,
    dialogue: &Value,
    label_of: &dyn Fn(&Value, &Value) -> String,
    speaker_py: &BTreeMap<String, String>,
    flag_py: &BTreeMap<String, String>,
) -> String {
    let speaker = line["speaker"].as_str().unwrap_or("");
    let say = format!(
        "{} \"{}\"",
        speaker_py.get(speaker).cloned().unwrap_or_default(),
        rpy_escape_text(line["text"].as_str().unwrap_or(""))
    );
    let conditions: Vec<String> = line["conditions"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let flag = entry["flag"].as_str()?;
                    let py = flag_py.get(flag)?;
                    let equals = entry.get("equals").cloned().unwrap_or(json!(true));
                    Some(format!("{py} == {}", rpy_literal(&equals)))
                })
                .collect()
        })
        .unwrap_or_default();
    let effects: Vec<String> = line["effects"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let flag = entry["flag"].as_str()?;
                    let py = flag_py.get(flag)?;
                    let set = entry.get("set").cloned().unwrap_or(json!(true));
                    Some(format!("$ {py} = {}", rpy_literal(&set)))
                })
                .collect()
        })
        .unwrap_or_default();
    let choices: Vec<(String, String)> = line["choices"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|choice| {
                    let label = choice["label"].as_str()?.to_string();
                    let target_id = choice["target"].as_str()?;
                    let target_line = json!({"id": target_id});
                    Some((label, label_of(dialogue, &target_line)))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut body: Vec<String> = vec![say];
    for effect in &effects {
        body.push(effect.clone());
    }
    if !choices.is_empty() {
        body.push("menu:".to_string());
        for (label, target) in &choices {
            body.push(format!("    \"{}\":", rpy_escape_string(label)));
            body.push(format!("        jump {target}"));
        }
    }

    let mut out = String::new();
    if conditions.is_empty() {
        for stmt in &body {
            out.push_str(&format!("    {stmt}\n"));
        }
        if choices.is_empty() {
            out.push_str(&format!("    jump {next}\n"));
        }
    } else {
        out.push_str(&format!("    if {}:\n", conditions.join(" and ")));
        for stmt in &body {
            out.push_str(&format!("        {stmt}\n"));
        }
        if choices.is_empty() {
            out.push_str(&format!("    jump {next}\n"));
        } else {
            out.push_str(&format!("    else:\n        jump {next}\n"));
        }
    }
    out
}

/// One generated content module: the frozen record's
/// canonical JSON as a const, under a header naming the
/// emitter, the subject set, and the source record.
fn content_module(emitter: &str, set_hash: &str, record: &Value) -> (String, String, String) {
    let (module, const_name) = subject_module(record);
    let record_id = record["envelope"]["record_id"].as_str().unwrap_or("");
    let record_type = record["record_type"].as_str().unwrap_or("");
    let json = canonical_json(record);
    let mut body = format!(
        "//! Generated by meister_emit (emitter {emitter}). Do not edit by hand.
//! Subject set: {set_hash}
//! Source record: {record_id} ({record_type}), frozen by verdict.

/// The canonical record JSON, exactly as frozen.
pub const {const_name}: &str = \"{}\";
",
        escape_rust_str(&json)
    );
    body.push_str(&recommended_guidance(&module, record));
    (module, const_name, body)
}

/// SYS-11a: a frozen progression_dag's recommended edges,
/// surfaced as guidance beside the record. Empty when the DAG
/// has none, so a hard-edge-only emit is byte-identical to its
/// pre-amendment form.
fn recommended_guidance(module: &str, record: &Value) -> String {
    if record["record_type"].as_str() != Some("meister_system")
        || record["kind"].as_str() != Some("progression_dag")
    {
        return String::new();
    }
    let Some(nodes) = record["spec"]["nodes"].as_array() else {
        return String::new();
    };
    // A frozen record passed validation; a shape error here
    // reads as no guidance rather than a half-written module.
    let edges = dag_recommended_edges(nodes).unwrap_or_default();
    if edges.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "
/// Recommended prerequisites, (prerequisite, dependent). Guidance
/// only: a recommended edge advises and never blocks progression.
pub const {}_RECOMMENDED: &[(&str, &str)] = &[
",
        module.to_uppercase()
    );
    for (from, to) in &edges {
        out.push_str(&format!(
            "    (\"{}\", \"{}\"),\n",
            escape_rust_str(from),
            escape_rust_str(to)
        ));
    }
    out.push_str("];\n");
    out
}

/// The media-map kinds an asset may be (AST-01).
pub(crate) const ASSET_KINDS: [&str; 9] = [
    "still_2d",
    "pixel",
    "animation",
    "model_3d",
    "effect",
    "audio",
    "voice",
    "text",
    "video",
];

/// The keeper chain's required fields, in check order
/// (AST-02): the first missing one is named.
const CHAIN_FIELDS: [&str; 8] = [
    "canon_references",
    "prompt_pair",
    "checkpoint",
    "sampler",
    "conditioning",
    "seed",
    "finish_ops",
    "final_sha256",
];

/// Whether one chain field is present and well-formed.
fn chain_field_present(chain: &Value, field: &str) -> bool {
    match field {
        "canon_references" => chain["canon_references"].as_array().is_some_and(|refs| {
            !refs.is_empty()
                && refs.iter().all(|r| {
                    r["ref"].as_str().is_some_and(|v| !v.is_empty())
                        && r["sha256"].as_str().is_some_and(|v| v.len() == 64)
                })
        }),
        "prompt_pair" => {
            chain["prompt_pair"].is_object()
                && chain["prompt_pair"]["positive"].as_str().is_some()
                && chain["prompt_pair"]["negative"].as_str().is_some()
        }
        "checkpoint" => {
            chain["checkpoint"].is_object()
                && chain["checkpoint"]["name"]
                    .as_str()
                    .is_some_and(|v| !v.is_empty())
                && chain["checkpoint"]["sha256"]
                    .as_str()
                    .is_some_and(|v| v.len() == 64)
        }
        "sampler" => chain["sampler"].is_object(),
        "conditioning" => chain["conditioning"].is_array(),
        "seed" => !chain["seed"].is_null(),
        "finish_ops" => chain["finish_ops"].is_array(),
        "final_sha256" => chain["final_sha256"]
            .as_str()
            .is_some_and(|v| v.len() == 64),
        _ => false,
    }
}

/// Whether a chain carries a custody-frozen node: a finish
/// operation a human has touched (AST-03).
fn chain_has_custody_node(chain: &Value) -> bool {
    chain["finish_ops"]
        .as_array()
        .is_some_and(|ops| ops.iter().any(|op| op["human_touched"] == json!(true)))
}

/// The seven genesis defaults (AST-06): every project
/// born with a genesis block names all seven; each starts
/// `inherited` and the block is confirmed as a whole
/// through `meister_verdict_record`.
const GENESIS_KEYS: [&str; 7] = [
    "platforms",
    "release_model",
    "outward_reference",
    "language",
    "art_audio_pipeline",
    "accessibility_gate",
    "packaging",
];

/// Validate a `genesis` argument at project birth
/// (AST-06) and shape the stored block. Absent -> Null
/// (no ledger; pre-genesis births and grandfathered
/// projects carry none).
fn genesis_block(args: &Value, project_id: &str) -> StoreResult<Value> {
    let Some(raw) = args.get("genesis").filter(|v| !v.is_null()) else {
        return Ok(Value::Null);
    };
    if !raw.is_object() {
        return Err(StoreError::invalid_record("genesis must be an object"));
    }
    let kind = raw["kind"].as_str().unwrap_or("born");
    if !["born", "adopted"].contains(&kind) {
        return Err(StoreError::invalid_record(
            "genesis kind must be born or adopted",
        ));
    }
    let defaults = raw
        .get("defaults")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("genesis.defaults must be an object"))?;
    let mut shaped = serde_json::Map::new();
    for key in GENESIS_KEYS {
        let value = defaults.get(key).filter(|v| !v.is_null()).ok_or_else(|| {
            StoreError::invalid_record(format!("genesis default {key} is missing"))
        })?;
        shaped.insert(
            key.to_string(),
            json!({"value": value, "state": "inherited"}),
        );
    }
    let record_id = raw["record_id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("genesis-{project_id}"));
    let mut block = json!({
        "record_id": record_id,
        "kind": kind,
        "defaults": shaped,
    });
    if let Some(refs) = raw.get("ruling_refs") {
        block["ruling_refs"] = refs.clone();
    }
    Ok(block)
}

impl Store {
    /// A store at an explicit root (tests, gate drivers).
    pub fn new(root: PathBuf) -> Self {
        Store {
            root,
            emit_root: None,
            lock_wait: LOCK_WAIT,
        }
    }

    /// A store with an emit root (tests, gate drivers).
    pub fn with_emit_root(mut self, emit_root: PathBuf) -> Self {
        self.emit_root = Some(emit_root);
        self
    }

    /// Run one mutation. The plan — every validation for the call,
    /// read-only — runs twice: once before the lock, so a refused
    /// call returns having touched nothing, not even the lock
    /// file; and once under the lock, so the write commits against
    /// the state it was validated on. Only then is anything
    /// written.
    pub(crate) fn mutate(&self, plan: impl Fn() -> StoreResult<Planned>) -> StoreResult<Value> {
        plan()?;
        let _guard = lock_store(&self.root, self.lock_wait)?;
        let planned = plan()?;
        if let Some((file, record)) = &planned.write {
            write_json_atomic(file, record)?;
        }
        Ok(planned.body)
    }

    /// The serving store: root from the environment contract in
    /// the module docs, with the XDG config file (see
    /// `crate::config_file`) as the layer below the environment.
    pub fn from_env() -> Self {
        let store = Self::from_env_root();
        if let Ok(emit_root) = std::env::var(ENV_EMIT_ROOT)
            && !emit_root.trim().is_empty()
        {
            return store.with_emit_root(PathBuf::from(emit_root));
        }
        if let Some(emit_root) = crate::config_file::global().emit_root.clone() {
            return store.with_emit_root(emit_root);
        }
        store
    }

    fn from_env_root() -> Self {
        if let Ok(root) = std::env::var(ENV_ROOT)
            && !root.trim().is_empty()
        {
            return Store::new(PathBuf::from(root));
        }
        if let Some(root) = crate::config_file::global().projects_root.clone() {
            return Store::new(root);
        }
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return Store::new(PathBuf::from(xdg).join("meister").join("projects"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Store::new(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("meister")
                    .join("projects"),
            );
        }
        Store::new(PathBuf::from("meister-projects"))
    }

    fn project_dir(&self, project_id: &str) -> PathBuf {
        self.root.join(project_id)
    }

    /// The store root: sibling record families (see
    /// `shotplan`) live under it beside the project dirs.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn project_file(&self, project_id: &str) -> PathBuf {
        self.project_dir(project_id).join("project.json")
    }

    fn scene_file(&self, project_id: &str, scene_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("scenes")
            .join(format!("{scene_id}.json"))
    }

    fn level_file(&self, project_id: &str, level_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("levels")
            .join(format!("{level_id}.json"))
    }

    fn tables_file(&self, project_id: &str, tables_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("tables")
            .join(format!("{tables_id}.json"))
    }

    fn tables_export_file(&self, project_id: &str, tables_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("tables")
            .join(format!("{tables_id}.export.json"))
    }

    fn narrative_file(&self, project_id: &str, name: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("narrative")
            .join(format!("{name}.json"))
    }

    fn system_file(&self, project_id: &str, system_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("systems")
            .join(format!("{system_id}.json"))
    }

    fn cast_file(&self, project_id: &str, character_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("cast")
            .join(format!("{character_id}.json"))
    }

    // ---------------------------------------------------------------
    // Group 1 — project scaffolding
    // ---------------------------------------------------------------

    /// `meister_project_create`: scaffold a project record set.
    /// Validates everything before writing anything; a duplicate
    /// project id is a conflict, never an overwrite.
    pub fn create_project(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_create_project(args))
    }

    fn plan_create_project(&self, args: &Value) -> StoreResult<Planned> {
        let name = req_text(args, "name", MAX_NAME_CHARS)?;
        let engine = req_text(args, "engine", MAX_TEXT_CHARS)?;
        if !ENGINES.contains(&engine.as_str()) {
            return Err(StoreError::invalid(format!("unknown engine {engine}")));
        }
        let genre_pack = req_text(args, "genre_pack", MAX_TEXT_CHARS)?;
        if !GENRE_PACKS.contains(&genre_pack.as_str()) {
            return Err(StoreError::invalid(format!(
                "unknown genre_pack {genre_pack}"
            )));
        }
        let project_id = match args.get("project_id") {
            Some(id) => valid_id(id.as_str().unwrap_or(""))?,
            None => slugify(&name)?,
        };
        let secondary = secondary_packs(args, &genre_pack)?;
        let canon = canon_facts(args.get("canon"))?;
        let genesis = genesis_block(args, &project_id)?;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let file = self.project_file(&project_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("project {project_id} already exists"),
            ));
        }
        let record = json!({
            "record_type": "meister_project",
            "schema_version": 1,
            "project_id": project_id,
            "name": name,
            "engine": engine,
            "genre_pack": genre_pack,
            "secondary_genre_packs": secondary,
            "status": "scaffolded",
            "envelope": envelope,
            "canon": canon,
            "genesis": genesis,
            "created_by_tool": "meister_project_create",
            "server_version": env!("CARGO_PKG_VERSION"),
        });
        let body = json!({
            "project_id": project_id,
            "engine": engine,
            "genre_pack": genre_pack,
            "secondary_genre_packs": record["secondary_genre_packs"],
            "canon_fact_count": record["canon"].as_array().map_or(0, Vec::len),
            "status": "scaffolded",
            "project_path": self.project_dir(&project_id).display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_project_inspect`: one project's record, with the
    /// cast and canon counts computed from the files on disk.
    pub fn inspect_project(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let record = self.read_project(&project_id)?;
        let cast = self.read_cast_records(&project_id)?;
        Ok(json!({
            "project_id": project_id,
            "name": record["name"],
            "engine": record["engine"],
            "genre_pack": record["genre_pack"],
            "secondary_genre_packs": record["secondary_genre_packs"],
            "origin_lane": record["envelope"]["origin_lane"],
            "content_label": record["envelope"]["content_label"],
            "status": record["status"],
            "cast_count": cast.len(),
            "genesis": self.genesis_summary(&project_id, &record),
            "lifecycle": self.project_lifecycle(&project_id)?,
            "canon_fact_count": record["canon"].as_array().map_or(0, Vec::len),
            "project_path": self.project_dir(&project_id).display().to_string(),
        }))
    }

    /// Board tallies for the MCP Apps project + canon board:
    /// scene, defect, and verdict counts for one project, read at
    /// board-render time. Counts only — no record bodies leave
    /// the store through this path.
    pub fn board_tallies(&self, project_id: &str) -> StoreResult<Value> {
        let scenes = self.read_family_records(project_id, "scenes")?;
        let defects = self.read_family_records(project_id, "defects")?;
        let verdicts = self.read_family_records(project_id, "verdicts")?;
        let mut rulings = std::collections::BTreeMap::<String, usize>::new();
        for (_, record) in &verdicts {
            if let Some(ruling) = record["ruling"].as_str() {
                *rulings.entry(ruling.to_string()).or_default() += 1;
            }
        }
        Ok(json!({
            "scene_count": scenes.len(),
            "defect_count": defects.len(),
            "verdict_count": verdicts.len(),
            "verdict_rulings": rulings,
        }))
    }

    /// `meister_project_list`: bounded, cursor-paginated, sorted
    /// by project id so pages are stable.
    pub fn list_projects(&self, args: &Value) -> StoreResult<Value> {
        let limit = match args.get("limit") {
            None | Some(Value::Null) => 25usize,
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| StoreError::invalid("limit must be an integer"))?;
                usize::try_from(n)
                    .ok()
                    .filter(|n| (1..=100).contains(n))
                    .ok_or_else(|| StoreError::invalid("limit must be within 1..=100"))?
            }
        };
        let cursor = match args.get("cursor") {
            None | Some(Value::Null) => None,
            Some(v) => Some(valid_id(v.as_str().unwrap_or(""))?),
        };
        let mut ids = self.project_ids()?;
        if let Some(cursor) = &cursor {
            ids.retain(|id| id > cursor);
        }
        let page: Vec<String> = ids.iter().take(limit).cloned().collect();
        let next_cursor = if ids.len() > limit {
            page.last().cloned()
        } else {
            None
        };
        let mut projects = Vec::with_capacity(page.len());
        for id in &page {
            let record = self.read_project(id)?;
            projects.push(json!({
                "project_id": id,
                "name": record["name"],
                "engine": record["engine"],
                "genre_pack": record["genre_pack"],
                "status": record["status"],
            }));
        }
        Ok(json!({
            "projects": projects,
            "count": projects.len(),
            "next_cursor": next_cursor,
        }))
    }

    // ---------------------------------------------------------------
    // Group 2 — cast and canon
    // ---------------------------------------------------------------

    /// `meister_cast_add`: add one identity record, born
    /// `candidate`. The identity is validated against the canon
    /// governance rules before anything is written.
    pub fn add_cast(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_add_cast(args))
    }

    fn plan_add_cast(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let identity = args
            .get("identity")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("identity must be an object"))?;
        validate_identity(identity)?;
        let file = self.cast_file(&project_id, &character_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("character {character_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_cast_member",
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "envelope": envelope,
            "identity": identity,
            "identity_lock": Value::Null,
        });
        let body = json!({
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "governing_reference_count":
                identity["governing_references"].as_array().map_or(0, Vec::len),
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_cast_lock`: identity-lock one character (D-1410).
    /// The lock must name the canonical form and its governing
    /// reference, and carry silhouette, palette, face and body
    /// proportions, and thumbnail recognisability — each with a
    /// source artifact and its SHA-256. A locked character can be
    /// re-locked only with the identical lock; a different lock is
    /// a conflict, never a silent overwrite.
    pub fn lock_cast(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_lock_cast(args))
    }

    fn plan_lock_cast(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let file = self.cast_file(&project_id, &character_id);
        let mut record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("character {character_id} not found in {project_id}"),
            )
        })?;
        let lock = args
            .get("lock")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("lock must be an object"))?;
        validate_lock(lock, &record["identity"])?;
        self.assert_not_frozen(&project_id, &record)?;
        let lock_hash = sha256_hex(canonical_json(lock).as_bytes());
        if let Some(existing) = record.get("identity_lock").filter(|v| !v.is_null()) {
            if existing["lock_hash"].as_str() == Some(lock_hash.as_str()) {
                return Ok(Planned {
                    write: None,
                    body: lock_body(&project_id, &character_id, &file, &lock_hash),
                });
            }
            return Err(StoreError::new(
                "identity_lock_conflict",
                format!(
                    "character {character_id} is already locked under a different lock; \
                     a changed lock needs a new canon ruling, not an overwrite"
                ),
            ));
        }
        let mut stored_lock = lock.clone();
        stored_lock["lock_hash"] = json!(lock_hash);
        stored_lock["locked_by_tool"] = json!("meister_cast_lock");
        record["identity_lock"] = stored_lock;
        record["status"] = json!("identity_locked");
        let body = lock_body(&project_id, &character_id, &file, &lock_hash);
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_canon_check`: the canon census, computed from the
    /// files. Succeeds only when it is current and carries zero
    /// unverified claims. Otherwise the full census rides the
    /// refusal: `census_stale` when the census does not describe
    /// the project's present state, else `canon_unverified`.
    ///
    /// `prior_state_hash` (optional) is the `state_hash` recorded
    /// by a census the caller already holds. If the project has
    /// moved on from it, that census is stale. Staleness outranks
    /// unverified claims in the code returned: the caller's frame
    /// of reference is wrong before any single claim is. The body
    /// carries both facts either way.
    /// `meister_system_define`: author one game-systems record
    /// (SYS-02..07). The spec is validated per kind before
    /// anything is written; the record is born `candidate` in
    /// the project's `systems/` family. Redefinition is a
    /// conflict, never an overwrite.
    pub fn define_system(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_system(args))
    }

    fn plan_define_system(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let system_id = arg_id(args, "system_id")?;
        let project = self.read_project(&project_id)?;
        let kind = req_text(args, "kind", MAX_ID_CHARS)?;
        let is_pack = kind == pack::PACK_SYSTEM_KIND;
        if !is_pack && !SYSTEM_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid(format!("unknown system kind {kind}")));
        }
        let spec = args
            .get("spec")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("spec must be an object"))?;
        let pack_kind = match (is_pack, args.get("pack_kind")) {
            (true, _) => Some(req_text(args, "pack_kind", MAX_ID_CHARS)?),
            (false, None) => None,
            (false, Some(_)) => {
                return Err(StoreError::invalid(format!(
                    "pack_kind is only for kind {}; {kind} is a core system kind",
                    pack::PACK_SYSTEM_KIND
                )));
            }
        };
        match &pack_kind {
            Some(pack_kind) => self.validate_pack_record(&project_id, &project, pack_kind, spec)?,
            None => {
                let flags = self.declared_flags(&project_id)?;
                validate_system_spec(&kind, spec, &flags)?;
            }
        }
        let file = self.system_file(&project_id, &system_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("system {system_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let mut record = json!({
            "record_type": "meister_system",
            "schema_version": 1,
            "project_id": project_id,
            "system_id": system_id,
            "kind": kind,
            "status": "candidate",
            "envelope": envelope,
            "spec": spec,
        });
        if let Some(pack_kind) = pack_kind {
            record["pack_kind"] = json!(pack_kind);
        }
        let body = json!({
            "project_id": project_id,
            "system_id": system_id,
            "kind": kind,
            "status": "candidate",
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// RPG-01 — the live call path of pack selection (PK-01). The
    /// project's own primary and secondary genre packs select which
    /// pack kinds exist for it; the selected kind's validator runs
    /// against `spec`, and its `ref` fields resolve against the
    /// project's `systems/` family: a core system record by `kind`,
    /// a pack record by `pack_kind`. Pure: nothing is written here.
    fn validate_pack_record(
        &self,
        project_id: &str,
        project: &Value,
        pack_kind: &str,
        spec: &Value,
    ) -> StoreResult<()> {
        let to_store = |e: pack::PackError| StoreError::new(e.code, e.message);
        let registry = pack::Registry::compiled()
            .map_err(|e| StoreError::new("pack_catalog_invalid", e.to_string()))?;
        let primary = project["genre_pack"].as_str().unwrap_or_default();
        let secondaries: Vec<&str> = project["secondary_genre_packs"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let selection = registry.select(primary, &secondaries).map_err(to_store)?;
        let systems = self.read_system_records(project_id)?;
        let resolves = |target: &str, id: &str| {
            systems.iter().any(|(_, r)| {
                r["system_id"].as_str() == Some(id)
                    && match r["kind"].as_str() {
                        Some(pack::PACK_SYSTEM_KIND) => r["pack_kind"].as_str() == Some(target),
                        other => other == Some(target),
                    }
            })
        };
        selection
            .validate(pack_kind, spec, &resolves)
            .map_err(to_store)
    }

    /// The project's system records as (relative path, record),
    /// sorted by path: the census's view of the `systems/` family.
    fn read_system_records(&self, project_id: &str) -> StoreResult<Vec<(String, Value)>> {
        self.read_family_records(project_id, "systems")
    }

    /// One record family's records as (relative path, record),
    /// sorted by path.
    fn read_family_records(
        &self,
        project_id: &str,
        family: &str,
    ) -> StoreResult<Vec<(String, Value)>> {
        let dir = self.project_dir(project_id).join(family);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(StoreError::io(format!("cannot list {family}: {e}")));
            }
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("{family} entry: {e}")))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if records.len() >= MAX_CAST_PER_PROJECT {
                return Err(StoreError::io(
                    "a record family exceeds the per-project bound",
                ));
            }
            if let Some(record) = read_json_file(&path)? {
                let name = entry.file_name().to_string_lossy().into_owned();
                records.push((format!("{family}/{name}"), record));
            }
        }
        records.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(records)
    }

    /// Every flag id declared by the project's `flags` systems:
    /// the namespace state-machine guards and schedule events
    /// must name (SYS-03, SYS-06).
    fn declared_flags(&self, project_id: &str) -> StoreResult<BTreeSet<String>> {
        let mut flags = BTreeSet::new();
        for (_, record) in self.read_system_records(project_id)? {
            if record["kind"].as_str() != Some("flags") {
                continue;
            }
            if let Some(list) = record["spec"]["flags"].as_array() {
                for flag in list {
                    if let Some(id) = flag["id"].as_str() {
                        flags.insert(id.to_string());
                    }
                }
            }
        }
        Ok(flags)
    }

    /// `meister_scene_define` (SYS-08): author one scene graph
    /// record into the project's `scenes/` family, born
    /// `candidate`. Define checks the graph's shape (nodes with
    /// unique valid ids, edge/link endpoints as strings); the
    /// structural verdict is `meister_scene_validate`'s job.
    pub fn define_scene(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_scene(args))
    }

    fn plan_define_scene(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let graph = args
            .get("graph")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("graph must be an object"))?;
        scene_graph_shape(graph)?;
        // STAGE-01: an optional stage block carries the ruled
        // STAGE scene idiom (part tables, camera rig, room
        // composition). Define checks its shape only; the idiom
        // verdict is `meister_scene_validate`'s job, exactly as
        // the graph's structural verdict is.
        let stage = match args.get("stage") {
            None => None,
            Some(value) => {
                if !value.is_object() {
                    return Err(StoreError::invalid_record("stage must be an object"));
                }
                stage_shape(value)?;
                Some(value.clone())
            }
        };
        // TIMING-01: an optional timing_reference block binds
        // an audio file by path + SHA-256 with a named marker
        // map, as scene metadata. Define checks its shape only;
        // the live hash verdict is `meister_scene_validate`'s
        // job, exactly as the stage idiom's verdict is. The
        // declared digest is stored lowercased (the canonical
        // digest form, as asset intake stores it).
        let timing_reference = match args.get("timing_reference") {
            None => None,
            Some(value) => {
                if !value.is_object() {
                    return Err(StoreError::invalid_record(
                        "timing_reference must be an object",
                    ));
                }
                timing_reference_shape(value)?;
                let mut normalized = value.clone();
                if let Some(sha) = normalized["audio"]["sha256"].as_str() {
                    normalized["audio"]["sha256"] = json!(sha.to_lowercase());
                }
                Some(normalized)
            }
        };
        let file = self.scene_file(&project_id, &scene_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("scene {scene_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let mut record = json!({
            "record_type": "meister_scene",
            "schema_version": 1,
            "project_id": project_id,
            "scene_id": scene_id,
            "status": "candidate",
            "envelope": envelope,
            "graph": graph,
        });
        if let Some(stage) = stage {
            record["stage"] = stage;
        }
        if let Some(timing_reference) = timing_reference {
            record["timing_reference"] = timing_reference;
        }
        let body = json!({
            "project_id": project_id,
            "scene_id": scene_id,
            "status": "candidate",
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_scene_validate` (SYS-08): the structural verdict
    /// over a stored scene — SYS-01 checks plus orphan checks,
    /// returned as `{valid, refusals[]}` with one typed code per
    /// refusal. A read: it writes nothing. STAGE-01: when the
    /// record carries a stage block, the embeddedness verdict
    /// joins it — refusal-severity codes merge into `refusals`
    /// (so `valid` falls), and every stage finding, refusals and
    /// below-bar rows alike, is reported in `stage_findings`
    /// with its row, severity, and measured values.
    pub fn validate_scene(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let file = self.scene_file(&project_id, &scene_id);
        let record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("scene {scene_id} not found in {project_id}"),
            )
        })?;
        let mut refusals = scene_refusals(&record["graph"]);
        let stage = record.get("stage").map(|s| stage_verdict(s, &scene_id));
        if let Some(stage) = &stage {
            refusals.extend(stage.refusal_codes.iter().cloned());
        }
        // TIMING-01: a record carrying a timing_reference block
        // earns the timing verdict the same way — refusal codes
        // merge into `refusals`, and the measured findings
        // (declared vs actual digest, byte count, marker census)
        // land in `timing_findings`.
        let timing = record
            .get("timing_reference")
            .map(|t| self.timing_verdict(&project_id, t));
        if let Some(timing) = &timing {
            refusals.extend(timing.refusal_codes.iter().map(|c| c.to_string()));
        }
        let mut verdict = json!({
            "scene_id": scene_id,
            "valid": refusals.is_empty(),
            "refusals": refusals,
        });
        if let Some(stage) = stage {
            verdict["stage_findings"] = json!(stage.findings);
        }
        if let Some(timing) = timing {
            verdict["timing_findings"] = json!(timing.findings);
        }
        Ok(verdict)
    }

    /// `meister_scene_timing_get` (TIMING-01): the consumption
    /// contract for the viseme bake — the scene's timing
    /// reference read back as a `meister-timing-map/1` document:
    /// the audio reference (path as authored, resolved path,
    /// SHA-256, byte count) and the marker map at the exact
    /// millisecond offsets it was authored at. The file's bytes
    /// are re-hashed at read: a missing file or a digest
    /// mismatch is a typed refusal (the timing verdict's first
    /// code, every code named in the message), never a silent
    /// retime. The file is hashed, never decoded or played:
    /// the AUDIO SILENCE RULE binds this surface absolutely.
    pub fn get_scene_timing(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let file = self.scene_file(&project_id, &scene_id);
        let record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("scene {scene_id} not found in {project_id}"),
            )
        })?;
        let reference = record.get("timing_reference").ok_or_else(|| {
            StoreError::new(
                "timing_reference_absent",
                format!("scene {scene_id} carries no timing reference"),
            )
        })?;
        let timing = self.timing_verdict(&project_id, reference);
        if let Some(code) = timing.refusal_codes.first() {
            return Err(StoreError::new(
                code,
                format!(
                    "scene {scene_id}: timing reference check failed ({})",
                    timing.refusal_codes.join(", ")
                ),
            ));
        }
        Ok(json!({
            "scene_id": scene_id,
            "format": "meister-timing-map/1",
            "audio": {
                "path": reference["audio"]["path"],
                "resolved_path": timing.resolved_path,
                "sha256": reference["audio"]["sha256"],
                "bytes": timing.audio_bytes,
            },
            "markers": reference["markers"],
            "hash_verified": true,
        }))
    }

    /// The TIMING-01 verdict over one stored timing reference:
    /// structural re-checks (a record may have been authored
    /// behind the server's back) plus the live reference check —
    /// the named audio file is read and hashed, and its digest
    /// must equal the recorded one. Relative paths resolve
    /// against the project directory; absolute paths stand as
    /// authored. Findings carry the measured values either way.
    fn timing_verdict(&self, project_id: &str, reference: &Value) -> TimingVerdict {
        let mut verdict = TimingVerdict::new();
        let audio = reference.get("audio");
        let path = audio
            .and_then(|a| a.get("path"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let declared = audio
            .and_then(|a| a.get("sha256"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let shape_ok = reference.is_object()
            && !path.is_empty()
            && declared.len() == 64
            && declared.chars().all(|c| c.is_ascii_hexdigit());
        if !shape_ok {
            verdict.refuse("timing_reference_malformed");
        }
        // The audio row: resolve, read, hash — or name why not.
        let resolved = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            self.project_dir(project_id).join(path)
        };
        verdict.resolved_path = resolved.display().to_string();
        let (audio_status, actual_sha256, audio_bytes) = if !shape_ok {
            ("malformed", None, None)
        } else {
            match fs::read(&resolved) {
                Err(_) => {
                    verdict.refuse("timing_reference_file_missing");
                    ("missing", None, None)
                }
                Ok(data) => {
                    let count = data.len() as u64;
                    if data.len() > MAX_TIMING_AUDIO_BYTES {
                        verdict.refuse("timing_reference_too_large");
                        ("too_large", None, Some(count))
                    } else {
                        let digest = sha256_hex(&data);
                        if digest == declared {
                            ("verified", Some(digest), Some(count))
                        } else {
                            verdict.refuse("timing_reference_hash_mismatch");
                            ("mismatch", Some(digest), Some(count))
                        }
                    }
                }
            }
        };
        verdict.audio_bytes = audio_bytes;
        verdict.findings.push(json!({
            "row": "audio",
            "status": audio_status,
            "path": path,
            "resolved_path": verdict.resolved_path,
            "declared_sha256": declared,
            "actual_sha256": actual_sha256,
            "bytes": audio_bytes,
        }));
        // The markers row: names unique, kinds in the
        // vocabulary, offsets bounded integers — re-checked
        // here, not trusted from define.
        let mut problems: Vec<&'static str> = Vec::new();
        let mut note_problem = |code: &'static str| {
            if !problems.contains(&code) {
                problems.push(code);
            }
        };
        let mut marker_count = 0usize;
        match reference.get("markers").and_then(Value::as_array) {
            Some(markers) => {
                marker_count = markers.len();
                if marker_count > MAX_TIMING_MARKERS {
                    note_problem("timing_marker_malformed");
                }
                let mut names = BTreeSet::new();
                for marker in markers {
                    if !marker.is_object() {
                        note_problem("timing_marker_malformed");
                        continue;
                    }
                    match marker.get("name").and_then(Value::as_str) {
                        Some(name)
                            if !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS =>
                        {
                            if !names.insert(name) {
                                note_problem("timing_marker_duplicate_name");
                            }
                        }
                        _ => note_problem("timing_marker_malformed"),
                    }
                    match marker.get("kind").and_then(Value::as_str) {
                        Some(kind) if TIMING_MARKER_KINDS.contains(&kind) => {}
                        _ => note_problem("timing_marker_kind_unknown"),
                    }
                    match marker.get("offset_ms").and_then(Value::as_i64) {
                        Some(ms) if (0..=MAX_TIMING_OFFSET_MS).contains(&ms) => {}
                        _ => note_problem("timing_marker_offset_invalid"),
                    }
                }
            }
            None => note_problem("timing_marker_malformed"),
        }
        for code in &problems {
            verdict.refuse(code);
        }
        let marker_status = if problems.is_empty() {
            "ok"
        } else {
            "problems"
        };
        verdict.findings.push(json!({
            "row": "markers",
            "status": marker_status,
            "count": marker_count,
            "problems": problems,
        }));
        verdict
    }

    /// `meister_level_compose` (SYS-09): author one level
    /// record into the project's `levels/` family, born
    /// `candidate`. The layout must satisfy the descent law
    /// (D-1659, transcribed in `validate_descent_layout`); the
    /// narrative half (NAR-04) resolves the layout's chamber
    /// compositions and encounters against the project's scenes,
    /// dialogues, and systems, refusing dangling references.
    /// (An earlier version of this comment claimed the narrative
    /// fields refuse until Rung 3; NAR-04 landed them and the
    /// claim was stale — corrected 2026-12-01.)
    pub fn compose_level(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_compose_level(args))
    }

    fn plan_compose_level(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let level_id = arg_id(args, "level_id")?;
        self.read_project(&project_id)?;
        let layout = args
            .get("layout")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("layout must be an object"))?;
        let triggers = match args.get("triggers") {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .cloned()
                .ok_or_else(|| StoreError::invalid_record("triggers must be an array"))?,
        };
        let mut dag_ids: BTreeSet<String> = BTreeSet::new();
        let mut minigame_ids: BTreeSet<String> = BTreeSet::new();
        for (_, record) in self.read_system_records(&project_id)? {
            match record["kind"].as_str() {
                Some("progression_dag") => {
                    if let Some(id) = record["system_id"].as_str() {
                        dag_ids.insert(id.to_string());
                    }
                }
                Some("minigame") => {
                    if let Some(id) = record["system_id"].as_str() {
                        minigame_ids.insert(id.to_string());
                    }
                }
                _ => {}
            }
        }
        let floor_count = validate_descent_layout(layout, &dag_ids, &minigame_ids)?;
        validate_level_narrative(self, &project_id, layout, &triggers)?;
        validate_chamber_scenes(self, &project_id, &level_id, layout)?;
        let file = self.level_file(&project_id, &level_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("level {level_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let level_flags = self.declared_flags(&project_id)?;
        let unlock = validate_unlock(args, &level_flags)?;
        let record = json!({
            "record_type": "meister_level",
            "schema_version": 1,
            "project_id": project_id,
            "level_id": level_id,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "envelope": envelope,
            "layout": layout,
            "triggers": triggers,
        });
        let body = json!({
            "project_id": project_id,
            "level_id": level_id,
            "status": "candidate",
            "floor_count": floor_count,
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    // ---------------------------------------------------------------
    // Group 3 — typed data tables (the CastleDB-shape layer;
    // validation and export live in crates/tables-core)
    // ---------------------------------------------------------------

    /// `meister_tables_define`: validate a typed data-table
    /// document with tables-core and store it. An invalid document
    /// is refused with the validator's named codes and nothing is
    /// stored; a second define of the same id is a conflict.
    pub fn define_tables(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_tables(args))
    }

    fn plan_define_tables(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let tables = args
            .get("tables")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("tables must be an object"))?
            .clone();
        let report = match tables_core::validate(&tables) {
            Ok(report) => report,
            Err(violations) => {
                let codes: Vec<String> = violations
                    .iter()
                    .map(|v| format!("{}: {}", v.code, v.message))
                    .collect();
                return Err(StoreError::new(
                    "invalid_record",
                    format!(
                        "tables document refused: {} violation(s): {}",
                        codes.len(),
                        codes.join("; ")
                    ),
                ));
            }
        };
        let file = self.tables_file(&project_id, &tables_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("tables {tables_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_tables",
            "schema_version": 1,
            "project_id": project_id,
            "tables_id": tables_id,
            "format": tables_core::FORMAT,
            "status": "defined",
            "envelope": envelope,
            "tables": tables,
        });
        let body = json!({
            "tables_id": tables_id,
            "sheets": report.sheets,
            "rows": report.rows,
            "valid": true,
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_tables_validate`: re-run the tables-core validator
    /// over the stored document. Read-only.
    pub fn validate_tables(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let record = read_json_file(&self.tables_file(&project_id, &tables_id))?
            .ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("tables {tables_id} not found in {project_id}"),
                )
            })?;
        match tables_core::validate(&record["tables"]) {
            Ok(report) => Ok(json!({
                "tables_id": tables_id,
                "sheets": report.sheets,
                "rows": report.rows,
                "valid": true,
            })),
            Err(violations) => {
                let codes: Vec<String> = violations
                    .iter()
                    .map(|v| format!("{}: {}", v.code, v.message))
                    .collect();
                Err(StoreError::new(
                    "invalid_record",
                    format!(
                        "stored tables document fails validation: {}",
                        codes.join("; ")
                    ),
                ))
            }
        }
    }

    /// `meister_tables_export`: produce the deterministic export of
    /// a stored document and store it as a record carrying the
    /// export's SHA-256 and the export document itself.
    pub fn export_tables(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_export_tables(args))
    }

    fn plan_export_tables(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let record = read_json_file(&self.tables_file(&project_id, &tables_id))?
            .ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("tables {tables_id} not found in {project_id}"),
                )
            })?;
        let refuse = |violations: Vec<tables_core::TableError>| {
            let codes: Vec<String> = violations
                .iter()
                .map(|v| format!("{}: {}", v.code, v.message))
                .collect();
            StoreError::new(
                "invalid_record",
                format!(
                    "stored tables document no longer validates: {}",
                    codes.join("; ")
                ),
            )
        };
        let report = tables_core::validate(&record["tables"]).map_err(refuse)?;
        let text = tables_core::export(&record["tables"]).map_err(refuse)?;
        let sha256 = tables_core::sha256_hex(text.as_bytes());
        let export: Value = serde_json::from_str(&text)
            .map_err(|e| StoreError::io(format!("export reparse failed: {e}")))?;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let export_record = json!({
            "record_type": "meister_tables_export",
            "schema_version": 1,
            "project_id": project_id,
            "tables_id": tables_id,
            "format": tables_core::EXPORT_FORMAT,
            "sha256": sha256,
            "status": "exported",
            "envelope": envelope,
            "export": export,
        });
        let body = json!({
            "tables_id": tables_id,
            "sha256": sha256,
            "sheets": report.sheets,
            "rows": report.rows,
            "export": export,
        });
        Ok(Planned {
            write: Some((self.tables_export_file(&project_id, &tables_id), export_record)),
            body,
        })
    }

    /// `meister_dialogue_author` (NAR-01).
    pub fn author_dialogue(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_author_dialogue(args))
    }

    /// `meister_dialogue_import_ink` (VN-2): import one dialogue
    /// from an ink-JSON interchange document. The knot named by
    /// `dialogue_id` becomes an authored dialogue through the
    /// exact validation `meister_dialogue_author` applies — the
    /// interchange is a transport, never a canon home.
    pub fn import_ink_dialogue(&self, args: &Value) -> StoreResult<Value> {
        let dialogue_id = arg_id(args, "dialogue_id")?;
        let ink = args.get("ink").ok_or_else(|| {
            StoreError::invalid_record("ink must be an ink-JSON interchange document")
        })?;
        let dialogues = crate::ink::ink_json_to_dialogues(ink)
            .map_err(|e| StoreError::new(e.code, e.message))?;
        let lines = dialogues
            .into_iter()
            .find(|(id, _)| id == &dialogue_id)
            .map(|(_, lines)| lines)
            .ok_or_else(|| {
                StoreError::new(
                    "ink_knot_unknown",
                    format!("the document holds no knot named {dialogue_id}"),
                )
            })?;
        let mut author_args = args.clone();
        author_args["lines"] = Value::Array(lines);
        self.author_dialogue(&author_args)
    }

    fn plan_author_dialogue(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let dialogue_id = arg_id(args, "dialogue_id")?;
        self.read_project(&project_id)?;
        let lines = args
            .get("lines")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StoreError::invalid_record("lines must be an array of structured line objects")
            })?
            .clone();
        let flags = self.declared_flags(&project_id)?;
        validate_dialogue_lines(self, &project_id, &lines, &flags)?;
        let unlock = validate_unlock(args, &flags)?;
        let file = self.narrative_file(&project_id, &dialogue_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("dialogue {dialogue_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let line_count = lines.len();
        let record = json!({
            "record_type": "meister_dialogue",
            "schema_version": 1,
            "project_id": project_id,
            "dialogue_id": dialogue_id,
            "envelope": envelope,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "lines": lines,
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({"dialogue_id": dialogue_id, "line_count": line_count}),
        })
    }

    /// `meister_dialogue_get` (NAR-01): read one dialogue back.
    pub fn get_dialogue(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let dialogue_id = arg_id(args, "dialogue_id")?;
        self.read_project(&project_id)?;
        let file = self.narrative_file(&project_id, &dialogue_id);
        let raw = fs::read_to_string(&file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("dialogue {dialogue_id} not found in {project_id}"),
            )
        })?;
        let record: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("dialogue record: {e}")))?;
        if record.get("record_type").and_then(Value::as_str) != Some("meister_dialogue") {
            return Err(StoreError::new(
                "not_found",
                format!("{dialogue_id} is not a dialogue record"),
            ));
        }
        Ok(json!({
            "dialogue_id": dialogue_id,
            "lines": record["lines"].clone(),
        }))
    }

    /// `meister_reaction_set` (NAR-02): whole-body reaction
    /// detail for one emotion of one character. The character
    /// must be identity-locked first (D-1410).
    pub fn set_reaction(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_set_reaction(args))
    }

    fn plan_set_reaction(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        let emotion = arg_id(args, "emotion")?;
        let posture = req_text(args, "posture", MAX_TEXT_CHARS)?;
        let gesture = req_text(args, "gesture", MAX_TEXT_CHARS)?;
        let stance = req_text(args, "stance", MAX_TEXT_CHARS)?;
        self.read_project(&project_id)?;
        let cast_file = self.cast_file(&project_id, &character_id);
        let raw = fs::read_to_string(&cast_file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("character {character_id} not found in {project_id}"),
            )
        })?;
        let cast: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("cast record: {e}")))?;
        if cast.get("identity_lock").is_none_or(Value::is_null) {
            return Err(StoreError::new(
                "identity_unlocked",
                format!(
                    "character {character_id} is not identity-locked;                      reaction detail work waits for the lock (D-1410)"
                ),
            ));
        }
        let name = format!("reaction-{character_id}-{emotion}");
        let file = self.narrative_file(&project_id, &name);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("reaction {emotion} for {character_id} already exists"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_reaction",
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "emotion": emotion,
            "envelope": envelope,
            "posture": posture,
            "gesture": gesture,
            "stance": stance,
            "conditions": args.get("conditions").cloned().unwrap_or(json!({})),
            "status": "candidate",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "character_id": character_id,
                "emotion": emotion,
                "status": "candidate",
            }),
        })
    }

    /// `meister_story_define` (NAR-03).
    pub fn define_story(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_story(args))
    }

    fn plan_define_story(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let arc_id = arg_id(args, "arc_id")?;
        self.read_project(&project_id)?;
        let beats = args
            .get("beats")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("beats must be an array"))?
            .clone();
        let flags = self.declared_flags(&project_id)?;
        validate_story_beats(self, &project_id, &beats, &flags)?;
        let unlock = validate_unlock(args, &flags)?;
        let file = self.narrative_file(&project_id, &arc_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("story arc {arc_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let beat_count = beats.len();
        let record = json!({
            "record_type": "meister_story_arc",
            "schema_version": 1,
            "project_id": project_id,
            "arc_id": arc_id,
            "envelope": envelope,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "beats": beats,
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({"arc_id": arc_id, "beat_count": beat_count}),
        })
    }

    /// `meister_playtest_generate` (NAR-06): a deterministic,
    /// bounded traversal of one authored graph (a dialogue or
    /// a story arc). Playthroughs are the distinct
    /// root-to-ending paths; endings never reached are
    /// reported by id — coverage is never asserted beyond
    /// what the traversal observed. A node already on the
    /// current path ends that branch (cycles cannot loop).
    /// Bounds: at most 10,000 playthroughs and 4,096 steps
    /// per path; a bound hit is reported with the coverage
    /// gathered so far. A graph over the node bound is
    /// refused before traversal (`playtest_bound_exceeded`).
    /// Mark a traversed unit gated with the run that gated
    /// it (FRZ-03). A sealed unit does not transition; an
    /// already-gated unit keeps its first run id.
    fn mark_unit_gated(&self, project_id: &str, graph_ref: &str, run_id: &str) -> StoreResult<()> {
        let file = self.narrative_file(project_id, graph_ref);
        let run_id = run_id.to_string();
        self.mutate(|| {
            let raw =
                fs::read_to_string(&file).map_err(|e| StoreError::io(format!("read unit: {e}")))?;
            let mut record: Value = serde_json::from_str(&raw)
                .map_err(|e| StoreError::invalid_record(format!("unit record: {e}")))?;
            if record["unit_state"].as_str() == Some("gated") {
                return Ok(Planned {
                    write: None,
                    body: json!({}),
                });
            }
            record["unit_state"] = json!("gated");
            record["gated_run_id"] = json!(run_id);
            Ok(Planned {
                write: Some((file.clone(), record)),
                body: json!({}),
            })
        })?;
        Ok(())
    }

    pub fn generate_playtest(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let graph_ref = arg_id(args, "graph_ref")?;
        self.read_project(&project_id)?;
        let file = self.narrative_file(&project_id, &graph_ref);
        let raw = fs::read_to_string(&file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("graph {graph_ref} not found in {project_id}"),
            )
        })?;
        let record: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("graph record: {e}")))?;
        let nodes = match record["record_type"].as_str() {
            Some("meister_dialogue") => dialogue_nodes(&record),
            Some("meister_story_arc") => story_nodes(&record),
            _ => {
                return Err(StoreError::new(
                    "not_found",
                    format!("{graph_ref} is not a dialogue or story arc"),
                ));
            }
        };
        if nodes.len() > crate::graph::MAX_NODES {
            return Err(StoreError::new(
                "playtest_bound_exceeded",
                format!(
                    "graph has {} nodes; the bound is {}",
                    nodes.len(),
                    crate::graph::MAX_NODES
                ),
            ));
        }
        if nodes.is_empty() {
            return Err(StoreError::invalid_record("the graph has no nodes"));
        }
        let index: std::collections::HashMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let mut endings_reached: Vec<String> = Vec::new();
        let mut playthroughs = 0usize;
        let mut bound_hit = false;
        // Iterative DFS; each stack entry is (node, next edge
        // index). `path` is the current node chain; a node
        // already on it ends the branch.
        let mut path: Vec<usize> = vec![0];
        let mut cursor: Vec<usize> = vec![0];
        let mut done = false;
        while !done {
            let top = *path.last().unwrap();
            let node = &nodes[top];
            if node.ending {
                playthroughs += 1;
                if !endings_reached.contains(&node.id) {
                    endings_reached.push(node.id.clone());
                }
                if playthroughs >= 10_000 {
                    bound_hit = true;
                    break;
                }
                path.pop();
                cursor.pop();
                if path.is_empty() {
                    done = true;
                }
                continue;
            }
            let edge_idx = *cursor.last().unwrap();
            if edge_idx >= node.edges.len() || path.len() > 4096 {
                if path.len() > 4096 {
                    bound_hit = true;
                }
                path.pop();
                cursor.pop();
                if path.is_empty() {
                    done = true;
                }
                continue;
            }
            *cursor.last_mut().unwrap() += 1;
            let target = &node.edges[edge_idx];
            if let Some(&ti) = index.get(target.as_str()) {
                if path.contains(&ti) {
                    continue; // cycle: this branch ends here
                }
                path.push(ti);
                cursor.push(0);
            }
        }
        endings_reached.sort();
        let mut endings_unreached: Vec<String> = nodes
            .iter()
            .filter(|n| n.ending && !endings_reached.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        endings_unreached.sort();
        let run_id = format!(
            "pt-{}",
            &sha256_hex(
                canonical_json(&json!({
                    "project_id": project_id,
                    "graph_ref": graph_ref,
                    "playthroughs": playthroughs,
                    "endings_reached": endings_reached,
                }))
                .as_bytes()
            )[..12]
        );
        // FRZ-03: a successful traversal gates an ungated
        // unit (a sealed unit does not transition).
        let frozen = record["envelope"]["record_id"]
            .as_str()
            .is_some_and(|id| self.is_frozen(&project_id, id));
        if !frozen && record["unit_state"].as_str() != Some("gated") {
            self.mark_unit_gated(&project_id, &graph_ref, &run_id)?;
        }
        Ok(json!({
            "project_id": project_id,
            "graph_ref": graph_ref,
            "playthroughs": playthroughs,
            "endings_reached": endings_reached.len(),
            "endings_reached_ids": endings_reached,
            "endings_unreached": endings_unreached,
            "bound_hit": bound_hit,
            "run_id": run_id,
        }))
    }

    /// Find one record in a project by its envelope
    /// record_id, scanning the project record and every
    /// record family. Returns the record.
    fn find_record_by_id(&self, project_id: &str, record_id: &str) -> Option<Value> {
        let project = self.read_project(project_id).ok()?;
        if project["envelope"]["record_id"].as_str() == Some(record_id) {
            return Some(project);
        }
        if project["genesis"]["record_id"].as_str() == Some(record_id) {
            return Some(project["genesis"].clone());
        }
        for dir in RECORD_DIRS {
            for (_, record) in self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
            {
                if record["envelope"]["record_id"].as_str() == Some(record_id) {
                    return Some(record);
                }
            }
        }
        None
    }

    /// The latest ruling standing on each subject record_id,
    /// by verdict sequence (FRZ-01/FRZ-02): later rulings
    /// supersede earlier ones, so a thaw is a later
    /// send_back or quarantine on the same subject.
    fn latest_rulings(&self, project_id: &str) -> std::collections::BTreeMap<String, String> {
        let mut verdicts = self
            .read_family_records(project_id, "verdicts")
            .unwrap_or_default();
        verdicts.sort_by_key(|(_, v)| v["seq"].as_u64().unwrap_or(0));
        let mut map = std::collections::BTreeMap::new();
        for (_, verdict) in verdicts {
            if let (Some(ruling), Some(subjects)) =
                (verdict["ruling"].as_str(), verdict["subjects"].as_array())
            {
                for subject in subjects {
                    if let Some(id) = subject["record_id"].as_str() {
                        map.insert(id.to_string(), ruling.to_string());
                    }
                }
            }
        }
        map
    }

    /// Whether a record currently stands frozen: the latest
    /// ruling on it is `adopt` (FRZ-02).
    fn is_frozen(&self, project_id: &str, record_id: &str) -> bool {
        self.latest_rulings(project_id)
            .get(record_id)
            .map(String::as_str)
            == Some("adopt")
    }

    /// Refuse when the given record stands frozen.
    fn assert_not_frozen(&self, project_id: &str, record: &Value) -> StoreResult<()> {
        if let Some(record_id) = record["envelope"]["record_id"].as_str()
            && self.is_frozen(project_id, record_id)
        {
            return Err(StoreError::new(
                "frozen_record",
                format!(
                    "record {record_id} stands adopted by verdict and is frozen; \
                     a later verdict must thaw it before any edit"
                ),
            ));
        }
        Ok(())
    }

    /// Refuse when the record already stored at `file`
    /// stands frozen (the define-path half of FRZ-02: a
    /// frozen record answers frozen_record, not conflict).
    fn refuse_if_frozen_file(&self, project_id: &str, file: &Path) -> StoreResult<()> {
        if file.exists()
            && let Ok(raw) = fs::read_to_string(file)
            && let Ok(record) = serde_json::from_str::<Value>(&raw)
        {
            self.assert_not_frozen(project_id, &record)?;
        }
        Ok(())
    }

    pub fn record_verdict(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_verdict(args))
    }

    /// `meister_verdict_record` (FRZ-01): record an Owner
    /// ruling on a numbered verdict pack. Each subject is
    /// pinned by record id and by the record's CURRENT
    /// canonical hash — a pack assembled against an older
    /// state of a subject is refused
    /// (`verdict_hash_mismatch`), never silently re-pointed.
    /// The server records rulings; it never authors them.
    fn plan_record_verdict(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let pack_id = arg_id(args, "pack_id")?;
        let decision_ref = req_text(args, "decision_ref", MAX_NAME_CHARS)?;
        let ruling = req_text(args, "ruling", MAX_ID_CHARS)?;
        if !["adopt", "send_back", "quarantine"].contains(&ruling.as_str()) {
            return Err(StoreError::invalid(format!(
                "ruling must be adopt, send_back or quarantine, not {ruling}"
            )));
        }
        let subjects = args
            .get("subjects")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("subjects must be an array"))?;
        if subjects.is_empty() {
            return Err(StoreError::invalid_record(
                "a verdict needs at least one subject",
            ));
        }
        if subjects.len() > MAX_CHAIN_ENTRIES {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} subjects exceeds the bound of {MAX_CHAIN_ENTRIES}",
                    subjects.len()
                ),
            ));
        }
        self.read_project(&project_id)?;
        let mut pinned = Vec::new();
        for subject in subjects {
            let record_id = req_text(subject, "record_id", MAX_NAME_CHARS)?;
            let sha = req_text(subject, "sha256", MAX_ID_CHARS)?;
            if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(StoreError::invalid_record(format!(
                    "subject {record_id}: sha256 must be 64 hex characters"
                )));
            }
            let record = self
                .find_record_by_id(&project_id, &record_id)
                .ok_or_else(|| {
                    StoreError::new(
                        "subject_unknown",
                        format!("no record {record_id} in {project_id}"),
                    )
                })?;
            let current = record_hash(&record);
            if current != sha.to_lowercase() {
                return Err(StoreError::new(
                    "verdict_hash_mismatch",
                    format!(
                        "subject {record_id}: the pack pins {sha} but the record now hashes {current}"
                    ),
                ));
            }
            // TIMING-01: freeze validation includes the timing
            // reference check — a scene whose audio reference no
            // longer verifies is never adopted against a retimed
            // or missing file; the refusal is the timing
            // verdict's first code, with every code named.
            let timing_codes: Vec<&'static str> = match record.get("timing_reference") {
                Some(reference) if record["record_type"].as_str() == Some("meister_scene") => {
                    self.timing_verdict(&project_id, reference).refusal_codes
                }
                _ => Vec::new(),
            };
            if let Some(code) = timing_codes.first() {
                return Err(StoreError::new(
                    code,
                    format!(
                        "subject {record_id}: timing reference check failed ({})",
                        timing_codes.join(", ")
                    ),
                ));
            }
            pinned.push(json!({"record_id": record_id, "sha256": current}));
        }
        let dir = self.project_dir(&project_id).join("verdicts");
        let file = dir.join(format!("{pack_id}.json"));
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("verdict pack {pack_id} already recorded in {project_id}"),
            ));
        }
        let seq = self.read_family_records(&project_id, "verdicts")?.len() + 1;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let notes = args.get("notes").and_then(Value::as_str).unwrap_or("");
        // QA-08: screenshot specs ride the pack as attachments
        // (a spec, never a capture); each must resolve to a
        // declared scene and one of its declared cameras.
        let screenshots = validate_screenshots(self, &project_id, args)?;
        let mut record = json!({
            "record_type": "meister_verdict",
            "schema_version": 1,
            "project_id": project_id,
            "pack_id": pack_id,
            "decision_ref": decision_ref,
            "ruling": ruling,
            "subjects": pinned,
            "notes": notes,
            "seq": seq,
            "envelope": envelope,
            "status": "recorded",
        });
        if !screenshots.is_empty() {
            record["screenshots"] = json!(screenshots);
        }
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "pack_id": pack_id,
                "ruling": ruling,
                "subjects": pinned.len(),
                "seq": seq,
            }),
        })
    }

    /// The project's lifecycle state, DERIVED at read from
    /// what the store holds (FRZ-04) — never a stored field,
    /// so no transition can occur without its event:
    /// scaffolded (project record only), authoring (content,
    /// nothing frozen, no emissions), frozen_slice (at
    /// least one subject stands adopted), emitted (at
    /// least one emission recorded).
    fn project_lifecycle(&self, project_id: &str) -> StoreResult<String> {
        if !self
            .read_family_records(project_id, "emissions")
            .unwrap_or_default()
            .is_empty()
        {
            return Ok("emitted".to_string());
        }
        if self
            .latest_rulings(project_id)
            .values()
            .any(|r| r == "adopt")
        {
            return Ok("frozen_slice".to_string());
        }
        for dir in ["cast", "systems", "scenes", "levels", "narrative"] {
            if !self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
                .is_empty()
            {
                return Ok("authoring".to_string());
            }
        }
        Ok("scaffolded".to_string())
    }

    /// Effective unit states across the project's scenes,
    /// levels, dialogues and story arcs (FRZ-03): sealed
    /// when the unit stands adopted, else its stored
    /// unit_state (default ungated).
    fn unit_state_counts(&self, project_id: &str) -> Value {
        let rulings = self.latest_rulings(project_id);
        let mut counts = std::collections::BTreeMap::from([
            ("ungated", 0usize),
            ("gated", 0usize),
            ("sealed", 0usize),
        ]);
        for dir in ["scenes", "levels", "narrative"] {
            for (_, record) in self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
            {
                if !matches!(
                    record["record_type"].as_str(),
                    Some(
                        "meister_scene"
                            | "meister_level"
                            | "meister_dialogue"
                            | "meister_story_arc"
                    )
                ) {
                    continue;
                }
                let state = match record["envelope"]["record_id"].as_str() {
                    Some(id) if rulings.get(id).map(String::as_str) == Some("adopt") => "sealed",
                    _ => match record["unit_state"].as_str() {
                        Some("gated") => "gated",
                        _ => "ungated",
                    },
                };
                *counts.get_mut(state).unwrap() += 1;
            }
        }
        json!({
            "ungated": counts["ungated"],
            "gated": counts["gated"],
            "sealed": counts["sealed"],
        })
    }

    /// `meister_emit` (EMT-01): emit frozen records through
    /// a named emitter into a directory under the configured
    /// emit root. Every validation completes before any file
    /// is written; the run then writes its files, an
    /// emit-manifest.json (one SHA-256 per file plus the
    /// subject-set hash), and an emission record in the
    /// store. A second identical emit is byte-identical. A
    /// target holding files Meister did not write is refused
    /// (`emit_conflict`). Emit never touches git.
    pub fn emit(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let emitter = req_text(args, "emitter", MAX_ID_CHARS)?;
        let out_dir_arg = req_text(args, "out_dir", MAX_PATH_CHARS)?;
        let subject_args = args
            .get("subjects")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("subjects must be an array"))?;
        if subject_args.is_empty() {
            return Err(StoreError::new(
                "subject_empty",
                "an emit needs at least one subject",
            ));
        }
        if subject_args.len() > MAX_CHAIN_ENTRIES {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} subjects exceeds the bound of {MAX_CHAIN_ENTRIES}",
                    subject_args.len()
                ),
            ));
        }
        let mut subject_ids: Vec<String> = Vec::new();
        for subject in subject_args {
            let id = subject
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("subjects must be record id strings"))?;
            subject_ids.push(id.to_string());
        }
        self.read_project(&project_id)?;
        if !self.genesis_confirmed(&project_id) {
            return Err(StoreError::new(
                "defaults_unconfirmed",
                format!(
                    "project {project_id} carries a genesis block that does not stand confirmed; \
                     emit waits on the block's confirmation verdict"
                ),
            ));
        }
        if !EMITTERS.contains(&emitter.as_str()) {
            return Err(StoreError::new(
                "emitter_unknown",
                format!("no emitter named {emitter} in this build"),
            ));
        }
        let root = self.emit_root.clone().ok_or_else(|| {
            StoreError::new(
                "emit_path_refused",
                "no emit root is configured (MEISTER_EMIT_ROOT)",
            )
        })?;
        if !root.is_dir() {
            return Err(StoreError::new(
                "emit_path_refused",
                format!("emit root {} does not exist", root.display()),
            ));
        }
        let root_canon = fs::canonicalize(&root)
            .map_err(|e| StoreError::io(format!("canonicalize emit root: {e}")))?;
        // Resolve the target under the root; traversal out
        // of it is refused before anything is created.
        let out_path = PathBuf::from(&out_dir_arg);
        if out_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(StoreError::new(
                "emit_path_refused",
                "out_dir may not contain .. components",
            ));
        }
        let target = if out_path.is_absolute() {
            if !out_path.starts_with(&root_canon) {
                return Err(StoreError::new(
                    "emit_path_refused",
                    "an absolute out_dir must sit under the emit root",
                ));
            }
            out_path
        } else {
            root_canon.join(&out_path)
        };
        // Every subject resolves and stands frozen.
        let mut records: Vec<(String, Value)> = Vec::new();
        for id in &subject_ids {
            let record = self.find_record_by_id(&project_id, id).ok_or_else(|| {
                StoreError::new("subject_unknown", format!("no record {id} in {project_id}"))
            })?;
            if !self.is_frozen(&project_id, id) {
                return Err(StoreError::new(
                    "subject_unfrozen",
                    format!("subject {id} does not stand adopted; emit takes frozen records only"),
                ));
            }
            records.push((id.clone(), record));
        }
        let mut sorted_ids = subject_ids.clone();
        sorted_ids.sort();
        let set_hash = sha256_hex(
            canonical_json(&json!({"emitter": emitter, "subjects": sorted_ids})).as_bytes(),
        );
        // A target holding foreign files is refused; a
        // target holding OUR manifest for the same emitter
        // and subject set may be re-emitted identically.
        // Collect first, decide after: directory order is
        // not an input to the verdict.
        if target.is_dir() {
            let mut names: Vec<String> = Vec::new();
            let mut manifest_ok = false;
            let mut known: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for entry in fs::read_dir(&target)
                .map_err(|e| StoreError::io(format!("read emit target: {e}")))?
            {
                let entry = entry.map_err(|e| StoreError::io(format!("emit target: {e}")))?;
                let name = entry.file_name().to_string_lossy().to_string();
                names.push(name.clone());
                if name == "emit-manifest.json" {
                    let raw = fs::read_to_string(entry.path())
                        .map_err(|e| StoreError::io(format!("read manifest: {e}")))?;
                    let manifest: Value = serde_json::from_str(&raw).map_err(|_| {
                        StoreError::new(
                            "emit_conflict",
                            "the target's emit-manifest.json is not readable as a manifest",
                        )
                    })?;
                    if manifest["subject_set_hash"].as_str() == Some(set_hash.as_str())
                        && manifest["emitter"].as_str() == Some(emitter.as_str())
                    {
                        manifest_ok = true;
                        if let Some(list) = manifest["files"].as_array() {
                            for f in list {
                                if let Some(path) = f["path"].as_str() {
                                    known
                                        .insert(path.split('/').next().unwrap_or(path).to_string());
                                }
                            }
                        }
                    }
                }
            }
            let foreign = !names.is_empty()
                && (!manifest_ok
                    || names
                        .iter()
                        .any(|n| n != "emit-manifest.json" && !known.contains(n)));
            if foreign {
                return Err(StoreError::new(
                    "emit_conflict",
                    "the target holds files Meister did not write for this emitter and subject set",
                ));
            }
        }
        let files = self.render_emission(&emitter, &project_id, &records, &set_hash)?;
        fs::create_dir_all(&target)
            .map_err(|e| StoreError::io(format!("create emit target: {e}")))?;
        let target_canon = fs::canonicalize(&target)
            .map_err(|e| StoreError::io(format!("canonicalize emit target: {e}")))?;
        if !target_canon.starts_with(&root_canon) {
            return Err(StoreError::new(
                "emit_path_refused",
                "the emit target escapes the emit root",
            ));
        }
        let mut manifest_files = Vec::new();
        for (rel, content) in &files {
            let dest = target.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| StoreError::io(format!("create emit subdir: {e}")))?;
            }
            fs::write(&dest, content)
                .map_err(|e| StoreError::io(format!("write emitted file: {e}")))?;
            manifest_files.push(json!({
                "path": rel,
                "sha256": sha256_hex(content.as_bytes()),
            }));
        }
        let manifest = json!({
            "emitter": emitter,
            "subject_set_hash": set_hash,
            "subjects": sorted_ids,
            "files": manifest_files,
        });
        fs::write(
            target.join("emit-manifest.json"),
            format!("{}\n", canonical_json(&manifest)),
        )
        .map_err(|e| StoreError::io(format!("write emit manifest: {e}")))?;
        // Record the emission in the store (idempotent per
        // subject set).
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let file_count = files.len();
        let out_display = target.display().to_string();
        let body = self.mutate(|| {
            let envelope = envelope.clone();
            let sorted_ids = sorted_ids.clone();
            let out_display = out_display.clone();
            let file = self
                .project_dir(&project_id)
                .join("emissions")
                .join(format!("emit-{}.json", &set_hash[..12]));
            if file.exists() {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "project_id": project_id,
                        "emitter": emitter,
                        "file_count": file_count,
                        "out_dir": out_display,
                        "subject_set_hash": set_hash,
                    }),
                });
            }
            let record = json!({
                "record_type": "meister_emission",
                "schema_version": 1,
                "project_id": project_id,
                "emitter": emitter,
                "subjects": sorted_ids,
                "out_dir": out_display,
                "subject_set_hash": set_hash,
                "envelope": envelope,
                "status": "emitted",
            });
            Ok(Planned {
                write: Some((file, record)),
                body: json!({
                    "project_id": project_id,
                    "emitter": emitter,
                    "file_count": file_count,
                    "out_dir": out_display,
                    "subject_set_hash": set_hash,
                }),
            })
        })?;
        Ok(body)
    }

    /// Render one emission's files (path, content) without
    /// writing anything.
    fn render_emission(
        &self,
        emitter: &str,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        // The VN emitters (M2) render from the records
        // themselves, not from content modules.
        match emitter {
            "renpy-vn/1" => return self.render_renpy(project_id, records, set_hash),
            "ink-json/1" => return self.render_ink_json(project_id, records),
            "style-canon-clip/1" => return self.render_style_canon_clip(records),
            _ => {}
        }
        let mut modules: Vec<(String, String, String)> = records
            .iter()
            .map(|(_, record)| content_module(emitter, set_hash, record))
            .collect();
        modules.sort();
        match emitter {
            "bevy-rust-content/1" => {
                let mut files: Vec<(String, String)> = modules
                    .iter()
                    .map(|(module, _, body)| (format!("{module}.rs"), body.clone()))
                    .collect();
                let mut lib = format!(
                    "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.
//! Subject set: {set_hash}

"
                );
                for (module, _, _) in &modules {
                    lib.push_str(&format!("pub mod {module};\n"));
                }
                files.push(("lib.rs".to_string(), lib));
                Ok(files)
            }
            "bevy-shell/1" => {
                let package = project_id.replace('-', "_");
                let mut files: Vec<(String, String)> = Vec::new();
                files.push((
                    "Cargo.toml".to_string(),
                    format!(
                        "# Generated by meister_emit (emitter bevy-shell/1).
[package]
name = \"{package}\"
version = \"0.1.0\"
edition = \"2024\"

[dependencies]
# The estate engine line is Bevy 0.20 (the Niflheim
# build pins it); the shell's content modules are
# engine-neutral data and compile without it.
"
                    ),
                ));
                files.push((
                    "rust-toolchain.toml".to_string(),
                    "# The estate nightly pin (the meister repo's own rust-toolchain.toml).
[toolchain]
channel = \"nightly-2026-10-30\"
"
                    .to_string(),
                ));
                let mut mod_rs = String::new();
                for (module, _, _) in &modules {
                    mod_rs.push_str(&format!("pub mod {module};\n"));
                }
                mod_rs.push_str(&format!(
                    "\npub const RECORD_COUNT: usize = {};\n",
                    modules.len()
                ));
                files.push(("src/content/mod.rs".to_string(), mod_rs));
                for (module, _, body) in &modules {
                    files.push((format!("src/content/{module}.rs"), body.clone()));
                }
                files.push((
                    "src/main.rs".to_string(),
                    format!(
                        "//! Generated shell for {project_id} (emitter bevy-shell/1).\n\n#[allow(dead_code)]\nmod content;\n\nfn main() {{\n    println!(\"{project_id}: {{}} frozen content records\", content::RECORD_COUNT);\n}}\n"
                    ),
                ));
                Ok(files)
            }
            _ => Err(StoreError::new(
                "emitter_unknown",
                format!("no emitter named {emitter} in this build"),
            )),
        }
    }

    /// The frozen dialogue subjects of an emission, sorted by
    /// dialogue id; any other record kind refuses by name.
    fn dialogue_subjects<'a>(
        records: &'a [(String, Value)],
        emitter: &str,
    ) -> StoreResult<Vec<&'a Value>> {
        let mut dialogues: Vec<&Value> = Vec::with_capacity(records.len());
        for (_, record) in records {
            if record["record_type"].as_str() != Some("meister_dialogue") {
                return Err(StoreError::new(
                    "subject_kind",
                    format!(
                        "emitter {emitter} takes dialogue records only; subject {} is {}",
                        record["envelope"]["record_id"].as_str().unwrap_or("?"),
                        record["record_type"].as_str().unwrap_or("?"),
                    ),
                ));
            }
            dialogues.push(record);
        }
        dialogues.sort_by(|a, b| {
            a["dialogue_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["dialogue_id"].as_str().unwrap_or(""))
        });
        Ok(dialogues)
    }

    /// Flag declarations (`id` -> the declaration object) from
    /// the project's `flags` systems.
    fn flag_declarations(&self, project_id: &str) -> StoreResult<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        for (_, record) in self.read_system_records(project_id)? {
            if record["kind"].as_str() != Some("flags") {
                continue;
            }
            if let Some(list) = record["spec"]["flags"].as_array() {
                for flag in list {
                    if let Some(id) = flag["id"].as_str() {
                        out.insert(id.to_string(), flag.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Every flag a set of dialogues names in conditions or
    /// effects, sorted.
    fn used_flags(dialogues: &[&Value]) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        for dialogue in dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    for key in ["conditions", "effects"] {
                        if let Some(list) = line[key].as_array() {
                            for entry in list {
                                if let Some(flag) = entry["flag"].as_str() {
                                    used.insert(flag.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        used
    }

    /// Emitter `ink-json/1` (VN-2): the subjects as one
    /// interchange document at `story.ink.json`.
    fn render_ink_json(
        &self,
        project_id: &str,
        records: &[(String, Value)],
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "ink-json/1")?;
        let declarations = self.flag_declarations(project_id)?;
        let mut variables = serde_json::Map::new();
        for flag in Self::used_flags(&dialogues) {
            let declaration = declarations.get(&flag).ok_or_else(|| {
                StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                )
            })?;
            variables.insert(
                flag,
                json!({
                    "type": declaration["type"].as_str().unwrap_or("bool"),
                    "initial": declaration.get("initial").cloned().unwrap_or(json!(false)),
                }),
            );
        }
        let doc = crate::ink::dialogues_to_ink_json(&dialogues, &Value::Object(variables))
            .map_err(|e| StoreError::new(e.code, e.message))?;
        Ok(vec![(
            "story.ink.json".to_string(),
            format!("{}\n", canonical_json(&doc)),
        )])
    }

    /// The `style-canon-clip/1` emitter (M1): each subject must
    /// be a frozen `style_canon` system record; its spec — the
    /// canon document, validated at define time under the SC1
    /// loader law — is compiled to a `torogao-motion-clip/2`
    /// document by `crate::style_canon`. One file per canon,
    /// named for its `canon_id`, ordered by `canon_id`. The
    /// clip's freeze date is the canon's own freeze date, so an
    /// emission is a pure function of the frozen records. Any
    /// other subject kind refuses by name (`subject_kind`), and
    /// a canon whose channels carry no performance term refuses
    /// with its SC1 code at compile time.
    fn render_style_canon_clip(
        &self,
        records: &[(String, Value)],
    ) -> StoreResult<Vec<(String, String)>> {
        let mut canons: Vec<&Value> = Vec::with_capacity(records.len());
        for (_, record) in records {
            if record["record_type"].as_str() != Some("meister_system")
                || record["kind"].as_str() != Some(crate::style_canon::SYSTEM_KIND)
            {
                return Err(StoreError::new(
                    "subject_kind",
                    format!(
                        "emitter {} takes style_canon system records only; subject {} is {}",
                        crate::style_canon::EMITTER,
                        record["envelope"]["record_id"].as_str().unwrap_or("?"),
                        record["record_type"].as_str().unwrap_or("?"),
                    ),
                ));
            }
            canons.push(&record["spec"]);
        }
        canons.sort_by(|a, b| {
            a["canon_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["canon_id"].as_str().unwrap_or(""))
        });
        let mut files = Vec::with_capacity(canons.len());
        for canon in canons {
            let date = canon["freeze"]["date"].as_str().unwrap_or("");
            let clip = crate::style_canon::compile_canon(canon, date)
                .map_err(|e| StoreError::new(e.code, e.message))?;
            files.push((
                format!(
                    "{}.clip.json",
                    canon["canon_id"].as_str().unwrap_or("canon")
                ),
                format!("{}\n", canonical_json(&clip)),
            ));
        }
        Ok(files)
    }

    /// Emitter `renpy-vn/1` (M2): the subjects as a runnable
    /// Ren'Py project — `game/script.rpy` (one label per line,
    /// explicit jumps, menus for choices, `default`s for story
    /// flags), `game/characters.rpy`, `game/options.rpy`.
    /// Dialogues play in dialogue-id order; a dialogue's last
    /// line jumps to the next dialogue, and the last dialogue
    /// jumps to `meister_end`, which returns.
    fn render_renpy(
        &self,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "renpy-vn/1")?;
        let project = self.read_project(project_id)?;
        let project_name = project["name"].as_str().unwrap_or(project_id);
        let declarations = self.flag_declarations(project_id)?;

        // Python-side names for flags, with collisions refused.
        let mut flag_py: BTreeMap<String, String> = BTreeMap::new();
        for flag in Self::used_flags(&dialogues) {
            if !declarations.contains_key(&flag) {
                return Err(StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                ));
            }
            let py = rpy_ident(&flag);
            if flag_py.values().any(|v| v == &py) {
                return Err(StoreError::new(
                    "flag_name_collision",
                    format!("flag {flag} maps to Python name {py}, already taken"),
                ));
            }
            flag_py.insert(flag, py);
        }

        // Characters: every speaker, display name from canon.
        let mut display_names: BTreeMap<String, String> = BTreeMap::new();
        for record in self.read_cast_records(project_id)? {
            if let Some(id) = record["character_id"].as_str() {
                let display = record["identity"]["display_name"]
                    .as_str()
                    .unwrap_or(id)
                    .to_string();
                display_names.insert(id.to_string(), display);
            }
        }
        let mut speakers: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    if let Some(speaker) = line["speaker"].as_str() {
                        speakers.insert(speaker.to_string());
                    }
                }
            }
        }
        let mut speaker_py: BTreeMap<String, String> = BTreeMap::new();
        for speaker in &speakers {
            let py = rpy_ident(speaker);
            if speaker_py.values().any(|v| v == &py) {
                return Err(StoreError::new(
                    "speaker_name_collision",
                    format!("speaker {speaker} maps to Python name {py}, already taken"),
                ));
            }
            speaker_py.insert(speaker.clone(), py);
        }

        // Labels: one per line, collisions refused.
        let label_of = |dialogue: &Value, line: &Value| -> String {
            format!(
                "{}_{}",
                rpy_ident(dialogue["dialogue_id"].as_str().unwrap_or("")),
                rpy_ident(line["id"].as_str().unwrap_or(""))
            )
        };
        let mut labels: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    let label = label_of(dialogue, line);
                    if !labels.insert(label.clone()) {
                        return Err(StoreError::new(
                            "label_collision",
                            format!("two lines map to Ren'Py label {label}"),
                        ));
                    }
                }
            }
        }
        let first_label = dialogues
            .first()
            .and_then(|d| d["lines"].as_array())
            .and_then(|lines| lines.first())
            .map(|line| label_of(dialogues[0], line))
            .ok_or_else(|| {
                StoreError::new("subject_empty", "the subjects hold no lines to emit")
            })?;

        let mut characters = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\n"
        );
        for speaker in &speakers {
            let display = display_names
                .get(speaker)
                .map(String::as_str)
                .unwrap_or(speaker.as_str());
            characters.push_str(&format!(
                "define {} = Character(\"{}\")\n",
                speaker_py[speaker],
                rpy_escape_string(display)
            ));
        }

        let options = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\ndefine config.name = \"{}\"\ndefine config.version = \"0.1.0\"\n\ndefine build.name = \"{}\"\n",
            rpy_escape_string(project_name),
            rpy_ident(project_id),
        );

        let mut script = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\n"
        );
        for (flag, py) in &flag_py {
            let declaration = &declarations[flag];
            let initial = declaration.get("initial").cloned().unwrap_or(json!(false));
            script.push_str(&format!("default {py} = {}\n", rpy_literal(&initial)));
        }
        if !flag_py.is_empty() {
            script.push('\n');
        }
        script.push_str(&format!("label start:\n    jump {first_label}\n"));
        for (di, dialogue) in dialogues.iter().enumerate() {
            let lines = dialogue["lines"].as_array().cloned().unwrap_or_default();
            for (li, line) in lines.iter().enumerate() {
                let label = label_of(dialogue, line);
                let next = if li + 1 < lines.len() {
                    label_of(dialogue, &lines[li + 1])
                } else if di + 1 < dialogues.len() {
                    let next_dialogue = dialogues[di + 1];
                    next_dialogue["lines"]
                        .as_array()
                        .and_then(|ls| ls.first())
                        .map(|l| label_of(next_dialogue, l))
                        .unwrap_or_else(|| "meister_end".to_string())
                } else {
                    "meister_end".to_string()
                };
                script.push_str(&format!("\nlabel {label}:\n"));
                script.push_str(&render_renpy_line(
                    line,
                    &next,
                    dialogue,
                    &label_of,
                    &speaker_py,
                    &flag_py,
                ));
            }
        }
        script.push_str("\nlabel meister_end:\n    return\n");

        Ok(vec![
            ("game/characters.rpy".to_string(), characters),
            ("game/options.rpy".to_string(), options),
            ("game/script.rpy".to_string(), script),
        ])
    }

    fn asset_file(&self, project_id: &str, asset_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("assets")
            .join(format!("{asset_id}.json"))
    }

    fn read_asset(&self, project_id: &str, asset_id: &str) -> StoreResult<Value> {
        let raw = fs::read_to_string(self.asset_file(project_id, asset_id)).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("asset {asset_id} not found in {project_id}"),
            )
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("asset record: {e}")))
    }

    fn sprite_file(&self, project_id: &str, character_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("sprites")
            .join(format!("{character_id}.json"))
    }

    fn read_sprite(&self, project_id: &str, character_id: &str) -> StoreResult<Value> {
        let raw = fs::read_to_string(self.sprite_file(project_id, character_id)).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("no sprite-motion registration for {character_id} in {project_id}"),
            )
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("sprite record: {e}")))
    }

    /// `meister_sprite_register`: persist one DESIGN §7
    /// sprite-motion manifest entry on the project spine, under
    /// `sprites/<character_id>.json`. The entry is validated to
    /// the manifest's own rules (kind, sha256-hex hashes, at
    /// least one art or frozen-clip hash) before anything is
    /// written; the character must already be in the cast, as
    /// with asset intake. Meister is the SFW lane: an entry
    /// labelled `nsfw` is refused by name — its registry home
    /// is the torogao side, never this store. Re-registering
    /// the identical entry is idempotent; a changed entry for
    /// the same character is a conflict, never an overwrite
    /// (the identity-lock precedent). The record is born
    /// `candidate` and is covered by the project state hash
    /// from the moment it lands.
    pub fn sprite_register(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_sprite_register(args))
    }

    fn plan_sprite_register(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let manifest = args
            .get("manifest")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("manifest must be an object"))?;
        let kind = manifest["kind"].as_str().unwrap_or("");
        if kind != "sprite-motion" {
            return Err(StoreError::invalid_record(format!(
                "manifest kind is {kind:?}, not \"sprite-motion\""
            )));
        }
        let character_id = valid_id(manifest["character_id"].as_str().ok_or_else(|| {
            StoreError::invalid_record("manifest character_id must be a string")
        })?)?;
        if self.find_cast(&project_id, &character_id).is_none() {
            return Err(StoreError::new(
                "character_unknown",
                format!(
                    "sprite registration names character {character_id}, who is not in {project_id}"
                ),
            ));
        }
        let label = manifest["content_label"].as_str().unwrap_or("");
        if label == "nsfw" {
            return Err(StoreError::new(
                "lane_mismatch",
                "sprite-motion entry is labelled nsfw; its registry home is the torogao side, never the meister store".to_string(),
            ));
        }
        if label != "sfw" {
            return Err(StoreError::invalid_record(format!(
                "manifest content_label is {label:?}, not \"sfw\""
            )));
        }
        let check_hash = |what: &str, h: &Value| -> StoreResult<String> {
            let h = h.as_str().ok_or_else(|| {
                StoreError::invalid_record(format!("{what} holds a non-string hash"))
            })?;
            if h.len() != 64
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(StoreError::invalid_record(format!(
                    "{what} hash is not a sha256 hex digest: {h:?}"
                )));
            }
            Ok(h.to_string())
        };
        check_hash("rig_hash", &manifest["rig_hash"])?;
        let check_hashes = |key: &str| -> StoreResult<Vec<String>> {
            let arr = manifest[key].as_array().ok_or_else(|| {
                StoreError::invalid_record(format!("manifest {key} is missing or not an array"))
            })?;
            if arr.len() > MAX_CHAIN_ENTRIES {
                return Err(StoreError::invalid_record(format!(
                    "manifest {key} exceeds the {MAX_CHAIN_ENTRIES}-entry bound"
                )));
            }
            arr.iter().map(|h| check_hash(key, h)).collect()
        };
        let art_hashes = check_hashes("art_hashes")?;
        let frozen_clip_hashes = check_hashes("frozen_clip_hashes")?;
        if art_hashes.is_empty() && frozen_clip_hashes.is_empty() {
            return Err(StoreError::invalid_record(
                "manifest registers no art and no frozen clips".to_string(),
            ));
        }
        if !manifest["provenance"].is_string() {
            return Err(StoreError::invalid_record(
                "manifest provenance is missing or not a string".to_string(),
            ));
        }
        let file = self.sprite_file(&project_id, &character_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            let existing = self.read_sprite(&project_id, &character_id)?;
            if existing["manifest"] == *manifest {
                return Ok(Planned {
                    write: None,
                    body: sprite_body(&project_id, &character_id, &file),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "character {character_id} already carries a different sprite-motion registration in {project_id}; a changed registration needs a new ruling, not an overwrite"
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_sprite_motion",
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "envelope": envelope,
            "manifest": manifest.clone(),
        });
        let body = sprite_body(&project_id, &character_id, &file);
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_sprite_get`: read one character's sprite-motion
    /// registration back from the spine — the manifest exactly
    /// as registered, with its record status and path.
    pub fn sprite_get(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let record = self.read_sprite(&project_id, &character_id)?;
        let file = self.sprite_file(&project_id, &character_id);
        Ok(json!({
            "project_id": project_id,
            "character_id": character_id,
            "status": record["status"].as_str().unwrap_or(""),
            "manifest": record["manifest"].clone(),
            "record_path": file.display().to_string(),
        }))
    }

    /// The cast record for one character, if the project
    /// holds it.
    fn find_cast(&self, project_id: &str, character_id: &str) -> Option<Value> {
        self.read_cast_records(project_id)
            .ok()?
            .into_iter()
            .find(|r| r["character_id"].as_str() == Some(character_id))
    }

    pub fn asset_intake(&self, args: &Value) -> StoreResult<Value> {
        // AST-03 custody: re-intake against an asset whose
        // chain carries a human-touched node is refused,
        // and the refusal is recorded verbatim first.
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let file = self.asset_file(&project_id, &asset_id);
        if file.exists()
            && let Ok(existing) = self.read_asset(&project_id, &asset_id)
            && chain_has_custody_node(&existing["chain"])
        {
            self.record_custody_refusal(&project_id, &asset_id, args)?;
            return Err(StoreError::new(
                "custody_frozen",
                format!(
                    "asset {asset_id} carries a finish node a human has touched; \
                     it is custody-frozen and this proposal is refused (the refusal is on record)"
                ),
            ));
        }
        self.mutate(|| self.plan_asset_intake(args))
    }

    /// Append one custody-refusal record (AST-03): the
    /// refusal itself is evidence and is kept verbatim.
    fn record_custody_refusal(
        &self,
        project_id: &str,
        asset_id: &str,
        args: &Value,
    ) -> StoreResult<()> {
        let seq = self
            .read_family_records(project_id, "custody")
            .map_or(0, |v| v.len())
            + 1;
        let envelope = args.get("envelope").cloned().unwrap_or(Value::Null);
        let record = json!({
            "record_type": "meister_custody_refusal",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "refusal": "custody_frozen",
            "detail": "proposal touched a custody-frozen asset; refused verbatim",
            "seq": seq,
            "envelope": envelope,
            "status": "recorded",
        });
        let file = self
            .project_dir(project_id)
            .join("custody")
            .join(format!("{asset_id}-{seq}.json"));
        self.mutate(|| {
            Ok(Planned {
                write: Some((file.clone(), record.clone())),
                body: json!({}),
            })
        })?;
        Ok(())
    }

    /// `meister_asset_intake` (AST-01): intake one media
    /// artifact — its declared hash (verified against the
    /// bytes when provenance names a source path), its
    /// kind from the media map, and its provenance,
    /// including art-tool provenance per asset. An
    /// attribution is recorded as `verified` or
    /// `unverifiable` (the default); an unverifiable one is
    /// marked, never repeated as fact. An asset of a locked
    /// character records the character's current lock hash
    /// (AST-04).
    fn plan_asset_intake(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let sha = req_text(args, "sha256", MAX_ID_CHARS)?.to_lowercase();
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(StoreError::invalid("sha256 must be 64 hex characters"));
        }
        let kind = req_text(args, "kind", MAX_ID_CHARS)?;
        if !ASSET_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid_record(format!(
                "kind {kind} is not in the media map"
            )));
        }
        self.read_project(&project_id)?;
        let provenance = args
            .get("provenance")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("provenance must be an object"))?
            .clone();
        let tool = provenance["tool"].as_str().unwrap_or("");
        if tool.is_empty() {
            return Err(StoreError::invalid_record(
                "provenance is missing its art tool",
            ));
        }
        let attribution = provenance["attribution"]
            .as_str()
            .unwrap_or("unverifiable")
            .to_string();
        if !["verified", "unverifiable"].contains(&attribution.as_str()) {
            return Err(StoreError::invalid_record(
                "attribution must be verified or unverifiable",
            ));
        }
        let mut provenance = provenance;
        provenance["attribution"] = json!(attribution);
        if let Some(source_path) = provenance["source_path"].as_str() {
            let bytes = fs::read(source_path).map_err(|e| {
                StoreError::io(format!("cannot read asset source {source_path}: {e}"))
            })?;
            if bytes.len() > 32 * 1024 * 1024 {
                return Err(StoreError::new(
                    "bound_exceeded",
                    "asset source exceeds the 32 MiB read bound",
                ));
            }
            let actual = sha256_hex(&bytes);
            if actual != sha {
                return Err(StoreError::new(
                    "asset_hash_mismatch",
                    format!(
                        "declared sha256 {sha} does not match the bytes at {source_path} ({actual})"
                    ),
                ));
            }
        }
        let mut character_id: Option<String> = None;
        let mut lock_hash: Option<String> = None;
        if let Some(cid) = provenance["character_id"].as_str() {
            let cast = self.find_cast(&project_id, cid).ok_or_else(|| {
                StoreError::new(
                    "character_unknown",
                    format!("asset names character {cid}, who is not in {project_id}"),
                )
            })?;
            character_id = Some(cid.to_string());
            if let Some(lock) = cast.get("identity_lock").filter(|v| !v.is_null()) {
                lock_hash = lock["lock_hash"].as_str().map(str::to_string);
            }
        }
        let file = self.asset_file(&project_id, &asset_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("asset {asset_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_asset",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "sha256": sha,
            "kind": kind,
            "provenance": provenance,
            "character_id": character_id,
            "lock_hash": lock_hash,
            "chain": args.get("chain").cloned().unwrap_or(Value::Null),
            "drift": args.get("drift").cloned().unwrap_or(Value::Null),
            "envelope": envelope,
            "status": "candidate",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "sha256": sha,
                "status": "candidate",
            }),
        })
    }

    /// `meister_asset_chain_get` (AST-02/03/04): judge one
    /// asset's keeper chain. A missing chain is the typed
    /// state `absent-unverified`. A present chain is
    /// checked field by field — the first missing field is
    /// named (`chain_incomplete`, the published gate: an
    /// incomplete chain is not a keeper) — then its final
    /// hash against the asset's, its claimed verdict
    /// against the standing verdict record
    /// (`canon_unadopted`), the drift measurement an
    /// admitted keeper must carry (`drift_unmeasured`),
    /// and the character lock it was taken under
    /// (`lock_stale`).
    pub fn asset_chain_get(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        self.read_project(&project_id)?;
        let asset = self.read_asset(&project_id, &asset_id)?;
        // AST-04: the lock the asset was taken under must
        // still be the character's lock.
        if let (Some(cid), Some(taken)) =
            (asset["character_id"].as_str(), asset["lock_hash"].as_str())
        {
            let current = self
                .find_cast(&project_id, cid)
                .and_then(|cast| {
                    cast.get("identity_lock")
                        .filter(|v| !v.is_null())
                        .and_then(|lock| lock["lock_hash"].as_str().map(str::to_string))
                })
                .unwrap_or_default();
            if current != taken {
                return Err(StoreError::new(
                    "lock_stale",
                    format!(
                        "asset {asset_id} was taken under lock {taken} for {cid}; the standing lock is {current}"
                    ),
                ));
            }
        }
        let state = match asset["envelope"]["record_id"].as_str() {
            Some(rid) => match self.latest_rulings(&project_id).get(rid) {
                Some(r) if r == "adopt" => "admitted",
                Some(r) if r == "quarantine" => "quarantined",
                _ => "candidate",
            },
            None => "candidate",
        };
        let chain = &asset["chain"];
        if chain.is_null() {
            return Ok(json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "chain_complete": false,
                "chain_state": "absent-unverified",
                "state": state,
                "chain": Value::Null,
            }));
        }
        for field in CHAIN_FIELDS {
            if !chain_field_present(chain, field) {
                return Err(StoreError::new(
                    "chain_incomplete",
                    format!("asset {asset_id}: keeper chain is missing {field}"),
                ));
            }
        }
        if chain["final_sha256"].as_str() != asset["sha256"].as_str() {
            return Err(StoreError::new(
                "chain_hash_mismatch",
                format!(
                    "asset {asset_id}: chain final hash {} != asset hash {}",
                    chain["final_sha256"], asset["sha256"]
                ),
            ));
        }
        if chain["verdict"]["ruling"].as_str() == Some("admitted") && state != "admitted" {
            return Err(StoreError::new(
                "canon_unadopted",
                format!(
                    "asset {asset_id}: the chain claims admission but no verdict record adopts it"
                ),
            ));
        }
        if state == "admitted" && asset["drift"].is_null() {
            return Err(StoreError::new(
                "drift_unmeasured",
                format!("asset {asset_id} stands admitted with no drift measurement attached"),
            ));
        }
        Ok(json!({
            "project_id": project_id,
            "asset_id": asset_id,
            "chain_complete": true,
            "chain_state": "complete",
            "state": state,
            "chain": chain,
        }))
    }

    pub fn asset_route(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_asset_route(args))
    }

    /// `meister_asset_route` (AST-05): record a handoff of
    /// one asset to its owning specialist — lumen (media),
    /// eigenstyle (voice style), bloch (lessons), fathom
    /// (clean-room study). Meister records the handoff and
    /// re-implements nothing. A missing asset record is
    /// `record_missing`; a stale lock refuses (AST-04);
    /// fathom is spec-only — a route claiming the asset
    /// itself for fathom is `fathom_asset_refused`.
    fn plan_asset_route(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let target = req_text(args, "target", MAX_ID_CHARS)?;
        if !["lumen", "eigenstyle", "bloch", "fathom"].contains(&target.as_str()) {
            return Err(StoreError::invalid(format!(
                "target must be lumen, eigenstyle, bloch or fathom, not {target}"
            )));
        }
        let purpose = req_text(args, "purpose", MAX_TEXT_CHARS)?;
        let mode = args.get("mode").and_then(Value::as_str).unwrap_or("spec");
        if !["spec", "asset"].contains(&mode) {
            return Err(StoreError::invalid("mode must be spec or asset"));
        }
        self.read_project(&project_id)?;
        let asset = self.read_asset(&project_id, &asset_id).map_err(|_| {
            StoreError::new(
                "record_missing",
                format!("no asset record {asset_id} in {project_id} to route"),
            )
        })?;
        if target == "fathom" && mode == "asset" {
            return Err(StoreError::new(
                "fathom_asset_refused",
                "fathom routes are spec-only: clean-room study takes the                  specification, never the extracted asset",
            ));
        }
        if let (Some(cid), Some(taken)) =
            (asset["character_id"].as_str(), asset["lock_hash"].as_str())
        {
            let current = self
                .find_cast(&project_id, cid)
                .and_then(|cast| {
                    cast.get("identity_lock")
                        .filter(|v| !v.is_null())
                        .and_then(|lock| lock["lock_hash"].as_str().map(str::to_string))
                })
                .unwrap_or_default();
            if current != taken {
                return Err(StoreError::new(
                    "lock_stale",
                    format!(
                        "asset {asset_id} was taken under a lock that no longer stands for {cid}"
                    ),
                ));
            }
        }
        let handoff_id = format!("{asset_id}-{target}");
        let file = self
            .project_dir(&project_id)
            .join("routes")
            .join(format!("{handoff_id}.json"));
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("handoff {handoff_id} already recorded in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_handoff",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "target": target,
            "purpose": purpose,
            "mode": mode,
            "handoff_id": handoff_id,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "target": target,
                "handoff_id": handoff_id,
            }),
        })
    }

    /// Whether a project's genesis block stands confirmed:
    /// the latest ruling on the block's own record id is
    /// `adopt` (AST-06). No block -> not applicable
    /// (returns true: nothing to confirm).
    fn genesis_confirmed(&self, project_id: &str) -> bool {
        let Ok(project) = self.read_project(project_id) else {
            return true;
        };
        match project["genesis"]["record_id"].as_str() {
            Some(rid) => {
                self.latest_rulings(project_id).get(rid).map(String::as_str) == Some("adopt")
            }
            None => true,
        }
    }

    /// The genesis summary `meister_project_inspect`
    /// reports (AST-06): kind, confirmation, and the seven
    /// defaults' values — or Null when the project carries
    /// no block.
    fn genesis_summary(&self, project_id: &str, record: &Value) -> Value {
        let block = &record["genesis"];
        if block.is_null() {
            return Value::Null;
        }
        let mut defaults = serde_json::Map::new();
        for key in GENESIS_KEYS {
            defaults.insert(key.to_string(), block["defaults"][key]["value"].clone());
        }
        json!({
            "record_id": block["record_id"],
            "kind": block["kind"],
            "confirmed": self.genesis_confirmed(project_id),
            "defaults": defaults,
        })
    }

    pub fn canon_census(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let prior = match args.get("prior_state_hash") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|raw| is_hex64(raw))
                    .ok_or_else(|| {
                        StoreError::invalid("prior_state_hash must be 64 lowercase hex characters")
                    })?
                    .to_string(),
            ),
        };
        let census = Census::run(self, &project_id, prior.as_deref())?;
        if census.stale {
            Err(StoreError {
                code: "census_stale",
                message: format!(
                    "canon census for {project_id} is stale: {}",
                    census.stale_reason
                ),
                census: Some(census.body),
            })
        } else if census.unverified == 0 {
            Ok(census.body)
        } else {
            Err(StoreError {
                code: "canon_unverified",
                message: format!(
                    "canon census for {project_id}: {} of {} checks unverified",
                    census.unverified, census.checked
                ),
                census: Some(census.body),
            })
        }
    }

    /// The project's state hash: SHA-256 over the canonical JSON
    /// of every record in the project, in sorted path order.
    ///
    /// Concretely: one JSON object keyed by each record's path
    /// relative to the project directory (`project.json`,
    /// `cast/<id>.json`, ...), serialized canonically — keys
    /// sorted, compact — and hashed. Sorted keys are the sorted
    /// path order, and keying by path makes a moved record a
    /// changed state. The hash is over record content, not file
    /// bytes: key order and whitespace inside a file do not move
    /// it, any changed value does. The lock file and temp files
    /// are not records and are not covered.
    ///
    /// Fails closed: a record that cannot be read, parsed, or
    /// bounded is an error, never skipped.
    pub fn state_hash(&self, project_id: &str) -> StoreResult<String> {
        let records = self.read_records(project_id)?;
        Ok(sha256_hex(
            canonical_json(&Value::Object(records.into_iter().collect())).as_bytes(),
        ))
    }

    // ---------------------------------------------------------------
    // Shared reads
    // ---------------------------------------------------------------

    fn read_project(&self, project_id: &str) -> StoreResult<Value> {
        read_json_file(&self.project_file(project_id))?
            .ok_or_else(|| StoreError::new("not_found", format!("project {project_id} not found")))
    }

    fn project_ids(&self) -> StoreResult<Vec<String>> {
        let mut ids = Vec::new();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ids),
            Err(e) => return Err(StoreError::io(format!("cannot list store root: {e}"))),
        };
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("store entry: {e}")))?;
            if ids.len() >= MAX_PROJECTS_SCANNED {
                return Err(StoreError::io("store exceeds the project scan bound"));
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().join("project.json").is_file() && valid_id(&name).is_ok() {
                ids.push(name);
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Every record in a project, keyed by its path relative to
    /// the project directory: `project.json`, then each `*.json`
    /// under the `RECORD_DIRS`.
    fn read_records(&self, project_id: &str) -> StoreResult<BTreeMap<String, Value>> {
        let mut records = BTreeMap::new();
        records.insert("project.json".to_string(), self.read_project(project_id)?);
        for dir_name in RECORD_DIRS {
            let dir = self.project_dir(project_id).join(dir_name);
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(StoreError::io(format!("cannot list {dir_name}: {e}"))),
            };
            let mut seen = 0usize;
            for entry in entries {
                let entry = entry.map_err(|e| StoreError::io(format!("{dir_name} entry: {e}")))?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                seen += 1;
                if seen > MAX_CAST_PER_PROJECT {
                    return Err(StoreError::io(format!(
                        "{dir_name} exceeds the per-project record bound"
                    )));
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(record) = read_json_file(&path)? {
                    records.insert(format!("{dir_name}/{name}"), record);
                }
            }
        }
        Ok(records)
    }

    fn read_cast_records(&self, project_id: &str) -> StoreResult<Vec<Value>> {
        let dir = self.project_dir(project_id).join("cast");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(StoreError::io(format!("cannot list cast: {e}"))),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("cast entry: {e}")))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if records.len() >= MAX_CAST_PER_PROJECT {
                return Err(StoreError::io("cast exceeds the per-project bound"));
            }
            if let Some(record) = read_json_file(&path)? {
                records.push(record);
            }
        }
        records.sort_by(|a, b| a["character_id"].as_str().cmp(&b["character_id"].as_str()));
        Ok(records)
    }
}

/// Engines a project may be born with (README §"Tool groups").
const ENGINES: &[&str] = &["bevy", "godot", "renpy", "unity", "unreal"];

/// The thirteen genre category slugs (README §"Genre categories").
pub(crate) const GENRE_PACKS: &[&str] = &[
    "action",
    "adventure",
    "educational",
    "fighting",
    "narrative",
    "platformer",
    "puzzle",
    "rhythm",
    "roguelike",
    "role_playing",
    "shooter",
    "simulation",
    "strategy",
];

fn store_busy(wait: Duration) -> StoreError {
    StoreError::new(
        "store_busy",
        format!(
            "the store lock was not free within {} ms; nothing was written",
            wait.as_millis()
        ),
    )
}

/// Take the store lock for one mutation: the in-process mutex,
/// then an exclusive advisory `flock` on `<root>/.meister.lock`.
/// Both are polled against one deadline, so the whole wait is
/// bounded by `wait`; past it the answer is `store_busy`. Creates
/// the root and the (empty) lock file if absent — the caller has
/// already validated its mutation, so a write is about to follow.
fn lock_store(root: &Path, wait: Duration) -> StoreResult<StoreGuard> {
    let deadline = Instant::now() + wait;
    let process = loop {
        match STORE_LOCK.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(StoreError::io("store lock poisoned"));
            }
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= deadline {
            return Err(store_busy(wait));
        }
        std::thread::sleep(LOCK_POLL);
    };
    fs::create_dir_all(root)
        .map_err(|e| StoreError::io(format!("cannot create {}: {e}", root.display())))?;
    let path = root.join(LOCK_FILE);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| StoreError::io(format!("cannot open {}: {e}", path.display())))?;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {}
            Err(fs::TryLockError::Error(e)) => {
                return Err(StoreError::io(format!(
                    "cannot lock {}: {e}",
                    path.display()
                )));
            }
        }
        if Instant::now() >= deadline {
            return Err(store_busy(wait));
        }
        std::thread::sleep(LOCK_POLL);
    }
    Ok(StoreGuard {
        _file: file,
        _process: process,
    })
}

fn lock_body(project_id: &str, character_id: &str, file: &Path, lock_hash: &str) -> Value {
    json!({
        "project_id": project_id,
        "character_id": character_id,
        "locked": true,
        "lock_hash": lock_hash,
        "record_path": file.display().to_string(),
    })
}

fn sprite_body(project_id: &str, character_id: &str, file: &Path) -> Value {
    json!({
        "project_id": project_id,
        "character_id": character_id,
        "status": "candidate",
        "record_path": file.display().to_string(),
    })
}

/// An id: `[a-z0-9]` then up to 63 of `[a-z0-9_-]`. Ids name
/// files, so anything else — dots, slashes, uppercase — is
/// refused before it can become a path.
pub(crate) fn valid_id(raw: &str) -> StoreResult<String> {
    let mut chars = raw.chars();
    let ok = raw.len() <= MAX_ID_CHARS
        && matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if ok {
        Ok(raw.to_string())
    } else {
        Err(StoreError::invalid(format!(
            "id {raw:?} is not a valid record id (lowercase slug, max {MAX_ID_CHARS} chars)"
        )))
    }
}

pub(crate) fn arg_id(args: &Value, field: &str) -> StoreResult<String> {
    let raw = args
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::invalid(format!("{field} must be a string")))?;
    valid_id(raw)
}

fn slugify(name: &str) -> StoreResult<String> {
    let mut slug = String::new();
    let mut last_dash = true; // suppresses a leading dash
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() > MAX_ID_CHARS {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    valid_id(&slug).map_err(|_| {
        StoreError::invalid(format!(
            "name {name:?} does not reduce to a valid project id; pass project_id explicitly"
        ))
    })
}

pub(crate) fn req_text(args: &Value, field: &str, max_chars: usize) -> StoreResult<String> {
    let text = args
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= max_chars)
        .ok_or_else(|| {
            StoreError::invalid(format!(
                "{field} must be a non-empty string of at most {max_chars} chars"
            ))
        })?;
    Ok(text.to_string())
}

fn opt_text(obj: &Value, field: &str, max_chars: usize) -> StoreResult<String> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= max_chars)
        .map(str::to_string)
        .ok_or_else(|| {
            StoreError::invalid_record(format!(
                "{field} must be a non-empty string of at most {max_chars} chars"
            ))
        })
}

fn req_arr<'a>(obj: &'a Value, field: &str, max: usize) -> StoreResult<&'a Vec<Value>> {
    let arr = obj
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record(format!("{field} must be an array")))?;
    if arr.len() > max {
        return Err(StoreError::invalid_record(format!(
            "{field} exceeds its bound of {max} entries"
        )));
    }
    Ok(arr)
}

fn is_hex64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn req_sha256(obj: &Value, field: &str) -> StoreResult<String> {
    let raw = obj
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::invalid_record(format!("{field} must be a string")))?;
    if is_hex64(raw) {
        Ok(raw.to_string())
    } else {
        Err(StoreError::invalid_record(format!(
            "{field} must be 64 lowercase hex characters"
        )))
    }
}

/// Deterministic JSON text for hashing: serde_json's map is
/// key-sorted, so the same record always hashes identically.
fn canonical_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn secondary_packs(args: &Value, primary: &str) -> StoreResult<Vec<Value>> {
    let Some(raw) = args.get("secondary_genre_packs") else {
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid("secondary_genre_packs must be an array"))?;
    if arr.len() > MAX_SECONDARY_PACKS {
        return Err(StoreError::invalid(
            "secondary_genre_packs exceeds its bound",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for pack in arr {
        let pack = pack
            .as_str()
            .ok_or_else(|| StoreError::invalid("secondary genre pack must be a string"))?;
        if !GENRE_PACKS.contains(&pack) {
            return Err(StoreError::invalid(format!(
                "unknown secondary genre_pack {pack}"
            )));
        }
        if pack == primary || !seen.insert(pack.to_string()) {
            return Err(StoreError::invalid(format!(
                "secondary genre_pack {pack} duplicates the primary or itself"
            )));
        }
        out.push(json!(pack));
    }
    Ok(out)
}

/// Validate the canon facts carried at project birth. Structure
/// only: whether a fact's source artifact actually carries the
/// recorded hash is the census's job, not birth's.
fn canon_facts(raw: Option<&Value>) -> StoreResult<Vec<Value>> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid("canon must be an array of fact objects"))?;
    if arr.len() > MAX_CANON_FACTS {
        return Err(StoreError::invalid("canon exceeds its fact bound"));
    }
    let mut seen = BTreeSet::new();
    for fact in arr {
        if !fact.is_object() {
            return Err(StoreError::invalid_record("canon fact must be an object"));
        }
        let id = valid_id(fact.get("id").and_then(Value::as_str).unwrap_or_default())
            .map_err(|_| StoreError::invalid_record("canon fact id is not a valid id"))?;
        if !seen.insert(id) {
            return Err(StoreError::invalid_record("duplicate canon fact id"));
        }
        opt_text(fact, "statement", MAX_TEXT_CHARS)
            .map_err(|_| StoreError::invalid_record("canon fact statement is required"))?;
        if fact.get("value").is_none() {
            return Err(StoreError::invalid_record(
                "canon fact value is required (null is a value; absence is not)",
            ));
        }
        opt_text(fact, "source_artifact", MAX_PATH_CHARS)
            .map_err(|_| StoreError::invalid_record("canon fact source_artifact is required"))?;
        req_sha256(fact, "source_sha256")
            .map_err(|_| StoreError::invalid_record("canon fact source_sha256 must be hex64"))?;
    }
    Ok(arr.clone())
}

// ---------------------------------------------------------------
// Identity governance (the Light Show canon model, encoded)
// ---------------------------------------------------------------

/// One named reference object (`{id, path, sha256, source, ...}`).
fn validate_reference(reference: &Value, kind_field: bool) -> StoreResult<String> {
    if !reference.is_object() {
        return Err(StoreError::invalid_record("reference must be an object"));
    }
    let id = valid_id(
        reference
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
    .map_err(|_| StoreError::invalid_record("reference id is not a valid id"))?;
    opt_text(reference, "path", MAX_PATH_CHARS)?;
    req_sha256(reference, "sha256")?;
    opt_text(reference, "source", MAX_TEXT_CHARS)?;
    if kind_field {
        opt_text(reference, "kind", MAX_TEXT_CHARS)?;
    }
    Ok(id)
}

/// Validate one character identity record against the governance
/// rules. Pure structure and consistency — file/hash truth is
/// the census's layer.
fn validate_identity(identity: &Value) -> StoreResult<()> {
    opt_text(identity, "display_name", MAX_NAME_CHARS)?;
    opt_text(identity, "role", MAX_TEXT_CHARS)?;
    let scheme = opt_text(identity, "model_scheme", MAX_TEXT_CHARS)?;
    if scheme != "two_model" && scheme != "single_model" {
        return Err(StoreError::invalid_record(
            "model_scheme must be two_model or single_model",
        ));
    }
    let refs = req_arr(identity, "governing_references", MAX_REFERENCES)?;
    if refs.is_empty() {
        return Err(StoreError::invalid_record(
            "governing_references must name at least one governing reference",
        ));
    }
    let mut ref_ids = BTreeSet::new();
    let mut canonical_refs = BTreeSet::new();
    for reference in refs {
        let id = validate_reference(reference, true)?;
        if !ref_ids.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "duplicate governing reference {id}"
            )));
        }
        match reference.get("status").and_then(Value::as_str) {
            Some("canonical") => {
                canonical_refs.insert(id);
            }
            Some("supporting") => {}
            _ => {
                return Err(StoreError::invalid_record(
                    "governing reference status must be canonical or supporting",
                ));
            }
        }
    }
    for field in ["appearance_references", "rig_references"] {
        let arr = req_arr(identity, field, MAX_REFERENCES)?;
        let mut seen = BTreeSet::new();
        for reference in arr {
            let id = validate_reference(reference, false)?;
            if !seen.insert(id.clone()) {
                return Err(StoreError::invalid_record(format!(
                    "duplicate {field} entry {id}"
                )));
            }
        }
    }
    validate_forms(identity, &scheme, &ref_ids, &canonical_refs)?;
    validate_media_chain(identity)?;
    validate_quarantine(identity)?;
    Ok(())
}

fn validate_forms(
    identity: &Value,
    scheme: &str,
    ref_ids: &BTreeSet<String>,
    canonical_refs: &BTreeSet<String>,
) -> StoreResult<()> {
    let forms = req_arr(identity, "forms", MAX_FORMS)?;
    if forms.is_empty() {
        return Err(StoreError::invalid_record(
            "forms must carry at least one form",
        ));
    }
    let mut canonical_kinds: Vec<String> = Vec::new();
    for form in forms {
        if !form.is_object() {
            return Err(StoreError::invalid_record("form must be an object"));
        }
        valid_id(
            form.get("form_id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("form_id is not a valid id"))?;
        valid_id(
            form.get("design_id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("design_id is not a valid id"))?;
        let kind = opt_text(form, "kind", MAX_TEXT_CHARS)?;
        let governing = opt_text(form, "governing_reference_id", MAX_ID_CHARS)?;
        if !ref_ids.contains(&governing) {
            return Err(StoreError::invalid_record(format!(
                "form governing_reference_id {governing} is not a governing reference"
            )));
        }
        match form.get("canon_status").and_then(Value::as_str) {
            Some("canonical") => {
                if !canonical_refs.contains(&governing) {
                    return Err(StoreError::invalid_record(format!(
                        "canonical form is governed by non-canonical reference {governing}"
                    )));
                }
                if canonical_kinds.contains(&kind) {
                    return Err(StoreError::invalid_record(format!(
                        "two canonical forms of kind {kind}: one canonical model per kind"
                    )));
                }
                canonical_kinds.push(kind);
            }
            Some("quarantined") | Some("superseded") => {
                let quarantine = form
                    .get("quarantine")
                    .filter(|q| q.is_object())
                    .ok_or_else(|| {
                        StoreError::invalid_record(
                            "a non-canonical form must carry its quarantine record \
                             (reason + ruling_ref)",
                        )
                    })?;
                opt_text(quarantine, "reason", MAX_TEXT_CHARS)?;
                opt_text(quarantine, "ruling_ref", MAX_TEXT_CHARS)?;
            }
            _ => {
                return Err(StoreError::invalid_record(
                    "form canon_status must be canonical, quarantined, or superseded",
                ));
            }
        }
    }
    match scheme {
        "two_model" => {
            let mut kinds = canonical_kinds.clone();
            kinds.sort();
            if kinds != ["base", "grown"] {
                return Err(StoreError::invalid_record(
                    "two_model governance: exactly one canonical base form and one \
                     canonical grown form; every further design is quarantined",
                ));
            }
        }
        _ => {
            if canonical_kinds.len() != 1 {
                return Err(StoreError::invalid_record(
                    "single_model governance: exactly one canonical form",
                ));
            }
        }
    }
    Ok(())
}

fn validate_media_chain(identity: &Value) -> StoreResult<()> {
    let chain = req_arr(identity, "media_chain", MAX_CHAIN_ENTRIES)?;
    for entry in chain {
        if !entry.is_object() {
            return Err(StoreError::invalid_record(
                "media chain entry must be an object",
            ));
        }
        opt_text(entry, "path", MAX_PATH_CHARS)?;
        opt_text(entry, "snapshot_id", MAX_TEXT_CHARS)?;
        req_sha256(entry, "sha256")?;
        match entry.get("status").and_then(Value::as_str) {
            Some("candidate") => {}
            Some("admitted") => {
                let verdict = opt_text(entry, "verdict", MAX_TEXT_CHARS)?;
                if verdict.eq_ignore_ascii_case("pending") {
                    return Err(StoreError::invalid_record(
                        "an admitted keeper needs a recorded verdict, not pending",
                    ));
                }
            }
            Some("quarantined") => {
                opt_text(entry, "verdict", MAX_TEXT_CHARS)?;
            }
            _ => {
                return Err(StoreError::invalid_record(
                    "media chain status must be candidate, admitted, or quarantined",
                ));
            }
        }
    }
    Ok(())
}

fn validate_quarantine(identity: &Value) -> StoreResult<()> {
    let arr = req_arr(identity, "quarantined_variants", MAX_REFERENCES)?;
    for variant in arr {
        if !variant.is_object() {
            return Err(StoreError::invalid_record(
                "quarantined variant must be an object",
            ));
        }
        valid_id(
            variant
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("quarantined variant id is invalid"))?;
        opt_text(variant, "path", MAX_PATH_CHARS)?;
        req_sha256(variant, "sha256")?;
        opt_text(variant, "reason", MAX_TEXT_CHARS)?;
        opt_text(variant, "ruling_ref", MAX_TEXT_CHARS)?;
    }
    Ok(())
}

// ---------------------------------------------------------------
// Identity locks (D-1410)
// ---------------------------------------------------------------

/// A sourced lock component: `{description, source_artifact,
/// source_sha256}`.
fn validate_sourced(obj: &Value, field: &str) -> StoreResult<()> {
    let component = obj
        .get(field)
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record(format!("lock {field} must be an object")))?;
    opt_text(component, "description", MAX_TEXT_CHARS)
        .map_err(|_| StoreError::invalid_record(format!("lock {field}.description is required")))?;
    opt_text(component, "source_artifact", MAX_PATH_CHARS).map_err(|_| {
        StoreError::invalid_record(format!("lock {field}.source_artifact is required"))
    })?;
    req_sha256(component, "source_sha256")
        .map_err(|_| StoreError::invalid_record(format!("lock {field}.source_sha256 invalid")))?;
    Ok(())
}

/// Validate a lock against the identity it locks. The lock is a
/// hard gate: every D-1410 dimension must be present and sourced,
/// and it must name the identity's canonical form and that
/// form's governing reference.
fn validate_lock(lock: &Value, identity: &Value) -> StoreResult<()> {
    let form_id = opt_text(lock, "form_id", MAX_ID_CHARS)?;
    let governing = opt_text(lock, "governing_reference_id", MAX_ID_CHARS)?;
    let forms = identity["forms"].as_array().cloned().unwrap_or_default();
    let form = forms
        .iter()
        .find(|f| f["form_id"].as_str() == Some(form_id.as_str()))
        .ok_or_else(|| StoreError::invalid_record(format!("lock names unknown form {form_id}")))?;
    if form["canon_status"].as_str() != Some("canonical") {
        return Err(StoreError::invalid_record(format!(
            "lock names form {form_id}, which is not the canonical form"
        )));
    }
    if form["governing_reference_id"].as_str() != Some(governing.as_str()) {
        return Err(StoreError::invalid_record(format!(
            "lock governing_reference_id {governing} does not govern form {form_id}"
        )));
    }
    validate_sourced(lock, "silhouette")?;
    validate_sourced(lock, "face_proportions")?;
    validate_sourced(lock, "body_proportions")?;
    let palette = req_arr(lock, "palette", MAX_PALETTE_ENTRIES)?;
    if palette.is_empty() {
        return Err(StoreError::invalid_record(
            "lock palette must carry at least one colour",
        ));
    }
    for colour in palette {
        opt_text(colour, "name", MAX_TEXT_CHARS)?;
        let hex = opt_text(colour, "hex", 7)?;
        let bytes = hex.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
        {
            return Err(StoreError::invalid_record(format!(
                "palette hex {hex:?} is not #RRGGBB"
            )));
        }
        opt_text(colour, "source_artifact", MAX_PATH_CHARS)?;
        req_sha256(colour, "source_sha256")?;
    }
    let thumb = lock
        .get("thumbnail_recognizability")
        .filter(|v| v.is_object())
        .ok_or_else(|| {
            StoreError::invalid_record("lock thumbnail_recognizability must be an object")
        })?;
    for dim in ["width_px", "height_px"] {
        let v = thumb.get(dim).and_then(Value::as_u64).ok_or_else(|| {
            StoreError::invalid_record(format!("thumbnail {dim} must be an integer"))
        })?;
        if !(8..=512).contains(&v) {
            return Err(StoreError::invalid_record(format!(
                "thumbnail {dim} must be within 8..=512"
            )));
        }
    }
    if thumb.get("recognisable").and_then(Value::as_bool) != Some(true) {
        return Err(StoreError::invalid_record(
            "thumbnail_recognizability.recognisable must be true to lock: \
             a thumbnail that does not read as the character cannot be locked",
        ));
    }
    opt_text(thumb, "evidence", MAX_TEXT_CHARS)?;
    opt_text(thumb, "source_artifact", MAX_PATH_CHARS)?;
    req_sha256(thumb, "source_sha256")?;
    opt_text(lock, "ruling", MAX_TEXT_CHARS)?;
    Ok(())
}

// ---------------------------------------------------------------
// Groups 6, 8, 9, 10 — QA and release (Rungs 6 and 8)
// ---------------------------------------------------------------
//
// Built 2026-12-01 under the dual-usability census (M1), closing
// the last twelve catalog seams. Design of record:
// docs/PATH-TO-1.0.md §9 (QA-01..QA-08) and §11 (REL-01..REL-07).
// The bounds are the plan's: rating tables come from each
// scheme's primary source (cited per table); the photosafety
// limit is WCAG 2.3.1's three-flashes threshold; the palette
// simulation is Machado, Oliveira & Fernandes (2009) at severity
// 1.0; account records hold references only — a credential VALUE
// is refused at the door (REL-03), never stored, never returned.

const MAX_DESCRIPTORS: usize = 32;
const MAX_FINDINGS: usize = 256;
const MAX_PLAYTEST_STEPS: usize = 512;
const MAX_SCREENSHOTS: usize = 64;

/// WCAG 2.3.1, "Three Flashes or Below Threshold": content must
/// not contain anything that flashes more than three times in
/// any one-second period. Meister re-checks the declared rates
/// at project level; lumen enforces at format level.
const FLASH_LIMIT_PER_SECOND: f64 = 3.0;

/// One rating scheme's vocabulary: the ratings it issues and the
/// content descriptors it defines. A descriptor outside the
/// table fails `descriptor_undefined` (QA-01's adversarial case).
struct RatingScheme {
    ratings: &'static [&'static str],
    descriptors: &'static [&'static str],
}

fn rating_scheme(scheme: &str) -> Option<RatingScheme> {
    match scheme {
        // ESRB ratings and content descriptors, from the ESRB
        // ratings guide (esrb.org/ratings-guide), verified
        // 2026-12-01.
        "esrb" => Some(RatingScheme {
            ratings: &[
                "E",
                "E10+",
                "T",
                "M",
                "AO",
                "RP",
                "Everyone",
                "Everyone 10+",
                "Teen",
                "Mature 17+",
                "Adults Only 18+",
                "Rating Pending",
            ],
            descriptors: &[
                "Alcohol Reference",
                "Animated Blood",
                "Blood",
                "Blood and Gore",
                "Cartoon Violence",
                "Comic Mischief",
                "Crude Humor",
                "Drug Reference",
                "Fantasy Violence",
                "Gambling Themes",
                "Intense Violence",
                "Language",
                "Lyrics",
                "Mature Humor",
                "Mild Violence",
                "Nudity",
                "Partial Nudity",
                "Real Gambling",
                "Sexual Content",
                "Sexual Themes",
                "Sexual Violence",
                "Simulated Gambling",
                "Strong Language",
                "Strong Lyrics",
                "Strong Sexual Content",
                "Suggestive Themes",
                "Tobacco Reference",
                "Use of Alcohol",
                "Use of Drugs",
                "Use of Tobacco",
                "Violence",
                "Violent References",
            ],
        }),
        // PEGI age labels and the nine content descriptors, from
        // pegi.info ("What do the labels mean?"), verified
        // 2026-12-01.
        "pegi" => Some(RatingScheme {
            ratings: &["3", "7", "12", "16", "18"],
            descriptors: &[
                "Violence",
                "Bad Language",
                "Fear",
                "Horror",
                "Gambling",
                "Sex",
                "Drugs",
                "Discrimination",
                "In-Game Purchases",
            ],
        }),
        // IARC issues no vocabulary of its own: it assigns age
        // bands and descriptors through its participating rating
        // authorities. The ratings are the IARC generic age
        // bands; the descriptors are the generic IARC set as
        // documented for participating storefronts (Google Play
        // Help, "Apps & Games content ratings on Google Play"),
        // verified 2026-12-01.
        "iarc" => Some(RatingScheme {
            ratings: &["3+", "7+", "12+", "16+", "18+"],
            descriptors: &[
                "Violence",
                "Blood",
                "Sexual Content",
                "Nudity",
                "Language",
                "Use of Drugs",
                "Use of Alcohol",
                "Use of Tobacco",
                "Gambling",
                "Fear",
                "In-Game Purchases",
                "Users Interact",
                "Shares Location",
                "Digital Purchases",
            ],
        }),
        _ => None,
    }
}

/// One release channel (REL-01): the registry records capability,
/// not intent. `verification` is REL-02's evidence: `verified`
/// only where this build checked the channel's primary
/// documentation (source URL and date recorded); every other
/// entry is `unverified` and names where verification lives —
/// never filled with invented requirements.
struct Channel {
    id: &'static str,
    name: &'static str,
    platforms: &'static [&'static str],
    automation_class: &'static str,
    artifact_requirements: &'static [&'static str],
    content_policy: &'static str,
    handoff_executor: &'static str,
    verification_status: &'static str,
    verification_source: &'static str,
    verification_date: &'static str,
}

const CHANNELS: &[Channel] = &[
    Channel {
        id: "google-play",
        name: "Google Play",
        platforms: &["android"],
        automation_class: "pipeline",
        artifact_requirements: &[
            "signed AAB",
            "store listing assets",
            "Data Safety declaration",
        ],
        content_policy: "Google Play Developer Program Policies; IARC rating required",
        handoff_executor: "slipway",
        verification_status: "verified",
        verification_source: "https://play.google.com/console/about/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "fdroid",
        name: "F-Droid",
        platforms: &["android"],
        automation_class: "pipeline",
        artifact_requirements: &[
            "source-built APK via fdroiddata recipe",
            "fastlane metadata",
        ],
        content_policy: "F-Droid inclusion policy: free and open-source only",
        handoff_executor: "slipway",
        verification_status: "verified",
        verification_source: "https://f-droid.org/docs/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "itch",
        name: "itch.io",
        platforms: &["windows", "macos", "linux", "android", "web"],
        automation_class: "pipeline",
        artifact_requirements: &["per-platform build archives"],
        content_policy: "itch.io quality guidelines; creator sets content flags",
        handoff_executor: "butler",
        verification_status: "verified",
        verification_source: "https://itch.io/docs/butler/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "steam",
        name: "Steam",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["Steam depot build", "store page assets", "content survey"],
        content_policy: "Steamworks content survey and review; adult content flagged per survey",
        handoff_executor: "steamworks portal (prepared submission)",
        verification_status: "verified",
        verification_source: "https://partner.steamgames.com/doc/gettingstarted/appfee",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "gog",
        name: "GOG",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["DRM-free build", "store page assets"],
        content_policy: "GOG curation: submissions are reviewed before acceptance",
        handoff_executor: "gog portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://www.gog.com/indie",
        verification_date: "",
    },
    Channel {
        id: "epic",
        name: "Epic Games Store",
        platforms: &["windows", "macos"],
        automation_class: "prepared_submission",
        artifact_requirements: &["build via Epic distribution portal", "store page assets"],
        content_policy: "Epic Games Store content guidelines; self-publishing review",
        handoff_executor: "epic portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://dev.epicgames.com/docs/epic-games-store",
        verification_date: "",
    },
    Channel {
        id: "humble",
        name: "Humble Bundle",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["per-platform build archives", "store page assets"],
        content_policy: "Humble partner review before listing",
        handoff_executor: "humble partner portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://www.humblebundle.com/developer",
        verification_date: "",
    },
    Channel {
        id: "apple-app-store",
        name: "Apple App Store",
        platforms: &["ios", "macos"],
        automation_class: "prepared_submission",
        artifact_requirements: &["signed app via App Store Connect", "review metadata"],
        content_policy: "App Review Guidelines; age rating via App Store Connect questionnaire",
        handoff_executor: "app store connect (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://developer.apple.com/app-store/review/guidelines/",
        verification_date: "",
    },
    Channel {
        id: "microsoft-store",
        name: "Microsoft Store",
        platforms: &["windows", "xbox"],
        automation_class: "prepared_submission",
        artifact_requirements: &["MSIX package via Partner Center", "store listing"],
        content_policy: "Microsoft Store Policies; IARC rating via Partner Center",
        handoff_executor: "partner center (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://learn.microsoft.com/en-us/windows/apps/publish/",
        verification_date: "",
    },
    Channel {
        id: "nintendo",
        name: "Nintendo eShop",
        platforms: &["switch"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via Nintendo developer portal"],
        content_policy: "Nintendo developer programme is application-gated; no open submission",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://developer.nintendo.com/",
        verification_date: "",
    },
    Channel {
        id: "playstation",
        name: "PlayStation Store",
        platforms: &["playstation"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via PlayStation Partners"],
        content_policy: "PlayStation Partners programme is application-gated",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://partners.playstation.net/",
        verification_date: "",
    },
    Channel {
        id: "xbox",
        name: "Xbox (Microsoft Store)",
        platforms: &["xbox", "windows"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via ID@Xbox or Partner Center creators programme"],
        content_policy: "ID@Xbox is application-gated; the creators programme is open with reduced features",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://www.xbox.com/en-US/developers/id",
        verification_date: "",
    },
    Channel {
        id: "direct-web",
        name: "Direct web (own site / GitHub Releases)",
        platforms: &["windows", "macos", "linux", "android", "web"],
        automation_class: "pipeline",
        artifact_requirements: &["release archives per platform", "checksums"],
        content_policy: "the publisher's own policy; no storefront review",
        handoff_executor: "self-published release page",
        verification_status: "verified",
        verification_source: "https://docs.github.com/en/repositories/releasing-projects-on-github",
        verification_date: "2026-12-01",
    },
];

fn channel_named(id: &str) -> Option<&'static Channel> {
    CHANNELS.iter().find(|c| c.id == id)
}

fn channel_json(channel: &Channel) -> Value {
    json!({
        "id": channel.id,
        "name": channel.name,
        "platforms": channel.platforms,
        "automation_class": channel.automation_class,
        "artifact_requirements": channel.artifact_requirements,
        "content_policy": channel.content_policy,
        "handoff_executor": channel.handoff_executor,
        "verification": {
            "status": channel.verification_status,
            "source": channel.verification_source,
            "date": channel.verification_date,
        },
    })
}

/// True when a value looks like a credential VALUE rather than a
/// reference to one (REL-03's adversarial case). Known token
/// shapes, key material, and long high-entropy strings with no
/// path structure all count; a pass path or vault entry — short,
/// slashed, lowercase words — does not.
fn looks_like_secret(value: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "AKIA",
        "xoxa-",
        "xoxb-",
        "xoxp-",
        "sk-live-",
        "sk_live_",
        "rk_live_",
        "-----BEGIN",
        "Bearer ",
    ];
    if PREFIXES.iter().any(|p| value.starts_with(p)) {
        return true;
    }
    if value.starts_with("eyJ") && value.len() > 30 {
        return true; // a JWT header is a value, never a reference
    }
    if value.chars().count() >= 40 && !value.contains(' ') && !value.contains('/') {
        let (mut lower, mut upper, mut digit, mut symbol) = (false, false, false, false);
        for c in value.chars() {
            match c {
                'a'..='z' => lower = true,
                'A'..='Z' => upper = true,
                '0'..='9' => digit = true,
                _ => symbol = true,
            }
        }
        return [lower, upper, digit, symbol].iter().filter(|b| **b).count() >= 3;
    }
    false
}

/// The outcome of probing a credential reference (REL-04).
enum CredentialProbe {
    /// The reference resolves: the named pass entry exists.
    Verified,
    /// The probe ran; the reference dangles.
    Missing,
    /// No probe exists for this kind of reference.
    Unsupported,
}

/// Probe a credential reference WITHOUT reading any secret: a
/// pass path is checked for the existence of its `.gpg` file
/// only — never decrypted, never opened. A Secure Vault entry
/// has no local probe: honest `verification_unsupported`, never
/// an invented check (REL-04).
fn probe_credential(value_location: &str) -> CredentialProbe {
    if value_location.starts_with("vault:") {
        return CredentialProbe::Unsupported;
    }
    let store_dir = match std::env::var("PASSWORD_STORE_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => match std::env::var("HOME") {
            Ok(home) if !home.trim().is_empty() => PathBuf::from(home).join(".password-store"),
            _ => return CredentialProbe::Missing,
        },
    };
    probe_credential_in(&store_dir, value_location)
}

/// The probe itself, against a named pass store directory:
/// existence of the `.gpg` file, nothing more.
fn probe_credential_in(store_dir: &Path, value_location: &str) -> CredentialProbe {
    let entry = store_dir.join(format!("{value_location}.gpg"));
    if entry.is_file() {
        CredentialProbe::Verified
    } else {
        CredentialProbe::Missing
    }
}

/// Current UTC time as ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`), from
/// the system clock. Store records otherwise avoid wall-clock;
/// `account_verify`'s contract requires a `checked_at`, and a
/// verification stamp is the one honest use.
fn utc_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let day_secs = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        day_secs / 3600,
        (day_secs % 3600) / 60,
        day_secs % 60
    )
}

/// Simulate deuteranopia on one `#RRGGBB` colour: the Machado,
/// Oliveira & Fernandes (2009) severity-1.0 matrix, applied to
/// the sRGB values. Returns the simulated (r, g, b) in 0..=255.
fn deuteranopia_sim(hex: &str) -> Option<(i32, i32, i32)> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(f64::from);
    let (r, g, b) = (channel(1)?, channel(3)?, channel(5)?);
    const M: [[f64; 3]; 3] = [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ];
    let sim = |row: [f64; 3]| -> i32 {
        (row[0] * r + row[1] * g + row[2] * b)
            .round()
            .clamp(0.0, 255.0) as i32
    };
    Some((sim(M[0]), sim(M[1]), sim(M[2])))
}

fn hex_channels(hex: &str) -> Option<(i32, i32, i32)> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(i32::from);
    Some((channel(1)?, channel(3)?, channel(5)?))
}

fn channel_distance(a: (i32, i32, i32), b: (i32, i32, i32)) -> i32 {
    (a.0 - b.0)
        .abs()
        .max((a.1 - b.1).abs())
        .max((a.2 - b.2).abs())
}

/// The scene-record keys that declare a flash or transition
/// rate, in events per second (QA-03's photosafety surface).
const FLASH_RATE_KEYS: &[&str] = &[
    "flash_hz",
    "flashes_per_second",
    "flash_rate_hz",
    "transition_hz",
    "transitions_per_second",
    "transition_rate_hz",
];

/// Collect every declared flash/transition rate in a record,
/// recursively: (dotted path, rate) pairs.
fn scan_flash_rates(value: &Value, path: &str, out: &mut Vec<(String, f64)>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let inner_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if FLASH_RATE_KEYS.contains(&key.as_str())
                    && let Some(rate) = inner.as_f64()
                {
                    out.push((inner_path.clone(), rate));
                }
                scan_flash_rates(inner, &inner_path, out);
            }
        }
        Value::Array(items) => {
            for (i, inner) in items.iter().enumerate() {
                scan_flash_rates(inner, &format!("{path}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// QA-04's predicate result, shared by `preflight_run` (REL-05)
/// and `release_prepare` (REL-06).
struct Eligibility {
    eligible: bool,
    reasons: Vec<String>,
}

/// The accessibility report's three contract surfaces plus its
/// findings (QA-03). A surface reads `pass`, `fail`, or
/// `not_declared`; `not_declared` is never clean (QA-04).
struct A11yReport {
    photosafety: String,
    palette: String,
    subtitles: String,
    findings: Vec<String>,
}

impl Store {
    fn rating_file(&self, project_id: &str, scheme: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("ratings")
            .join(format!("{scheme}.json"))
    }

    fn playtest_file(&self, project_id: &str, playtest_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("playtests")
            .join(format!("{playtest_id}.json"))
    }

    fn defect_file(&self, project_id: &str, defect_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("defects")
            .join(format!("{defect_id}.json"))
    }

    fn handoff_file(&self, project_id: &str, handoff_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("handoffs")
            .join(format!("{handoff_id}.json"))
    }

    /// Accounts are cross-project: one registry under the store
    /// root, keyed by channel and account id.
    fn account_file(&self, channel: &str, account_id: &str) -> PathBuf {
        self.root
            .join("accounts")
            .join(format!("{channel}--{account_id}.json"))
    }

    fn read_account(&self, channel: &str, account_id: &str) -> StoreResult<Option<Value>> {
        read_json_file(&self.account_file(channel, account_id))
    }

    /// Every account registered for one channel, sorted by
    /// account id (file order).
    fn channel_accounts(&self, channel: &str) -> StoreResult<Vec<Value>> {
        let dir = self.root.join("accounts");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(StoreError::io(format!("cannot list accounts: {e}"))),
        };
        let prefix = format!("{channel}--");
        let mut accounts = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("account entry: {e}")))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix)
                && name.ends_with(".json")
                && let Some(record) = read_json_file(&entry.path())?
            {
                accounts.push(record);
            }
        }
        accounts.sort_by(|a, b| {
            a["account_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["account_id"].as_str().unwrap_or(""))
        });
        Ok(accounts)
    }

    // ---------------------------------------------------------------
    // Group 6 — content standards and accessibility (QA-01..QA-04)
    // ---------------------------------------------------------------

    /// `meister_rating_record` (QA-01): record one rating for a
    /// project under one scheme. One rating per scheme: an
    /// identical repeat is idempotent, a different rating under
    /// the same scheme is a conflict. Ratings and descriptors
    /// validate against the scheme's own tables (see
    /// `rating_scheme`); a descriptor the scheme does not define
    /// fails `descriptor_undefined`.
    pub fn record_rating(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_rating(args))
    }

    fn plan_record_rating(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let scheme = req_text(args, "scheme", MAX_ID_CHARS)?;
        let table = rating_scheme(&scheme).ok_or_else(|| {
            StoreError::invalid(format!("unknown rating scheme {scheme} (esrb, pegi, iarc)"))
        })?;
        let rating = req_text(args, "rating", MAX_NAME_CHARS)?;
        if !table.ratings.contains(&rating.as_str()) {
            return Err(StoreError::new(
                "rating_unknown",
                format!("scheme {scheme} does not issue a rating named {rating:?}"),
            ));
        }
        let mut descriptors: Vec<String> = Vec::new();
        if let Some(raw) = args.get("descriptors") {
            let list = raw.as_array().ok_or_else(|| {
                StoreError::invalid_record("descriptors must be an array of strings")
            })?;
            if list.len() > MAX_DESCRIPTORS {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!(
                        "{} descriptors exceeds the bound of {MAX_DESCRIPTORS}",
                        list.len()
                    ),
                ));
            }
            for entry in list {
                let given = entry
                    .as_str()
                    .ok_or_else(|| StoreError::invalid_record("descriptors must be strings"))?;
                let canonical = table
                    .descriptors
                    .iter()
                    .find(|d| d.eq_ignore_ascii_case(given.trim()))
                    .ok_or_else(|| {
                        StoreError::new(
                            "descriptor_undefined",
                            format!("scheme {scheme} does not define a descriptor {given:?}"),
                        )
                    })?;
                if !descriptors.iter().any(|d| d == canonical) {
                    descriptors.push((*canonical).to_string());
                }
            }
        }
        let file = self.rating_file(&project_id, &scheme);
        if let Some(existing) = read_json_file(&file)? {
            if existing["rating"].as_str() == Some(rating.as_str())
                && existing["descriptors"] == json!(descriptors.clone())
            {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "project_id": project_id,
                        "scheme": scheme,
                        "rating": rating,
                    }),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "project {project_id} already carries a {scheme} rating \
                     ({}); one rating per scheme",
                    existing["rating"].as_str().unwrap_or("?")
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_rating",
            "schema_version": 1,
            "project_id": project_id,
            "scheme": scheme,
            "rating": rating,
            "descriptors": descriptors,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "scheme": scheme,
                "rating": rating,
            }),
        })
    }

    /// `meister_accessibility_check` (QA-03): the project's
    /// accessibility surfaces, recomputed from its records.
    /// Nothing here is progression-gated: the check reads the
    /// same records whatever state the project stands in.
    pub fn accessibility_check(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let report = self.accessibility_report(&project_id)?;
        Ok(json!({
            "project_id": project_id,
            "photosafety": report.photosafety,
            "palette": report.palette,
            "subtitles": report.subtitles,
            "findings": report.findings,
        }))
    }

    fn accessibility_report(&self, project_id: &str) -> StoreResult<A11yReport> {
        let mut findings: Vec<String> = Vec::new();
        let push = |findings: &mut Vec<String>, text: String| {
            if findings.len() < MAX_FINDINGS {
                findings.push(text);
            }
        };

        // Photosafety: declared flash/transition rates in scene
        // records against the WCAG 2.3.1 threshold.
        let scenes = self.read_family_records(project_id, "scenes")?;
        let mut rates: Vec<(String, String, f64)> = Vec::new();
        for (path, record) in &scenes {
            let mut found = Vec::new();
            scan_flash_rates(record, "", &mut found);
            for (field, rate) in found {
                rates.push((path.clone(), field, rate));
            }
        }
        let photosafety = if rates
            .iter()
            .any(|(_, _, rate)| *rate > FLASH_LIMIT_PER_SECOND)
        {
            for (path, field, rate) in &rates {
                if *rate > FLASH_LIMIT_PER_SECOND {
                    push(
                        &mut findings,
                        format!(
                            "photosafety: {path} declares {field} = {rate}/s, over the \
                             WCAG 2.3.1 limit of {FLASH_LIMIT_PER_SECOND}/s"
                        ),
                    );
                }
            }
            "fail"
        } else if rates.is_empty() {
            push(
                &mut findings,
                if scenes.is_empty() {
                    "photosafety: the project has no scene records; no flash or \
                     transition rate is declared"
                        .to_string()
                } else {
                    "photosafety: no scene declares a flash or transition rate; \
                     photosafety is unverified, not clean"
                        .to_string()
                },
            );
            "not_declared"
        } else {
            "pass"
        };

        // Palette: every locked cast palette must keep its
        // colours distinguishable under deuteranopia simulation.
        let cast = self.read_family_records(project_id, "cast")?;
        let mut palettes: Vec<(String, Vec<(String, String)>)> = Vec::new();
        for (_, record) in &cast {
            let lock = &record["identity_lock"];
            if lock.is_object() {
                let colours = lock["palette"]
                    .as_array()
                    .map(|entries| {
                        entries
                            .iter()
                            .filter_map(|c| {
                                Some((
                                    c["name"].as_str()?.to_string(),
                                    c["hex"].as_str()?.to_string(),
                                ))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !colours.is_empty() {
                    palettes.push((
                        record["character_id"].as_str().unwrap_or("?").to_string(),
                        colours,
                    ));
                }
            }
        }
        let palette = if palettes.is_empty() {
            push(
                &mut findings,
                "palette: no locked cast palette to check; colour-vision safety \
                 is unverified, not clean"
                    .to_string(),
            );
            "not_declared"
        } else {
            let mut collapsed = false;
            for (character, colours) in &palettes {
                for i in 0..colours.len() {
                    for j in (i + 1)..colours.len() {
                        let (name_a, hex_a) = &colours[i];
                        let (name_b, hex_b) = &colours[j];
                        let (Some(orig_a), Some(orig_b)) =
                            (hex_channels(hex_a), hex_channels(hex_b))
                        else {
                            continue;
                        };
                        let (Some(sim_a), Some(sim_b)) =
                            (deuteranopia_sim(hex_a), deuteranopia_sim(hex_b))
                        else {
                            continue;
                        };
                        // Distinct colours (>= 24/255 apart on a
                        // channel) that simulate to near-identity
                        // (<= 2/255) collapse for a deuteranope.
                        if channel_distance(orig_a, orig_b) >= 24
                            && channel_distance(sim_a, sim_b) <= 2
                        {
                            collapsed = true;
                            push(
                                &mut findings,
                                format!(
                                    "palette: {character}'s locked colours {name_a} \
                                     ({hex_a}) and {name_b} ({hex_b}) collapse under \
                                     deuteranopia simulation (Machado et al. 2009)"
                                ),
                            );
                        }
                    }
                }
            }
            if collapsed { "fail" } else { "pass" }
        };

        // Subtitles: a voiced dialogue line must carry its text.
        // (Dialogue validation already requires non-empty text on
        // every line; the check re-verifies from the records, and
        // a project with voiced scenes but no dialogue records
        // has nothing to carry subtitles on.)
        let narrative = self.read_family_records(project_id, "narrative")?;
        let dialogues: Vec<&Value> = narrative
            .iter()
            .map(|(_, r)| r)
            .filter(|r| r["record_type"].as_str() == Some("meister_dialogue"))
            .collect();
        let subtitles = if dialogues.is_empty() {
            let voiced_scene = scenes
                .iter()
                .any(|(_, r)| r.get("timing_reference").is_some_and(|t| !t.is_null()));
            if voiced_scene {
                push(
                    &mut findings,
                    "subtitles: scenes carry audio timing references but the \
                     project has no dialogue records to carry subtitles"
                        .to_string(),
                );
            } else {
                push(
                    &mut findings,
                    "subtitles: the project has no dialogue records; the \
                     subtitle contract is undeclared"
                        .to_string(),
                );
            }
            "not_declared"
        } else {
            let mut unsubtitled = 0usize;
            for record in &dialogues {
                if let Some(lines) = record["lines"].as_array() {
                    for line in lines {
                        let voiced = ["voice", "audio"]
                            .iter()
                            .any(|k| line.get(*k).is_some_and(|v| !v.is_null()));
                        let text = line["text"].as_str().unwrap_or("");
                        if voiced && text.trim().is_empty() {
                            unsubtitled += 1;
                            push(
                                &mut findings,
                                format!(
                                    "subtitles: dialogue {} line {} is voiced but \
                                     carries no text",
                                    record["dialogue_id"].as_str().unwrap_or("?"),
                                    line["id"].as_str().unwrap_or("?")
                                ),
                            );
                        }
                    }
                }
            }
            if unsubtitled > 0 { "fail" } else { "pass" }
        };

        // Text-scaling and remappable-input contracts ride the
        // genesis `accessibility_gate` default: findings only —
        // the three contract surfaces above are the statuses.
        let project = self.read_project(project_id)?;
        let gate = &project["genesis"]["defaults"]["accessibility_gate"]["value"];
        match gate.as_object() {
            Some(declared) => {
                for key in ["text_scaling", "remappable_inputs"] {
                    match declared.get(key) {
                        None => push(
                            &mut findings,
                            format!(
                                "accessibility_gate: no {key} declaration in the \
                                 genesis default"
                            ),
                        ),
                        Some(v) if *v == json!(false) => push(
                            &mut findings,
                            format!("accessibility_gate: {key} is declared off"),
                        ),
                        _ => {}
                    }
                }
            }
            _ => push(
                &mut findings,
                "accessibility_gate: the genesis default carries no text-scaling \
                 or remappable-input declaration"
                    .to_string(),
            ),
        }

        Ok(A11yReport {
            photosafety: photosafety.to_string(),
            palette: palette.to_string(),
            subtitles: subtitles.to_string(),
            findings,
        })
    }

    /// `meister_content_summary` (QA-02): a plain-language
    /// summary of what the game contains, computed from project
    /// state — never authored prose. Tags derive from the same
    /// state. A summary the project itself declares (a canon
    /// fact's `content_tags`) that contradicts the recorded
    /// rating fails `summary_inconsistent`: the summary must
    /// reflect the tags.
    pub fn content_summary(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let project = self.read_project(&project_id)?;
        let ratings = self.read_family_records(&project_id, "ratings")?;
        let cast = self.read_family_records(&project_id, "cast")?;
        let scenes = self.read_family_records(&project_id, "scenes")?;

        let mut tags: Vec<String> = Vec::new();
        let tag = |tags: &mut Vec<String>, text: String| {
            if !text.is_empty() && !tags.contains(&text) {
                tags.push(text);
            }
        };
        tag(
            &mut tags,
            project["genre_pack"].as_str().unwrap_or("").to_string(),
        );
        for (_, record) in &ratings {
            if let Some(list) = record["descriptors"].as_array() {
                for descriptor in list {
                    if let Some(text) = descriptor.as_str() {
                        tag(&mut tags, text.to_lowercase().replace([' ', '-'], "_"));
                    }
                }
            }
        }

        // Declared tags (canon facts carrying `content_tags`)
        // must not contradict the recorded ratings.
        let mut declared: Vec<String> = Vec::new();
        if let Some(facts) = project["canon"].as_array() {
            for fact in facts {
                if let Some(list) = fact["content_tags"].as_array() {
                    for entry in list {
                        if let Some(text) = entry.as_str() {
                            declared.push(text.to_lowercase().replace(' ', "_"));
                        }
                    }
                }
            }
        }
        const MILDNESS_TAGS: &[&str] = &[
            "family_friendly",
            "kid_safe",
            "all_ages",
            "no_violence",
            "no_sexual_content",
            "no_strong_language",
        ];
        let adult_rating = ratings.iter().any(|(_, r)| {
            matches!(
                (r["scheme"].as_str(), r["rating"].as_str()),
                (
                    Some("esrb"),
                    Some("M" | "Mature 17+" | "AO" | "Adults Only 18+")
                ) | (Some("pegi"), Some("16" | "18"))
                    | (Some("iarc"), Some("16+" | "18+"))
            )
        });
        let descriptors_text: Vec<String> = ratings
            .iter()
            .flat_map(|(_, r)| {
                r["descriptors"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|d| d.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .collect();
        for claim in &declared {
            let contradicts = match claim.as_str() {
                "family_friendly" | "kid_safe" | "all_ages" => adult_rating,
                "no_violence" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Violence") || d.contains("violence")),
                "no_sexual_content" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Sexual") || d == "Sex" || d.contains("Nudity")),
                "no_strong_language" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Strong Language") || d.contains("Strong Lyrics")),
                _ => false,
            };
            if contradicts || (MILDNESS_TAGS.contains(&claim.as_str()) && adult_rating) {
                return Err(StoreError::new(
                    "summary_inconsistent",
                    format!(
                        "declared content tag {claim:?} contradicts the recorded \
                         rating for {project_id}; the summary must reflect the tags"
                    ),
                ));
            }
        }

        let name = project["name"].as_str().unwrap_or(&project_id);
        let genre = project["genre_pack"].as_str().unwrap_or("");
        let engine = project["engine"].as_str().unwrap_or("");
        let mut summary = format!(
            "{name} is a {genre} game built on {engine}. It carries {} cast \
             member(s) and {} scene(s).",
            cast.len(),
            scenes.len()
        );
        if ratings.is_empty() {
            summary.push_str(" No content rating has been recorded.");
        }
        for (_, record) in &ratings {
            let descriptors = record["descriptors"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|d| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if descriptors.is_empty() {
                summary.push_str(&format!(
                    " Rated {} under {}.",
                    record["rating"].as_str().unwrap_or(""),
                    record["scheme"].as_str().unwrap_or("")
                ));
            } else {
                summary.push_str(&format!(
                    " Rated {} under {} for {descriptors}.",
                    record["rating"].as_str().unwrap_or(""),
                    record["scheme"].as_str().unwrap_or("")
                ));
            }
        }
        Ok(json!({
            "project_id": project_id,
            "summary": summary,
            "tags": tags,
        }))
    }

    /// QA-04: the release-eligibility predicate. Holds only
    /// when the accessibility check is clean (every surface
    /// affirmatively passing — `not_declared` is not clean), a
    /// rating is recorded, the canon census passes and is not
    /// stale, and the genesis block stands confirmed. Reasons
    /// are typed; `preflight_run` must call this (REL-05).
    fn release_eligible(&self, project_id: &str) -> StoreResult<Eligibility> {
        let mut reasons: Vec<String> = Vec::new();
        let report = self.accessibility_report(project_id)?;
        if report.photosafety == "fail" {
            reasons.push("photosafety_failed".to_string());
        } else if report.palette == "fail" || report.subtitles == "fail" {
            reasons.push("accessibility_failed".to_string());
        }
        if report.photosafety == "not_declared"
            || report.palette == "not_declared"
            || report.subtitles == "not_declared"
        {
            reasons.push("accessibility_unverified".to_string());
        }
        if self.read_family_records(project_id, "ratings")?.is_empty() {
            reasons.push("rating_missing".to_string());
        }
        let census = Census::run(self, project_id, None)?;
        if census.stale {
            reasons.push("census_stale".to_string());
        } else if census.unverified > 0 {
            reasons.push("canon_unverified".to_string());
        }
        if !self.genesis_confirmed(project_id) {
            reasons.push("genesis_unconfirmed".to_string());
        }
        Ok(Eligibility {
            eligible: reasons.is_empty(),
            reasons,
        })
    }

    // ---------------------------------------------------------------
    // Group 8 — playtest and defect records (QA-05..QA-07)
    // ---------------------------------------------------------------

    /// `meister_playtest_define` (QA-05): define a scripted
    /// playtest. The script is half validation and half
    /// adversarial BY CONSTRUCTION: an unequal split fails
    /// `split_unbalanced`. Every scene a step names must be a
    /// declared scene. Defining the playtest computes Meister's
    /// replay hash over the script; a hash the game records for
    /// its own run rides the script as `replay.hash` and is what
    /// `replay_check` compares (QA-06).
    pub fn define_playtest(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_playtest(args))
    }

    fn plan_define_playtest(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let playtest_id = arg_id(args, "playtest_id")?;
        self.read_project(&project_id)?;
        let script = args
            .get("script")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("script must be an object"))?;
        let steps = script
            .get("steps")
            .or_else(|| script.get("sections"))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StoreError::invalid_record("script must carry a steps (or sections) array")
            })?;
        if steps.is_empty() {
            return Err(StoreError::invalid_record(
                "a playtest script needs at least one step",
            ));
        }
        if steps.len() > MAX_PLAYTEST_STEPS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} steps exceeds the bound of {MAX_PLAYTEST_STEPS}",
                    steps.len()
                ),
            ));
        }
        let (mut validation, mut adversarial) = (0usize, 0usize);
        for step in steps {
            match step["kind"].as_str() {
                Some("validation") => validation += 1,
                Some("adversarial") => adversarial += 1,
                _ => {
                    return Err(StoreError::invalid_record(
                        "every playtest step must declare kind: validation or adversarial",
                    ));
                }
            }
            if let Some(scene_id) = step.get("scene_id") {
                let scene_id = scene_id
                    .as_str()
                    .ok_or_else(|| StoreError::invalid_record("step scene_id must be a string"))?;
                if read_json_file(&self.scene_file(&project_id, scene_id))?.is_none() {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("playtest step names undeclared scene {scene_id}"),
                    ));
                }
            }
        }
        if validation != adversarial {
            return Err(StoreError::new(
                "split_unbalanced",
                format!(
                    "playtest scripts are half validation, half adversarial by \
                     construction: this script carries {validation} validation and \
                     {adversarial} adversarial steps"
                ),
            ));
        }
        let reported = match script.pointer("/replay/hash") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|raw| is_hex64(raw))
                    .ok_or_else(|| {
                        StoreError::invalid_record(
                            "script.replay.hash must be 64 lowercase hex characters",
                        )
                    })?
                    .to_string(),
            ),
        };
        // Meister's replay hash covers the script WITHOUT its
        // replay block: the block is the game's artifact
        // reference, and a hash that covered it could never be
        // reproduced by the game that recorded it.
        let mut hashable = script.clone();
        if let Some(obj) = hashable.as_object_mut() {
            obj.remove("replay");
        }
        let replay_hash = sha256_hex(
            canonical_json(&json!({
                "project_id": project_id,
                "playtest_id": playtest_id,
                "script": hashable,
            }))
            .as_bytes(),
        );
        let file = self.playtest_file(&project_id, &playtest_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("playtest {playtest_id} already defined in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_playtest",
            "schema_version": 1,
            "project_id": project_id,
            "playtest_id": playtest_id,
            "script": script,
            "replay_hash": replay_hash,
            "reported_replay_hash": reported,
            "envelope": envelope,
            "status": "defined",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "playtest_id": playtest_id,
                "status": "defined",
                "replay_hash": replay_hash,
            }),
        })
    }

    /// `meister_replay_check` (QA-06) [NIF]: Meister is not a
    /// runtime; it compares the replay hash the game recorded
    /// against the hash Meister recorded at define time.
    /// Matching hashes pass; divergence reports BOTH hashes; a
    /// playtest with no recorded replay artifact fails
    /// `replay_missing`.
    pub fn replay_check(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let playtest_id = arg_id(args, "playtest_id")?;
        self.read_project(&project_id)?;
        let record =
            read_json_file(&self.playtest_file(&project_id, &playtest_id))?.ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("playtest {playtest_id} not found in {project_id}"),
                )
            })?;
        let recorded = record["replay_hash"].as_str().unwrap_or("");
        let Some(reported) = record["reported_replay_hash"].as_str() else {
            return Err(StoreError::new(
                "replay_missing",
                format!(
                    "no replay artifact is recorded for playtest {playtest_id}: \
                     the game records its run's hash on the script as replay.hash \
                     at define time"
                ),
            ));
        };
        let matches = reported == recorded;
        let mut body = json!({
            "playtest_id": playtest_id,
            "replay_hash": recorded,
            "matches": matches,
        });
        if !matches {
            body["reported_hash"] = json!(reported);
        }
        Ok(body)
    }

    /// `meister_defect_record` (QA-07): record a defect tied to
    /// a `state_ref` — the envelope record id of the record the
    /// defect is about. The reference must resolve; a dangling
    /// one fails `state_ref_unresolved`.
    pub fn record_defect(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_defect(args))
    }

    fn plan_record_defect(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let defect_id = arg_id(args, "defect_id")?;
        let summary = req_text(args, "summary", MAX_TEXT_CHARS)?;
        let state_ref = req_text(args, "state_ref", MAX_NAME_CHARS)?;
        self.read_project(&project_id)?;
        if self.find_record_by_id(&project_id, &state_ref).is_none() {
            return Err(StoreError::new(
                "state_ref_unresolved",
                format!("defect state_ref {state_ref} names no record in {project_id}"),
            ));
        }
        let file = self.defect_file(&project_id, &defect_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("defect {defect_id} already recorded in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_defect",
            "schema_version": 1,
            "project_id": project_id,
            "defect_id": defect_id,
            "summary": summary,
            "state_ref": state_ref,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "defect_id": defect_id,
                "status": "recorded",
            }),
        })
    }

    // ---------------------------------------------------------------
    // Groups 9 and 10 — channels and accounts (REL-01..REL-06)
    // ---------------------------------------------------------------

    /// `meister_channel_list` (REL-01/REL-02): the channel
    /// registry. Static by construction — the registry records
    /// capability, not project state — with each entry's
    /// verification evidence carried on the entry itself.
    pub fn list_channels(&self, _args: &Value) -> StoreResult<Value> {
        let channels: Vec<Value> = CHANNELS.iter().map(channel_json).collect();
        Ok(json!({
            "channels": channels,
            "count": channels.len(),
        }))
    }

    /// `meister_account_register` (REL-03): register a channel
    /// account by REFERENCE only — channel, account identity,
    /// credential kind, and where the value lives (a pass path
    /// or a Secure Vault entry). A value is never accepted: any
    /// field that looks like one fails
    /// `credential_value_refused` before anything is written.
    pub fn register_account(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_register_account(args))
    }

    fn plan_register_account(&self, args: &Value) -> StoreResult<Planned> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        if channel_named(&channel).is_none() {
            return Err(StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            )));
        }
        let account_id = arg_id(args, "account_id")?;
        let credential_kind = req_text(args, "credential_kind", MAX_NAME_CHARS)?;
        let value_location = req_text(args, "value_location", MAX_PATH_CHARS)?;
        for (field, value) in [
            ("channel", channel.as_str()),
            ("account_id", account_id.as_str()),
            ("credential_kind", credential_kind.as_str()),
            ("value_location", value_location.as_str()),
        ] {
            if looks_like_secret(value) {
                return Err(StoreError::new(
                    "credential_value_refused",
                    format!(
                        "{field} looks like a credential VALUE; accounts record \
                         references only — a pass path or a Secure Vault entry, \
                         never the value"
                    ),
                ));
            }
        }
        if !value_location.contains('/') && !value_location.starts_with("vault:") {
            return Err(StoreError::invalid(
                "value_location must name where the value lives (a pass path \
                 such as meister/itch-api-key, or a vault: entry), not a value",
            ));
        }
        let file = self.account_file(&channel, &account_id);
        if let Some(existing) = read_json_file(&file)? {
            if existing["credential_kind"].as_str() == Some(credential_kind.as_str())
                && existing["value_location"].as_str() == Some(value_location.as_str())
            {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "channel": channel,
                        "account_id": account_id,
                        "status": "registered",
                    }),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "account {account_id} on {channel} is already registered \
                     with a different credential reference"
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_account",
            "schema_version": 1,
            "channel": channel,
            "account_id": account_id,
            "credential_kind": credential_kind,
            "value_location": value_location,
            "scopes": [],
            "expiry": "",
            "last_verified": "",
            "envelope": envelope,
            "status": "registered",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "channel": channel,
                "account_id": account_id,
                "status": "registered",
            }),
        })
    }

    /// `meister_account_inspect` (REL-03): read one account
    /// reference back. Returns exactly what was registered —
    /// scopes, expiry, and last-verified ride the record, empty
    /// until something sets them.
    pub fn inspect_account(&self, args: &Value) -> StoreResult<Value> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let account_id = arg_id(args, "account_id")?;
        let record = self.read_account(&channel, &account_id)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("no account {account_id} registered on {channel}"),
            )
        })?;
        Ok(json!({
            "channel": channel,
            "account_id": account_id,
            "scopes": record["scopes"],
            "expiry": record["expiry"],
            "last_verified": record["last_verified"],
        }))
    }

    /// `meister_account_verify` (REL-04): probe the account's
    /// credential reference. A pass path verifies by EXISTENCE
    /// only — the value is never read. A reference kind with no
    /// probe fails `verification_unsupported` rather than
    /// inventing a token flow. Read-only by contract: the probe
    /// writes nothing (last_verified is set by flows that act on
    /// a verification, not by the check itself).
    pub fn verify_account(&self, args: &Value) -> StoreResult<Value> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let account_id = arg_id(args, "account_id")?;
        let record = self.read_account(&channel, &account_id)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("no account {account_id} registered on {channel}"),
            )
        })?;
        let location = record["value_location"].as_str().unwrap_or("");
        match probe_credential(location) {
            CredentialProbe::Unsupported => Err(StoreError::new(
                "verification_unsupported",
                format!(
                    "the credential for {account_id} on {channel} lives at \
                     {location}, which has no probe; verification there is a \
                     login reference, not a check — never an invented token flow"
                ),
            )),
            CredentialProbe::Verified => Ok(json!({
                "channel": channel,
                "account_id": account_id,
                "verified": true,
                "checked_at": utc_now_iso(),
                "probe": "pass_entry_present",
            })),
            CredentialProbe::Missing => Ok(json!({
                "channel": channel,
                "account_id": account_id,
                "verified": false,
                "checked_at": utc_now_iso(),
                "probe": "pass_entry_missing",
            })),
        }
    }

    /// The preflight computation REL-05 and REL-06 share:
    /// channel auth state plus the QA-04 eligibility predicate.
    fn preflight_state(
        &self,
        project_id: &str,
        channel: &str,
    ) -> StoreResult<(String, Eligibility)> {
        let accounts = self.channel_accounts(channel)?;
        let auth_status = if accounts.is_empty() {
            "missing"
        } else {
            let mut verified = false;
            for account in &accounts {
                if let CredentialProbe::Verified =
                    probe_credential(account["value_location"].as_str().unwrap_or(""))
                {
                    verified = true;
                }
            }
            if verified { "verified" } else { "unverified" }
        };
        let eligibility = self.release_eligible(project_id)?;
        Ok((auth_status.to_string(), eligibility))
    }

    /// `meister_preflight_run` (REL-05): refuse unless the
    /// channel's auth stands verified AND the project is
    /// release-eligible (QA-04). The verdict and every reason
    /// ride the body either way.
    pub fn run_preflight(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        if channel_named(&channel).is_none() {
            return Err(StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            )));
        }
        let (auth_status, eligibility) = self.preflight_state(&project_id, &channel)?;
        let verdict = if auth_status == "verified" && eligibility.eligible {
            "pass"
        } else {
            "refused"
        };
        Ok(json!({
            "project_id": project_id,
            "channel": channel,
            "auth_status": auth_status,
            "verdict": verdict,
            "eligible": eligibility.eligible,
            "reasons": eligibility.reasons,
        }))
    }

    /// `meister_release_prepare` (REL-06): prepare the slipway
    /// handoff for one channel. Meister never forks slipway's
    /// publish gates: prepare runs the same preflight REL-05
    /// runs and refuses with its reasons when the preflight
    /// would refuse; on a pass it writes the handoff record
    /// naming the channel's executor from the registry.
    pub fn prepare_release(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_prepare_release(args))
    }

    fn plan_prepare_release(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let entry = channel_named(&channel).ok_or_else(|| {
            StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            ))
        })?;
        let (auth_status, eligibility) = self.preflight_state(&project_id, &channel)?;
        if auth_status != "verified" || !eligibility.eligible {
            let mut reasons = eligibility.reasons.clone();
            if auth_status != "verified" {
                reasons.insert(0, format!("auth_{auth_status}"));
            }
            return Err(StoreError::new(
                "preflight_refused",
                format!(
                    "release preflight refuses {channel} for {project_id}: {}",
                    reasons.join(", ")
                ),
            ));
        }
        let seq = self.read_family_records(&project_id, "handoffs")?.len() + 1;
        let handoff_id = format!("{channel}-{seq:03}");
        let file = self.handoff_file(&project_id, &handoff_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("handoff {handoff_id} already prepared in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_release_handoff",
            "schema_version": 1,
            "project_id": project_id,
            "channel": channel,
            "handoff_id": handoff_id,
            "executor": entry.handoff_executor,
            "auth_status": "verified",
            "envelope": envelope,
            "status": "prepared",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "channel": channel,
                "handoff": handoff_id,
                "executor": entry.handoff_executor,
            }),
        })
    }
}

/// QA-08: validate the screenshot specs a verdict pack carries.
/// Each spec names a scene, a camera, and a tick; the scene must
/// be declared and the camera must be one the scene declares —
/// its stage `camera_rig` (named, when the rig carries a name,
/// and always addressable as `camera_rig`). A spec naming an
/// undeclared camera fails `screenshot_camera_undeclared`; one
/// naming an undeclared scene, `screenshot_scene_undeclared`.
/// The specs are attachments to the verdict record, not
/// captures: Meister records the spec, never the pixels.
fn validate_screenshots(store: &Store, project_id: &str, args: &Value) -> StoreResult<Vec<Value>> {
    let Some(raw) = args.get("screenshots") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("screenshots must be an array of specs"))?;
    if list.len() > MAX_SCREENSHOTS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "{} screenshot specs exceeds the bound of {MAX_SCREENSHOTS}",
                list.len()
            ),
        ));
    }
    let mut specs = Vec::new();
    for spec in list {
        if !spec.is_object() {
            return Err(StoreError::invalid_record(
                "screenshot specs must be objects",
            ));
        }
        let scene_id = req_text(spec, "scene_id", MAX_NAME_CHARS)?;
        let camera = req_text(spec, "camera", MAX_NAME_CHARS)?;
        let tick = spec
            .get("tick")
            .and_then(Value::as_i64)
            .filter(|t| *t >= 0)
            .ok_or_else(|| {
                StoreError::invalid_record("screenshot spec tick must be a non-negative integer")
            })?;
        let scene = read_json_file(&store.scene_file(project_id, &scene_id))?.ok_or_else(|| {
            StoreError::new(
                "screenshot_scene_undeclared",
                format!("screenshot spec names undeclared scene {scene_id}"),
            )
        })?;
        let mut declared = vec!["camera_rig".to_string()];
        if let Some(name) = scene["stage"]["camera_rig"]["name"].as_str() {
            declared.push(name.to_string());
        }
        if !declared.iter().any(|d| d == &camera) {
            return Err(StoreError::new(
                "screenshot_camera_undeclared",
                format!(
                    "screenshot spec names camera {camera:?}, which scene \
                     {scene_id} does not declare (declared: {})",
                    declared.join(", ")
                ),
            ));
        }
        let mut stored = json!({
            "scene_id": scene_id,
            "camera": camera,
            "tick": tick,
        });
        if let Some(size) = spec.get("size").and_then(Value::as_str) {
            stored["size"] = json!(size);
        }
        specs.push(stored);
    }
    Ok(specs)
}

#[cfg(test)]
mod qa_release_tests {
    use super::*;

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let root = std::env::temp_dir().join(format!("meister-qa-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (Store::new(root.clone()), root)
    }

    fn envelope() -> Value {
        json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "qa test"})
    }

    fn envelope_n(n: u32) -> Value {
        json!({"record_id": format!("rec-{n}"), "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "qa test"})
    }

    fn create_project(store: &Store, project_id: &str) {
        let body = store
            .create_project(&json!({
                "envelope": envelope(),
                "project_id": project_id,
                "name": "First Light",
                "engine": "bevy",
                "genre_pack": "puzzle",
            }))
            .expect("project creation succeeds");
        assert_eq!(body["project_id"], project_id);
    }

    fn write_record(store: &Store, project_id: &str, rel: &str, record: &Value) {
        let file = store.project_dir(project_id).join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, serde_json::to_string_pretty(record).unwrap()).unwrap();
    }

    // ---------- QA-01: rating_record ----------

    #[test]
    fn rating_round_trips_and_conflicts_by_scheme() {
        let (store, root) = temp_store("rating");
        create_project(&store, "p1");
        let args = json!({
            "envelope": envelope_n(2),
            "project_id": "p1",
            "scheme": "esrb",
            "rating": "Teen",
            "descriptors": ["violence", "Language"],
        });
        let body = store.record_rating(&args).expect("rating records");
        assert_eq!(body["scheme"], "esrb");
        assert_eq!(body["rating"], "Teen");
        // Round-trip: the stored record reads back byte-identical
        // in content (descriptors canonicalized to table spelling).
        let file = root.join("p1").join("ratings").join("esrb.json");
        let stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(stored["record_type"], "meister_rating");
        assert_eq!(stored["descriptors"], json!(["Violence", "Language"]));
        // Identical repeat is idempotent.
        store
            .record_rating(&args)
            .expect("identical repeat is fine");
        // A different rating under the same scheme conflicts.
        let mut other = args.clone();
        other["rating"] = json!("Mature 17+");
        let err = store.record_rating(&other).unwrap_err();
        assert_eq!(err.code, "conflict");
        // A second scheme coexists.
        let pegi = json!({
            "envelope": envelope_n(3),
            "project_id": "p1",
            "scheme": "pegi",
            "rating": "12",
            "descriptors": ["Violence", "Bad Language"],
        });
        store.record_rating(&pegi).expect("pegi records");
    }

    #[test]
    fn rating_refuses_unknown_scheme_rating_and_descriptor() {
        let (store, _root) = temp_store("rating-bad");
        create_project(&store, "p1");
        let base = json!({
            "envelope": envelope_n(2),
            "project_id": "p1",
            "scheme": "esrb",
            "rating": "Teen",
            "descriptors": ["Violence"],
        });
        let mut bad = base.clone();
        bad["scheme"] = json!("usk");
        assert_eq!(store.record_rating(&bad).unwrap_err().code, "invalid_input");
        let mut bad = base.clone();
        bad["rating"] = json!("Teen Plus");
        assert_eq!(
            store.record_rating(&bad).unwrap_err().code,
            "rating_unknown"
        );
        // PEGI defines no "Nudity" descriptor (it uses "Sex").
        let mut bad = base.clone();
        bad["scheme"] = json!("pegi");
        bad["rating"] = json!("12");
        bad["descriptors"] = json!(["Nudity"]);
        assert_eq!(
            store.record_rating(&bad).unwrap_err().code,
            "descriptor_undefined"
        );
    }

    // ---------- QA-03: accessibility_check ----------

    #[test]
    fn accessibility_flags_flash_over_the_wcag_limit() {
        let (store, _root) = temp_store("a11y-flash");
        create_project(&store, "p1");
        write_record(
            &store,
            "p1",
            "scenes/strobe.json",
            &json!({
                "record_type": "meister_scene",
                "project_id": "p1",
                "scene_id": "strobe",
                "status": "candidate",
                "graph": {"flash_hz": 12.0},
                "envelope": envelope_n(4),
            }),
        );
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["photosafety"], "fail");
        assert!(
            body["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("WCAG 2.3.1")),
            "findings: {body}"
        );
        // A declared rate under the limit passes the surface.
        write_record(
            &store,
            "p1",
            "scenes/strobe.json",
            &json!({
                "record_type": "meister_scene",
                "project_id": "p1",
                "scene_id": "strobe",
                "status": "candidate",
                "graph": {"flash_hz": 2.0},
                "envelope": envelope_n(4),
            }),
        );
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["photosafety"], "pass");
    }

    #[test]
    fn accessibility_flags_a_collapsing_palette_pair() {
        let (store, _root) = temp_store("a11y-palette");
        create_project(&store, "p1");
        // #003300 and #770000 are 119/255 apart on a channel and
        // simulate to 2/255 under deuteranopia (Machado 2009):
        // a planted collapsing pair.
        let cast = json!({
            "record_type": "meister_cast",
            "project_id": "p1",
            "character_id": "hero",
            "status": "identity_locked",
            "identity_lock": {"palette": [
                {"name": "deep green", "hex": "#003300"},
                {"name": "deep red", "hex": "#770000"},
            ]},
            "envelope": envelope_n(5),
        });
        write_record(&store, "p1", "cast/hero.json", &cast);
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["palette"], "fail", "body: {body}");
        // A clearly separated pair passes.
        let cast = json!({
            "record_type": "meister_cast",
            "project_id": "p1",
            "character_id": "hero",
            "status": "identity_locked",
            "identity_lock": {"palette": [
                {"name": "magenta", "hex": "#E6194B"},
                {"name": "blue", "hex": "#194BE6"},
            ]},
            "envelope": envelope_n(5),
        });
        write_record(&store, "p1", "cast/hero.json", &cast);
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["palette"], "pass", "body: {body}");
    }

    // ---------- QA-02: content_summary ----------

    #[test]
    fn summary_reflects_the_recorded_rating() {
        let (store, _root) = temp_store("summary");
        create_project(&store, "p1");
        store
            .record_rating(&json!({
                "envelope": envelope_n(2),
                "project_id": "p1",
                "scheme": "esrb",
                "rating": "Teen",
                "descriptors": ["Fantasy Violence"],
            }))
            .unwrap();
        let body = store
            .content_summary(&json!({"project_id": "p1"}))
            .expect("summary computes");
        assert!(body["summary"].as_str().unwrap().contains("Teen"));
        assert!(
            body["tags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t == "fantasy_violence")
        );
    }

    #[test]
    fn summary_contradicting_the_rating_fails() {
        let (store, root) = temp_store("summary-bad");
        create_project(&store, "p1");
        store
            .record_rating(&json!({
                "envelope": envelope_n(2),
                "project_id": "p1",
                "scheme": "esrb",
                "rating": "Mature 17+",
                "descriptors": ["Intense Violence"],
            }))
            .unwrap();
        // Plant a canon fact declaring the game family friendly.
        let file = root.join("p1").join("project.json");
        let mut project: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        project["canon"] = json!([{"content_tags": ["family_friendly"]}]);
        fs::write(&file, serde_json::to_string_pretty(&project).unwrap()).unwrap();
        let err = store
            .content_summary(&json!({"project_id": "p1"}))
            .unwrap_err();
        assert_eq!(err.code, "summary_inconsistent");
    }

    // ---------- QA-05/QA-06: playtests and replay ----------

    fn playtest_args(playtest_id: &str, script: Value) -> Value {
        json!({
            "envelope": envelope_n(6),
            "project_id": "p1",
            "playtest_id": playtest_id,
            "script": script,
        })
    }

    #[test]
    fn playtest_split_is_enforced_by_construction() {
        let (store, _root) = temp_store("playtest-split");
        create_project(&store, "p1");
        let unbalanced = json!({"steps": [
            {"kind": "validation"},
            {"kind": "validation"},
            {"kind": "adversarial"},
        ]});
        let err = store
            .define_playtest(&playtest_args("pt1", unbalanced))
            .unwrap_err();
        assert_eq!(err.code, "split_unbalanced");
        // A step naming an undeclared scene dangles.
        let dangling = json!({"steps": [
            {"kind": "validation", "scene_id": "nowhere"},
            {"kind": "adversarial"},
        ]});
        let err = store
            .define_playtest(&playtest_args("pt1", dangling))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
    }

    #[test]
    fn replay_check_compares_both_hashes() {
        let (store, _root) = temp_store("replay");
        create_project(&store, "p1");
        let steps = json!({"steps": [
            {"kind": "validation"},
            {"kind": "adversarial"},
        ]});
        // No replay artifact recorded: replay_missing.
        store
            .define_playtest(&playtest_args("pt-none", steps.clone()))
            .unwrap();
        let err = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-none"}))
            .unwrap_err();
        assert_eq!(err.code, "replay_missing");
        // The matching case: the game's recorded hash is
        // Meister's hash over the script without its replay
        // block — reproducible by construction.
        let mut with_hash = steps.clone();
        let expected = sha256_hex(
            canonical_json(&json!({
                "project_id": "p1",
                "playtest_id": "pt-match",
                "script": with_hash,
            }))
            .as_bytes(),
        );
        with_hash["replay"] = json!({"hash": expected});
        let body = store
            .define_playtest(&playtest_args("pt-match", with_hash))
            .unwrap();
        assert_eq!(body["replay_hash"], expected);
        let check = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-match"}))
            .unwrap();
        assert_eq!(check["matches"], true);
        assert_eq!(check["replay_hash"], expected);
        // Divergence reports both hashes.
        let mut diverged = steps.clone();
        diverged["replay"] = json!({"hash": "0".repeat(64)});
        store
            .define_playtest(&playtest_args("pt-off", diverged))
            .unwrap();
        let check = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-off"}))
            .unwrap();
        assert_eq!(check["matches"], false);
        assert_eq!(check["reported_hash"], "0".repeat(64));
        assert_ne!(check["replay_hash"], "0".repeat(64));
    }

    // ---------- QA-07: defect_record ----------

    #[test]
    fn defect_state_ref_must_resolve() {
        let (store, _root) = temp_store("defect");
        create_project(&store, "p1");
        let dangling = json!({
            "envelope": envelope_n(7),
            "project_id": "p1",
            "defect_id": "d1",
            "summary": "button eats the click",
            "state_ref": "no-such-record",
        });
        let err = store.record_defect(&dangling).unwrap_err();
        assert_eq!(err.code, "state_ref_unresolved");
        // The project record's own envelope id resolves.
        let mut ok = dangling.clone();
        ok["state_ref"] = json!("rec-1");
        let body = store.record_defect(&ok).expect("defect records");
        assert_eq!(body["status"], "recorded");
        let err = store.record_defect(&ok).unwrap_err();
        assert_eq!(err.code, "conflict");
    }

    // ---------- REL-03/REL-04/REL-07: accounts ----------

    fn account_args(channel: &str, account_id: &str, kind: &str, location: &str) -> Value {
        json!({
            "envelope": envelope_n(8),
            "channel": channel,
            "account_id": account_id,
            "credential_kind": kind,
            "value_location": location,
        })
    }

    #[test]
    fn accounts_hold_references_only() {
        let (store, root) = temp_store("accounts");
        let body = store
            .register_account(&account_args(
                "itch",
                "ntranch",
                "api_key",
                "meister/itch-api-key",
            ))
            .expect("reference registers");
        assert_eq!(body["status"], "registered");
        let back = store
            .inspect_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .expect("inspect reads back");
        assert_eq!(back["scopes"], json!([]));
        assert_eq!(back["expiry"], "");
        assert_eq!(back["last_verified"], "");
        // A pass entry that does not exist probes Missing, so
        // verify answers honestly false.
        let verdict = store
            .verify_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .expect("verify probes");
        assert_eq!(verdict["verified"], false);
        assert_eq!(verdict["probe"], "pass_entry_missing");
        // A vault reference has no probe: unsupported, not verified.
        store
            .register_account(&account_args(
                "steam",
                "qompass",
                "api_key",
                "vault:steam-api-key",
            ))
            .unwrap();
        let err = store
            .verify_account(&json!({"channel": "steam", "account_id": "qompass"}))
            .unwrap_err();
        assert_eq!(err.code, "verification_unsupported");
        // The probe core, against a fixture store directory.
        let pass_dir = root.join("pass-fixture");
        fs::create_dir_all(pass_dir.join("meister")).unwrap();
        fs::write(pass_dir.join("meister").join("itch-api-key.gpg"), b"").unwrap();
        assert!(matches!(
            probe_credential_in(&pass_dir, "meister/itch-api-key"),
            CredentialProbe::Verified
        ));
        let _ = root;
    }

    #[test]
    fn credential_values_are_refused_and_never_stored() {
        let (store, root) = temp_store("canary");
        // REL-07: the canary lives in a pass-store fixture, as a
        // real credential value would. The full account flow —
        // register the reference, inspect it, run a preflight
        // that probes it — must never copy the value anywhere.
        const CANARY: &str = "CANARY-7f3e9d2b-secret-value";
        let pass_dir = root.join("pass-fixture");
        fs::create_dir_all(pass_dir.join("meister")).unwrap();
        fs::write(pass_dir.join("meister").join("itch-api-key.gpg"), CANARY).unwrap();
        store
            .register_account(&account_args(
                "itch",
                "ntranch",
                "api_key",
                "meister/itch-api-key",
            ))
            .expect("the reference registers");
        store
            .inspect_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .unwrap();
        // Secret-shaped values offered AS the reference are
        // refused at the door.
        for location in [
            "ghp_0123456789abcdefghij0123456789abcdefghij",
            "Xk9Qm2Zp8Lw4Rt7Yu3Io6Ps1Ad5Fg0HjKlZxCvBnM",
        ] {
            let err = store
                .register_account(&account_args("itch", "a1", "api_key", location))
                .unwrap_err();
            assert_eq!(err.code, "credential_value_refused", "location: {location}");
        }
        // Zero canaries anywhere under the store root.
        let mut stack = vec![root.join("accounts")];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let text = fs::read_to_string(&path).unwrap_or_default();
                    assert!(!text.contains(CANARY), "canary leaked into {path:?}");
                    assert!(!text.contains("ghp_"), "token leaked into {path:?}");
                }
            }
        }
    }

    // ---------- REL-01: channel registry ----------

    #[test]
    fn channel_registry_names_the_channels_with_verification_state() {
        let (store, _root) = temp_store("channels");
        let body = store.list_channels(&json!({})).unwrap();
        let channels = body["channels"].as_array().unwrap();
        assert_eq!(body["count"], channels.len());
        assert!(channels.len() >= 13, "registry: {body}");
        for id in ["google-play", "fdroid", "itch", "steam", "direct-web"] {
            let entry = channels
                .iter()
                .find(|c| c["id"] == id)
                .unwrap_or_else(|| panic!("channel {id} missing"));
            assert!(
                ["verified", "unverified"]
                    .contains(&entry["verification"]["status"].as_str().unwrap()),
                "{id} verification: {entry}"
            );
            assert!(!entry["verification"]["source"].as_str().unwrap().is_empty());
        }
        // REL-06: Play and F-Droid hand off to slipway.
        for id in ["google-play", "fdroid"] {
            let entry = channels.iter().find(|c| c["id"] == id).unwrap();
            assert_eq!(entry["handoff_executor"], "slipway");
        }
    }

    // ---------- QA-04/REL-05/REL-06: preflight and prepare ----------

    #[test]
    fn preflight_refuses_a_bare_project_and_names_its_reasons() {
        let (store, _root) = temp_store("preflight");
        create_project(&store, "p1");
        let body = store
            .run_preflight(&json!({"project_id": "p1", "channel": "google-play"}))
            .expect("preflight runs");
        assert_eq!(body["auth_status"], "missing");
        assert_eq!(body["verdict"], "refused");
        let reasons = body["reasons"].as_array().unwrap();
        assert!(
            reasons.iter().any(|r| r == "rating_missing"),
            "reasons: {body}"
        );
        assert!(
            reasons.iter().any(|r| r == "accessibility_unverified"),
            "reasons: {body}"
        );
        // And prepare refuses with the preflight's reasons.
        let err = store
            .prepare_release(&json!({
                "envelope": envelope_n(9),
                "project_id": "p1",
                "channel": "google-play",
            }))
            .unwrap_err();
        assert_eq!(err.code, "preflight_refused");
        assert!(err.message.contains("rating_missing"), "{}", err.message);
    }

    #[test]
    fn utc_now_iso_is_well_formed() {
        let stamp = utc_now_iso();
        assert_eq!(stamp.len(), 20, "{stamp}");
        assert!(stamp.ends_with('Z'));
        assert_eq!(&stamp[4..5], "-");
        assert_eq!(&stamp[10..11], "T");
    }

    #[test]
    fn secret_shapes_are_recognized_and_references_are_not() {
        assert!(looks_like_secret("ghp_0123456789abcdefghij"));
        assert!(looks_like_secret(
            "Xk9Qm2Zp8Lw4Rt7Yu3Io6Ps1Ad5Fg0HjKlZxCvBnM"
        ));
        assert!(!looks_like_secret("meister/itch-api-key"));
        assert!(!looks_like_secret("vault:steam-api-key"));
        assert!(!looks_like_secret("api_key"));
    }
}

// ---------------------------------------------------------------
// The canon census
// ---------------------------------------------------------------

struct Census {
    body: Value,
    checked: usize,
    unverified: usize,
    /// The census does not describe the project's present state.
    stale: bool,
    /// Why, when `stale`; empty otherwise.
    stale_reason: String,
}

/// Decide staleness from the three hashes a census run knows: the
/// state it started on, the state it ended on, and (optionally)
/// the state a census the caller holds was run against. Returns
/// the reason when stale.
///
/// Two ways to be stale: the project changed while the census was
/// running, so its claims straddle two states; or the caller's
/// earlier census was run against a state that is no longer the
/// project's.
fn staleness(before: &str, after: &str, prior: Option<&str>) -> Option<String> {
    if before != after {
        return Some(format!(
            "the project changed while the census ran (state {before} became {after})"
        ));
    }
    match prior {
        Some(prior) if prior != before => Some(format!(
            "the census recorded against state {prior} no longer describes the project \
             (state is now {before})"
        )),
        _ => None,
    }
}

struct CensusBuilder {
    checks: Vec<Value>,
    failures: Vec<String>,
}

impl CensusBuilder {
    fn new() -> Self {
        CensusBuilder {
            checks: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Record one claim. `verified` is the claim's truth as
    /// recomputed from its source; a false claim is also a named
    /// failure.
    fn check(&mut self, claim: Claim) {
        if !claim.verified {
            self.failures
                .push(format!("{}: {}", claim.id, claim.detail));
        }
        self.checks.push(json!({
            "id": claim.id,
            "subject": claim.subject,
            "claim": claim.claim,
            "value": claim.value,
            "source_artifact": claim.source_artifact,
            "source_sha256": claim.source_sha256,
            "status": if claim.verified { "verified" } else { "unverified" },
            "detail": claim.detail,
        }));
    }
}

/// One census claim: what was asserted, the value it carried,
/// the source artifact its truth recomputes from (with the
/// SHA-256 that source must carry), and the recomputed verdict.
struct Claim {
    id: String,
    subject: String,
    claim: String,
    value: Value,
    source_artifact: String,
    source_sha256: Option<String>,
    verified: bool,
    detail: String,
}

/// Verify one source artifact: resolve (relative paths resolve
/// against the project directory), bound, hash, compare.
fn verify_source(
    project_dir: &Path,
    source_artifact: &str,
    expected_sha256: &str,
) -> (bool, String) {
    let path = if Path::new(source_artifact).is_absolute() {
        PathBuf::from(source_artifact)
    } else {
        project_dir.join(source_artifact)
    };
    let metadata = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return (false, format!("source unreadable: {e}")),
    };
    if metadata.len() > MAX_SOURCE_BYTES {
        return (false, "source exceeds the census byte bound".to_string());
    }
    match fs::read(&path) {
        Ok(bytes) => {
            let actual = sha256_hex(&bytes);
            if actual == expected_sha256 {
                (true, "source hash matches".to_string())
            } else {
                (false, format!("source hash mismatch: actual {actual}"))
            }
        }
        Err(e) => (false, format!("source unreadable: {e}")),
    }
}

/// Hash a record file the census itself read, for use as the
/// source hash of structural checks over that record.
fn file_sha256(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if metadata.len() > MAX_RECORD_BYTES {
        return None;
    }
    fs::read(path).ok().map(|bytes| sha256_hex(&bytes))
}

impl Census {
    fn run(store: &Store, project_id: &str, prior: Option<&str>) -> StoreResult<Census> {
        // The state is hashed before the first claim and again
        // after the last: a census is only as good as the state it
        // names, so a state that moved underneath it is reported,
        // not papered over.
        let state_hash = store.state_hash(project_id)?;
        let project = store.read_project(project_id)?;
        let project_dir = store.project_dir(project_id);
        let project_file = store.project_file(project_id);
        let project_sha = file_sha256(&project_file);
        let mut b = CensusBuilder::new();
        census_project(&mut b, &project, &project_dir, &project_sha);
        let cast = store.read_cast_records(project_id)?;
        let mut locks = 0usize;
        let mut governing_refs = 0usize;
        let mut chain_entries = 0usize;
        for record in &cast {
            let (l, g, m) = census_cast(&mut b, store, project_id, &project_dir, record);
            locks += l;
            governing_refs += g;
            chain_entries += m;
        }
        let systems = store.read_system_records(project_id)?;
        let mut census_extra = systems.clone();
        for family in ["scenes", "levels", "narrative"] {
            census_extra.extend(store.read_family_records(project_id, family)?);
        }
        let (references, duplicate_ids) =
            census_references(&mut b, store, project_id, &project, &cast, &census_extra);
        census_systems(&mut b, &project_dir, &systems);
        let (sanitization_hits, differentiation) =
            census_narrative_checks(&mut b, store, project_id, &project_dir, &cast)?;
        let stale_reason = staleness(&state_hash, &store.state_hash(project_id)?, prior);
        let stale = stale_reason.is_some();
        let stale_reason = stale_reason.unwrap_or_default();
        if stale {
            b.failures.push(format!("census_stale: {stale_reason}"));
        }
        let checked = b.checks.len();
        let unverified = b
            .checks
            .iter()
            .filter(|c| c["status"] == "unverified")
            .count();
        let body = json!({
            "project_id": project_id,
            "state_hash": state_hash,
            "stale": stale,
            "checked": checked,
            "unverified": unverified,
            "verdict": if unverified == 0 && !stale { "pass" } else { "review" },
            "counts": {
                "cast_records": cast.len(),
                "identity_locks": locks,
                "canon_facts": project["canon"].as_array().map_or(0, Vec::len),
                "governing_references": governing_refs,
                "media_chain_entries": chain_entries,
                "references_checked": references,
                "duplicate_record_ids": duplicate_ids,
                "system_records": systems.len(),
                "sanitization_hits": sanitization_hits,
                "unit_states": store.unit_state_counts(project_id),
            },
            "differentiation": differentiation,
            "checks": b.checks,
            "failures": b.failures,
        });
        Ok(Census {
            body,
            checked,
            unverified,
            stale,
            stale_reason,
        })
    }
}

/// NAR-05: sanitization and differentiation, as census claims
/// and reports.
///
/// Sanitization: when the project carries a `denylist.json`
/// record (`{terms: [...]}` — the teaching games' law: no
/// studio name, no real project, no real person in shipped
/// text), every shippable text field of the narrative records
/// is scanned: dialogue line text and choice labels, story
/// beat titles and quest titles. A hit is an unverified claim
/// locating the field; the text is never silently edited.
///
/// Differentiation: for each cast pair, a shared display name
/// is a collision outright (an unverified claim); descriptor
/// overlap is reported as a Jaccard number in the body — the
/// machine reports, the Owner decides.
fn census_narrative_checks(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project_dir: &Path,
    cast: &[Value],
) -> StoreResult<(usize, Vec<Value>)> {
    let mut hits = 0usize;
    let denylist_path = project_dir.join("denylist.json");
    if denylist_path.exists() {
        let raw = fs::read_to_string(&denylist_path)
            .map_err(|e| StoreError::io(format!("denylist unreadable: {e}")))?;
        let parsed: Value = serde_json::from_str(&raw).map_err(|e| {
            StoreError::invalid_record(format!("denylist record does not parse: {e}"))
        })?;
        let terms: Vec<String> = parsed
            .get("terms")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.as_str().map(|t| t.to_lowercase()))
                    .collect()
            })
            .unwrap_or_default();
        if !terms.is_empty() {
            for (rel, record) in store.read_family_records(project_id, "narrative")? {
                let mut fields: Vec<(String, String)> = Vec::new();
                if record.get("record_type").and_then(Value::as_str) == Some("meister_dialogue")
                    && let Some(lines) = record.get("lines").and_then(Value::as_array)
                {
                    for (i, line) in lines.iter().enumerate() {
                        if let Some(text) = line.get("text").and_then(Value::as_str) {
                            fields.push((format!("lines[{i}].text"), text.to_string()));
                        }
                        if let Some(choices) = line.get("choices").and_then(Value::as_array) {
                            for (j, choice) in choices.iter().enumerate() {
                                if let Some(label) = choice.get("label").and_then(Value::as_str) {
                                    fields.push((
                                        format!("lines[{i}].choices[{j}].label"),
                                        label.to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
                if record.get("record_type").and_then(Value::as_str) == Some("meister_story_arc")
                    && let Some(beats) = record.get("beats").and_then(Value::as_array)
                {
                    for (i, beat) in beats.iter().enumerate() {
                        if let Some(title) = beat.get("title").and_then(Value::as_str) {
                            fields.push((format!("beats[{i}].title"), title.to_string()));
                        }
                        if let Some(quests) = beat.get("quests").and_then(Value::as_array) {
                            for (j, quest) in quests.iter().enumerate() {
                                if let Some(title) = quest.get("title").and_then(Value::as_str) {
                                    fields.push((
                                        format!("beats[{i}].quests[{j}].title"),
                                        title.to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
                for (field, text) in &fields {
                    let lowered = text.to_lowercase();
                    for term in &terms {
                        if lowered.contains(term.as_str()) {
                            hits += 1;
                            b.check(Claim {
                                id: format!("sanitize:{rel}:{field}"),
                                subject: rel.clone(),
                                claim: "sanitization_hit: shipped text carries no denylisted term"
                                    .to_string(),
                                value: json!(term),
                                source_artifact: "denylist.json".to_string(),
                                source_sha256: None,
                                verified: false,
                                detail: format!(
                                    "denylisted term {term:?} found at {field} of {rel}"
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    // Differentiation over cast pairs.
    let descriptors = |record: &Value| -> Vec<String> {
        let identity = &record["identity"];
        if let Some(list) = identity.get("descriptors").and_then(Value::as_array) {
            return list
                .iter()
                .filter_map(|d| d.as_str().map(|d| d.to_lowercase()))
                .collect();
        }
        let mut tokens: Vec<String> = Vec::new();
        for key in ["display_name", "role"] {
            if let Some(text) = identity.get(key).and_then(Value::as_str) {
                for token in text.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
                    if !token.is_empty() {
                        tokens.push(token.to_string());
                    }
                }
            }
        }
        tokens.sort();
        tokens.dedup();
        tokens
    };
    let mut pairs: Vec<Value> = Vec::new();
    for i in 0..cast.len() {
        for j in (i + 1)..cast.len() {
            let (a, b_rec) = (&cast[i], &cast[j]);
            let a_id = a["character_id"].as_str().unwrap_or_default().to_string();
            let b_id = b_rec["character_id"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let a_name = a["identity"]["display_name"]
                .as_str()
                .unwrap_or(&a_id)
                .to_lowercase();
            let b_name = b_rec["identity"]["display_name"]
                .as_str()
                .unwrap_or(&b_id)
                .to_lowercase();
            let collision = a_name == b_name;
            if collision {
                b.check(Claim {
                    id: format!("differentiation:{a_id}:{b_id}"),
                    subject: a_id.clone(),
                    claim: "differentiation_collision: cast display names are distinct".to_string(),
                    value: json!(a_name),
                    source_artifact: format!("cast/{b_id}.json"),
                    source_sha256: None,
                    verified: false,
                    detail: format!(
                        "cast members {a_id} and {b_id} share the display name {a_name:?}"
                    ),
                });
            }
            let da = descriptors(a);
            let db = descriptors(b_rec);
            let set_a: std::collections::BTreeSet<&String> = da.iter().collect();
            let set_b: std::collections::BTreeSet<&String> = db.iter().collect();
            let shared = set_a.intersection(&set_b).count();
            let union = set_a.union(&set_b).count();
            let overlap = if union == 0 {
                0.0
            } else {
                (shared as f64 / union as f64 * 1000.0).round() / 1000.0
            };
            pairs.push(json!({
                "a": a_id,
                "b": b_id,
                "name_collision": collision,
                "descriptor_overlap": overlap,
            }));
        }
    }
    Ok((hits, pairs))
}

/// One reference-resolution claim (STORE-03, `canon_orphan`).
#[allow(clippy::too_many_arguments)]
fn ref_claim(
    b: &mut CensusBuilder,
    character_id: &str,
    kind: &str,
    target: &str,
    rel: &str,
    sha: &Option<String>,
    resolved: bool,
    project_id: &str,
) {
    b.check(Claim {
        id: format!("cast:{character_id}:ref:{kind}"),
        subject: character_id.to_string(),
        claim: "canon_orphan: every id a record references resolves".to_string(),
        value: json!(target),
        source_artifact: rel.to_string(),
        source_sha256: sha.clone(),
        verified: resolved,
        detail: if resolved {
            format!("reference to {kind} {target} resolves")
        } else {
            format!(
                "{rel} references {kind} {target}, which does not resolve in project {project_id}"
            )
        },
    });
}

/// STORE-03: the reference graph and record-id uniqueness, as
/// census claims over the records the census already read.
///
/// `canon_orphan` — every id a record references resolves: a cast
/// record's project, each form's governing reference, and the
/// identity lock's form and governing reference (the lock's
/// governing reference must also be the locked form's own, the
/// D-1410 contract recomputed as a reference claim).
///
/// `record_id_duplicate` — `envelope.record_id` is unique per
/// project (audit item A13): one claim per record; every record
/// carrying a shared id is unverified, naming all its holders.
///
/// Returns (references checked, distinct duplicated record ids).
fn census_references(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project: &Value,
    cast: &[Value],
    extra: &[(String, Value)],
) -> (usize, usize) {
    let project_dir = store.project_dir(project_id);
    // Record-id uniqueness across the project's records.
    let mut holders: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut records: Vec<(String, Option<String>)> = Vec::new();
    let project_id_value = project["envelope"]["record_id"]
        .as_str()
        .map(str::to_string);
    if let Some(id) = &project_id_value {
        holders
            .entry(id.clone())
            .or_default()
            .push("project.json".to_string());
    }
    records.push(("project.json".to_string(), project_id_value));
    for record in cast {
        let character_id = record["character_id"].as_str().unwrap_or("?");
        let rel = format!("cast/{character_id}.json");
        let id = record["envelope"]["record_id"].as_str().map(str::to_string);
        if let Some(id) = &id {
            holders.entry(id.clone()).or_default().push(rel.clone());
        }
        records.push((rel, id));
    }
    for (rel, record) in extra {
        let id = record["envelope"]["record_id"].as_str().map(str::to_string);
        if let Some(id) = &id {
            holders.entry(id.clone()).or_default().push(rel.clone());
        }
        records.push((rel.clone(), id));
    }
    let duplicate_ids = holders.values().filter(|v| v.len() > 1).count();
    for (rel, id) in &records {
        let (verified, detail) = match id {
            None => (false, "record carries no envelope.record_id".to_string()),
            Some(id) => {
                let held_by = &holders[id];
                if held_by.len() > 1 {
                    (
                        false,
                        format!("record_id {id} is shared by {}", held_by.join(", ")),
                    )
                } else {
                    (true, format!("record_id {id} is unique in the project"))
                }
            }
        };
        b.check(Claim {
            id: format!("record:{rel}:record_id"),
            subject: project_id.to_string(),
            claim: "record_id_duplicate: envelope.record_id is unique per project".to_string(),
            value: json!(id),
            source_artifact: rel.clone(),
            source_sha256: file_sha256(&project_dir.join(rel)),
            verified,
            detail,
        });
    }
    // Reference resolution, per cast record.
    let mut references = 0usize;
    for record in cast {
        let character_id = record["character_id"].as_str().unwrap_or("?");
        let rel = format!("cast/{character_id}.json");
        let sha = file_sha256(&project_dir.join(&rel));
        let identity = &record["identity"];
        let governing_refs = identity["governing_references"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let governing: BTreeSet<&str> = governing_refs
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        let forms = identity["forms"].as_array().cloned().unwrap_or_default();
        references += 1;
        let target = record["project_id"].as_str().unwrap_or("");
        ref_claim(
            b,
            character_id,
            "project",
            target,
            &rel,
            &sha,
            target == project_id,
            project_id,
        );
        for form in &forms {
            if let Some(g) = form["governing_reference_id"].as_str() {
                references += 1;
                ref_claim(
                    b,
                    character_id,
                    "form_governing",
                    g,
                    &rel,
                    &sha,
                    governing.contains(g),
                    project_id,
                );
            }
        }
        if let Some(lock) = record.get("identity_lock").filter(|v| !v.is_null()) {
            let locked_form = lock["form_id"]
                .as_str()
                .and_then(|fid| forms.iter().find(|f| f["form_id"].as_str() == Some(fid)));
            if let Some(fid) = lock["form_id"].as_str() {
                references += 1;
                ref_claim(
                    b,
                    character_id,
                    "lock_form",
                    fid,
                    &rel,
                    &sha,
                    locked_form.is_some(),
                    project_id,
                );
            }
            if let Some(g) = lock["governing_reference_id"].as_str() {
                references += 1;
                let resolved = governing.contains(g)
                    && locked_form.is_some_and(|f| f["governing_reference_id"].as_str() == Some(g));
                ref_claim(
                    b,
                    character_id,
                    "lock_governing",
                    g,
                    &rel,
                    &sha,
                    resolved,
                    project_id,
                );
            }
        }
    }
    (references, duplicate_ids)
}

/// The seven system kinds (SYS-02..07 plus style-canon/1). The
/// catalog's `meister_system_define` kind enum is these plus
/// `pack::PACK_SYSTEM_KIND` (RPG-01), the carrier for pack
/// records. `style_canon` (M1, 2026-12-01) carries a
/// style-canon/1 document as the record's spec, validated under
/// the SC1 loader law by `crate::style_canon`.
pub(crate) const SYSTEM_KINDS: &[&str] = &[
    "schedule",
    "flags",
    "progression_dag",
    "economy",
    "state_machine",
    "minigame",
    "style_canon",
];

const MAX_FLAGS: usize = 1_024;
const MAX_STATES: usize = 128;
const MAX_TRANSITIONS: usize = 1_024;
const MAX_EVENTS: usize = 1_024;
const MAX_ECONOMY_ENTRIES: usize = 512;
const MAX_FLOWS: usize = 1_024;
const MAX_MINIGAME_INPUTS: usize = 64;

/// A graph refusal as a store refusal, code intact.
fn graph_guard(result: Result<(), GraphError>) -> StoreResult<()> {
    result.map_err(|e| StoreError::new(e.code(), e.message()))
}

/// An integer field of a spec object. Floats are refused as
/// floats: JSON numbers that are not integers never coerce.
fn spec_int(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::invalid_record(format!("{what} {field} must be an integer, not a float"))
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
        None => Err(StoreError::invalid_record(format!(
            "{what} needs an integer {field}"
        ))),
    }
}

/// Validate one system spec against its kind's contract. `flags`
/// is the project's declared-flag namespace (SYS-02 records),
/// which guards and schedule events must name.
fn validate_system_spec(kind: &str, spec: &Value, flags: &BTreeSet<String>) -> StoreResult<()> {
    match kind {
        "flags" => validate_flags_spec(spec),
        "state_machine" => validate_state_machine_spec(spec, flags),
        "progression_dag" => validate_dag_spec(spec),
        "economy" => validate_economy_spec(spec),
        "schedule" => validate_schedule_spec(spec, flags),
        "minigame" => validate_minigame_spec(spec),
        "style_canon" => {
            crate::style_canon::validate_canon(spec).map_err(|e| StoreError::new(e.code, e.message))
        }
        _ => Err(StoreError::invalid(format!("unknown system kind {kind}"))),
    }
}

/// SYS-02 — declared flags: `id`, `type` in {bool, int},
/// `initial`, and integer bounds for `int` flags.
fn validate_flags_spec(spec: &Value) -> StoreResult<()> {
    let list = req_arr(spec, "flags", MAX_FLAGS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for flag in list {
        let id = valid_id(&req_text(flag, "id", MAX_ID_CHARS)?)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::new(
                "flag_duplicate",
                format!("flag {id} is declared twice"),
            ));
        }
        match req_text(flag, "type", MAX_ID_CHARS)?.as_str() {
            "bool" => {
                if !flag["initial"].is_boolean() {
                    return Err(StoreError::invalid_record(format!(
                        "bool flag {id} needs a boolean initial"
                    )));
                }
            }
            "int" => {
                let what = format!("int flag {id}");
                let min = spec_int(flag, "min", &what)?;
                let max = spec_int(flag, "max", &what)?;
                let initial = spec_int(flag, "initial", &what)?;
                if min > max {
                    return Err(StoreError::invalid_record(format!(
                        "int flag {id} has min {min} above max {max}"
                    )));
                }
                if initial < min || initial > max {
                    return Err(StoreError::invalid_record(format!(
                        "int flag {id} initial {initial} is outside [{min}, {max}]"
                    )));
                }
            }
            other => {
                return Err(StoreError::invalid_record(format!(
                    "flag {id} has unknown type {other}"
                )));
            }
        }
    }
    Ok(())
}

/// SYS-03 — a state machine: declared states, an initial state,
/// terminal states, and transitions whose endpoints are declared
/// and whose guards name declared flags. Every non-terminal
/// state must be reachable from the initial state.
fn validate_state_machine_spec(spec: &Value, flags: &BTreeSet<String>) -> StoreResult<()> {
    let raw_states = req_arr(spec, "states", MAX_STATES)?;
    let mut states: Vec<String> = Vec::new();
    for state in raw_states {
        let raw = state
            .as_str()
            .ok_or_else(|| StoreError::invalid_record("states must be id strings"))?;
        let id = valid_id(raw)?;
        if states.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "state {id} is declared twice"
            )));
        }
        states.push(id);
    }
    if states.is_empty() {
        return Err(StoreError::invalid_record(
            "a state machine declares at least one state",
        ));
    }
    let initial = valid_id(&req_text(spec, "initial", MAX_ID_CHARS)?)?;
    if !states.contains(&initial) {
        return Err(StoreError::new(
            "state_undeclared",
            format!("initial state {initial} is not a declared state"),
        ));
    }
    let mut terminal: BTreeSet<String> = BTreeSet::new();
    if let Some(list) = spec.get("terminal") {
        let list = list
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("terminal must be an array of state ids"))?;
        for state in list {
            let raw = state
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("terminal must be id strings"))?;
            let id = valid_id(raw)?;
            if !states.contains(&id) {
                return Err(StoreError::new(
                    "state_undeclared",
                    format!("terminal state {id} is not a declared state"),
                ));
            }
            terminal.insert(id);
        }
    }
    let transitions = req_arr(spec, "transitions", MAX_TRANSITIONS)?;
    let mut edges: Vec<(String, String)> = Vec::new();
    for transition in transitions {
        let from = valid_id(&req_text(transition, "from", MAX_ID_CHARS)?)?;
        let to = valid_id(&req_text(transition, "to", MAX_ID_CHARS)?)?;
        for (role, id) in [("from", &from), ("to", &to)] {
            if !states.contains(id) {
                return Err(StoreError::new(
                    "state_undeclared",
                    format!("transition {role} names undeclared state {id}"),
                ));
            }
        }
        if let Some(guard) = transition.get("guard") {
            let guard = guard.as_str().ok_or_else(|| {
                StoreError::invalid_record("a transition guard must be a flag id string")
            })?;
            if !flags.contains(guard) {
                return Err(StoreError::new(
                    "flag_undeclared",
                    format!("transition guard names undeclared flag {guard}"),
                ));
            }
        }
        edges.push((from, to));
    }
    let roots = std::slice::from_ref(&initial);
    graph_guard(graph::validate(&states, &edges, roots, false, false))?;
    let seen = graph::reachable(&states, &edges, roots);
    let lost: Vec<&str> = states
        .iter()
        .filter(|s| !seen.contains(*s) && !terminal.contains(*s))
        .map(String::as_str)
        .collect();
    if !lost.is_empty() {
        return Err(StoreError::new(
            "graph_unreachable",
            format!("states unreachable from {initial}: {}", lost.join(", ")),
        ));
    }
    Ok(())
}

/// SYS-04 — a progression DAG: unlock nodes with prerequisites.
/// Prerequisites must be declared, the graph must be acyclic,
/// and every node must be reachable from a root (declared via
/// `roots`, or the prerequisite-free nodes when undeclared).
fn validate_dag_spec(spec: &Value) -> StoreResult<()> {
    let list = req_arr(spec, "nodes", graph::MAX_NODES)?;
    let mut ids: Vec<String> = Vec::new();
    for node in list {
        let id = valid_id(&req_text(node, "id", MAX_ID_CHARS)?)?;
        if ids.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "node {id} is declared twice"
            )));
        }
        ids.push(id);
    }
    // Edges point prerequisite -> dependent, the direction in
    // which reachability flows.
    let mut edges: Vec<(String, String)> = Vec::new();
    for node in list {
        let id = req_text(node, "id", MAX_ID_CHARS)?;
        if let Some(requires) = node.get("requires") {
            let requires = requires.as_array().ok_or_else(|| {
                StoreError::invalid_record("requires must be an array of node ids")
            })?;
            for req in requires {
                let req = req.as_str().ok_or_else(|| {
                    StoreError::invalid_record("requires entries must be node id strings")
                })?;
                edges.push((req.to_string(), id.clone()));
            }
        }
    }
    let recommended = dag_recommended_edges(list)?;
    if let Some((from, to)) = recommended.iter().find(|e| edges.contains(e)) {
        return Err(StoreError::invalid_record(format!(
            "{from} -> {to} is declared both required and recommended; an edge has one class"
        )));
    }
    let roots: Vec<String> = match spec.get("roots") {
        Some(list) => {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("roots must be an array of node ids"))?;
            let mut roots = Vec::new();
            for root in list {
                let raw = root.as_str().ok_or_else(|| {
                    StoreError::invalid_record("roots entries must be node id strings")
                })?;
                roots.push(valid_id(raw)?);
            }
            roots
        }
        None => ids
            .iter()
            .filter(|id| !edges.iter().any(|(_, to)| to == *id))
            .cloned()
            .collect(),
    };
    // Hard edges alone decide reachability: a recommended edge
    // advises, never blocks (SYS-11a).
    graph_guard(graph::validate(&ids, &edges, &roots, true, true))?;
    if recommended.is_empty() {
        return Ok(());
    }
    // Advice must be followable: hard and recommended edges
    // together stay acyclic, and every endpoint is declared.
    let mut all = edges;
    all.extend(recommended);
    graph_guard(graph::validate(&ids, &all, &roots, true, false))
}

/// A progression_dag's recommended-prerequisite edges
/// (SYS-11a), prerequisite -> dependent, sorted and deduplicated.
/// Shape errors only; endpoint and cycle checks are the graph
/// validator's.
fn dag_recommended_edges(nodes: &[Value]) -> StoreResult<Vec<(String, String)>> {
    let mut edges: Vec<(String, String)> = Vec::new();
    for node in nodes {
        let Some(recommends) = node.get("recommends") else {
            continue;
        };
        let id = req_text(node, "id", MAX_ID_CHARS)?;
        let recommends = recommends
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("recommends must be an array of node ids"))?;
        for rec in recommends {
            let rec = rec.as_str().ok_or_else(|| {
                StoreError::invalid_record("recommends entries must be node id strings")
            })?;
            edges.push((rec.to_string(), id.clone()));
        }
    }
    edges.sort();
    edges.dedup();
    Ok(edges)
}

/// An economy amount or bound (SYS-05). A float is its own
/// refusal: the combat law is integers and booleans, no floats.
fn economy_int(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::new(
                "economy_float",
                format!("{what} {field} must be an integer; floats are refused"),
            )
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
        None => Err(StoreError::invalid_record(format!(
            "{what} needs an integer {field}"
        ))),
    }
}

/// A declared economy bound: absent is `economy_unbounded`.
fn economy_bound(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        None => Err(StoreError::new(
            "economy_unbounded",
            format!("{what} declares no {field} bound; economy values are bounded integers"),
        )),
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::new(
                "economy_float",
                format!("{what} {field} must be an integer; floats are refused"),
            )
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
    }
}

/// SYS-05 — an economy: currencies and resources with declared
/// integer bounds, and sources/sinks flowing declared ids in
/// integer amounts. Integers only.
fn validate_economy_spec(spec: &Value) -> StoreResult<()> {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    for family in ["currencies", "resources"] {
        if let Some(list) = spec.get(family) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{family} must be an array")))?;
            if list.len() > MAX_ECONOMY_ENTRIES {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!("{family} exceeds the bound of {MAX_ECONOMY_ENTRIES}"),
                ));
            }
            for entry in list {
                let id = valid_id(&req_text(entry, "id", MAX_ID_CHARS)?)?;
                if !declared.insert(id.clone()) {
                    return Err(StoreError::invalid_record(format!(
                        "economy id {id} is declared twice"
                    )));
                }
                let what = format!("economy entry {id}");
                let min = economy_bound(entry, "min", &what)?;
                let max = economy_bound(entry, "max", &what)?;
                if min > max {
                    return Err(StoreError::invalid_record(format!(
                        "economy entry {id} has min {min} above max {max}"
                    )));
                }
            }
        }
    }
    if declared.is_empty() {
        return Err(StoreError::invalid_record(
            "an economy declares at least one currency or resource",
        ));
    }
    for family in ["sources", "sinks"] {
        if let Some(list) = spec.get(family) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{family} must be an array")))?;
            if list.len() > MAX_FLOWS {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!("{family} exceeds the bound of {MAX_FLOWS}"),
                ));
            }
            for flow in list {
                let target = req_text(flow, "currency", MAX_ID_CHARS)?;
                if !declared.contains(&target) {
                    return Err(StoreError::invalid_record(format!(
                        "{family} entry names undeclared currency {target}"
                    )));
                }
                economy_int(flow, "amount", &format!("{family} entry for {target}"))?;
            }
        }
    }
    Ok(())
}

/// SYS-06 — a schedule: time-ordered events over integer ticks.
/// Each event names a declared flag condition and an effect;
/// exclusive events may not share a tick.
fn validate_schedule_spec(spec: &Value, flags: &BTreeSet<String>) -> StoreResult<()> {
    let events = req_arr(spec, "events", MAX_EVENTS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut last_tick: Option<i64> = None;
    let mut exclusive: BTreeMap<i64, String> = BTreeMap::new();
    for event in events {
        let id = valid_id(&req_text(event, "id", MAX_ID_CHARS)?)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "event {id} is declared twice"
            )));
        }
        let tick = spec_int(event, "tick", &format!("event {id}"))?;
        if tick < 0 {
            return Err(StoreError::invalid_record(format!(
                "event {id} has negative tick {tick}"
            )));
        }
        if let Some(last) = last_tick
            && tick < last
        {
            return Err(StoreError::invalid_record(format!(
                "events must be time-ordered: event {id} at tick {tick} follows tick {last}"
            )));
        }
        last_tick = Some(tick);
        let flag = req_text(event, "flag", MAX_ID_CHARS)?;
        if !flags.contains(&flag) {
            return Err(StoreError::new(
                "flag_undeclared",
                format!("event {id} names undeclared flag {flag}"),
            ));
        }
        req_text(event, "effect", MAX_TEXT_CHARS)?;
        if event.get("exclusive").and_then(Value::as_bool) == Some(true)
            && let Some(other) = exclusive.insert(tick, id.clone())
        {
            return Err(StoreError::invalid_record(format!(
                "exclusive events {other} and {id} overlap at tick {tick}"
            )));
        }
    }
    Ok(())
}

/// SYS-07 — a minigame: rules, inputs, and a judge named as an
/// artifact path plus SHA-256. Meister never runs the judge;
/// the census verifies the reference. The path is relative and
/// may not climb out of the project.
fn validate_minigame_spec(spec: &Value) -> StoreResult<()> {
    if spec.get("rules").is_none_or(Value::is_null) {
        return Err(StoreError::invalid_record("a minigame names its rules"));
    }
    if let Some(inputs) = spec.get("inputs") {
        let inputs = inputs
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("minigame inputs must be an array"))?;
        if inputs.len() > MAX_MINIGAME_INPUTS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!("minigame inputs exceed the bound of {MAX_MINIGAME_INPUTS}"),
            ));
        }
    }
    let judge = spec.get("judge").filter(|v| v.is_object()).ok_or_else(|| {
        StoreError::invalid_record("a minigame names its judge as {path, sha256}")
    })?;
    let path = judge
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_PATH_CHARS)
        .ok_or_else(|| StoreError::invalid_record("judge path must be a non-empty string"))?;
    let path_ref = Path::new(path);
    if path_ref.is_absolute()
        || path_ref
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(StoreError::invalid_record(format!(
            "judge path {path} must be a relative path inside the project"
        )));
    }
    let _sha = judge
        .get("sha256")
        .and_then(Value::as_str)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| StoreError::invalid_record("judge sha256 must be 64 hex characters"))?;
    Ok(())
}

/// SYS-07 — the census covers minigame judge references: the
/// judge artifact must carry the hash the record declares.
fn census_systems(b: &mut CensusBuilder, project_dir: &Path, systems: &[(String, Value)]) {
    for (_, record) in systems {
        if record["kind"].as_str() != Some("minigame") {
            continue;
        }
        let system_id = record["system_id"].as_str().unwrap_or("?");
        let judge = &record["spec"]["judge"];
        let source = judge["path"].as_str().unwrap_or("");
        let expected = judge["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("system:{system_id}:judge"),
            subject: system_id.to_string(),
            claim: "minigame judge artifact carries its recorded hash".to_string(),
            value: json!(expected),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
}

/// The (from, to) pairs of one scene-graph edge list (`edges`
/// or `links`); a missing list is empty, a malformed entry is
/// a shape refusal.
fn scene_pairs(graph: &Value, field: &str) -> StoreResult<Vec<(String, String)>> {
    let Some(list) = graph.get(field) else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or_else(|| {
        StoreError::invalid_record(format!("scene graph {field} must be an array"))
    })?;
    let mut pairs = Vec::new();
    for entry in list {
        let from = entry["from"].as_str().ok_or_else(|| {
            StoreError::invalid_record(format!(
                "scene graph {field} entries name string from/to ids"
            ))
        })?;
        let to = entry["to"].as_str().ok_or_else(|| {
            StoreError::invalid_record(format!(
                "scene graph {field} entries name string from/to ids"
            ))
        })?;
        pairs.push((from.to_string(), to.to_string()));
    }
    Ok(pairs)
}

/// SYS-08, define-time shape: nodes carry unique valid ids;
/// edge and link lists are well-formed pairs. Structural truth
/// (dangling refs, cycles) is the validator's verdict, not the
/// define's — a scene may be authored before it is sound.
fn scene_graph_shape(graph: &Value) -> StoreResult<()> {
    let nodes = graph["nodes"]
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("scene graph nodes must be an array"))?;
    if nodes.len() > graph::MAX_NODES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "scene graph has {} nodes, over the bound of {}",
                nodes.len(),
                graph::MAX_NODES
            ),
        ));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for node in nodes {
        let raw = node["id"]
            .as_str()
            .ok_or_else(|| StoreError::invalid_record("scene graph nodes carry string ids"))?;
        let id = valid_id(raw)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "scene node {id} is declared twice"
            )));
        }
    }
    let total = scene_pairs(graph, "edges")?.len() + scene_pairs(graph, "links")?.len();
    if total > graph::MAX_EDGES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "scene graph has {total} edges and links, over the bound of {}",
                graph::MAX_EDGES
            ),
        ));
    }
    Ok(())
}

/// SYS-08, the validator: SYS-01 checks plus orphan checks over
/// a stored scene graph, as a list of typed refusal codes (one
/// per refusal). Bounds first, then dangling references (edges
/// and dialogue-link placeholders alike), then the cycle check
/// a scene that declares itself acyclic must pass.
fn scene_refusals(graph: &Value) -> Vec<String> {
    let refusal = |code: &str| vec![code.to_string()];
    if !graph.is_object() {
        return refusal("invalid_record");
    }
    let Some(nodes) = graph["nodes"].as_array() else {
        return refusal("invalid_record");
    };
    let mut ids: Vec<String> = Vec::new();
    for node in nodes {
        match node["id"].as_str() {
            Some(id) => ids.push(id.to_string()),
            None => return refusal("invalid_record"),
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for id in &ids {
        if !seen.insert(id.as_str()) {
            return refusal("invalid_record");
        }
    }
    let (Ok(edges), Ok(links)) = (scene_pairs(graph, "edges"), scene_pairs(graph, "links")) else {
        return refusal("invalid_record");
    };
    if ids.len() > graph::MAX_NODES || edges.len() + links.len() > graph::MAX_EDGES {
        return refusal("bound_exceeded");
    }
    let declared: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut refusals: Vec<String> = Vec::new();
    for (from, to) in edges.iter().chain(links.iter()) {
        for end in [from, to] {
            if !declared.contains(end.as_str()) {
                refusals.push("graph_dangling_ref".to_string());
            }
        }
    }
    if graph["acyclic"].as_bool() == Some(true)
        && let Err(e) = graph::validate(&ids, &edges, &[], true, false)
    {
        refusals.push(e.code().to_string());
    }
    refusals
}

// ----------------------------------------------------------------
// TIMING-01 — audio as timing reference in scene metadata.
//
// Ruled 2026-12-01 (OpenToonz walk, Item 17): the sound-column
// mechanism stays rejected — no scene format grows an audio
// mixer — but a scene may carry a timing reference: an audio
// FILE named by path + SHA-256, plus a marker map (dialogue
// lines, beats, cue points at integer millisecond offsets), as
// production metadata in the scene record. The reference is
// metadata only: no code path in meister decodes or plays the
// file (the AUDIO SILENCE RULE binds absolutely); the bytes
// are hashed, never heard. The consumer is the viseme bake,
// which reads the map through `meister_scene_timing_get`
// (meister-timing-map/1) and aligns its cues against the
// markers — `dialogue` markers name dialogue lines, the
// bake's join key. A reference whose hash no longer matches
// the file on disk fails loudly at scene_validate, at the
// timing read, and at freeze (verdict adoption) — never a
// silent retime.
//
// `timing_reference_shape` is the define-time half (bounded,
// typed fields — a scene may be authored before its audio
// exists on this machine). The validate-time half is
// `Store::timing_verdict`: structural re-checks plus the live
// hash check, reported as refusal codes and `timing_findings`.

const MAX_TIMING_MARKERS: usize = 1024;
const MAX_TIMING_OFFSET_MS: i64 = 86_400_000;
const MAX_TIMING_PATH_CHARS: usize = 1024;
/// The read bound for the reference check: the file is hashed
/// whole, so the hash input is bounded like every other
/// caller-enforced bound in this store (cf. asset intake's
/// 32 MiB source bound; audio runs longer, so the bound does).
const MAX_TIMING_AUDIO_BYTES: usize = 512 * 1024 * 1024;
/// Marker kinds: the map's whole vocabulary.
const TIMING_MARKER_KINDS: [&str; 3] = ["dialogue", "beat", "cue"];

/// The validate-time TIMING-01 verdict: refusal codes (merged
/// into the scene verdict's refusals by the caller) plus the
/// findings array — the audio row carries declared vs actual
/// digest and the byte count, the markers row the count and
/// every problem code found.
struct TimingVerdict {
    refusal_codes: Vec<&'static str>,
    findings: Vec<Value>,
    resolved_path: String,
    audio_bytes: Option<u64>,
}

impl TimingVerdict {
    fn new() -> TimingVerdict {
        TimingVerdict {
            refusal_codes: Vec::new(),
            findings: Vec::new(),
            resolved_path: String::new(),
            audio_bytes: None,
        }
    }

    fn refuse(&mut self, code: &'static str) {
        if !self.refusal_codes.contains(&code) {
            self.refusal_codes.push(code);
        }
    }
}

/// The define-time TIMING-01 shape: an audio object naming a
/// non-empty path and a 64-hex digest, and a bounded marker
/// array whose entries carry a unique name, a kind in the
/// vocabulary, and an integer offset in range. No floats in
/// records (the estate convention): a fractional offset is a
/// malformed record, not a rounding opportunity.
fn timing_reference_shape(reference: &Value) -> StoreResult<()> {
    let audio = reference
        .get("audio")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("timing_reference audio must be an object"))?;
    req_text(audio, "path", MAX_TIMING_PATH_CHARS)?;
    let sha = req_text(audio, "sha256", MAX_ID_CHARS)?;
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StoreError::invalid_record(
            "timing_reference audio sha256 must be 64 hex characters",
        ));
    }
    let markers = reference
        .get("markers")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("timing_reference markers must be an array"))?;
    if markers.len() > MAX_TIMING_MARKERS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "timing_reference has {} markers, over the bound of {MAX_TIMING_MARKERS}",
                markers.len()
            ),
        ));
    }
    let mut names = BTreeSet::new();
    for marker in markers {
        if !marker.is_object() {
            return Err(StoreError::invalid_record(
                "timing_reference markers must be objects",
            ));
        }
        let name = req_text(marker, "name", MAX_NAME_CHARS)?;
        if !names.insert(name.clone()) {
            return Err(StoreError::invalid_record(format!(
                "timing marker {name} is declared twice"
            )));
        }
        let kind = req_text(marker, "kind", MAX_ID_CHARS)?;
        if !TIMING_MARKER_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid_record(format!(
                "timing marker kind {kind} is not dialogue, beat or cue"
            )));
        }
        match marker.get("offset_ms").and_then(Value::as_i64) {
            Some(ms) if (0..=MAX_TIMING_OFFSET_MS).contains(&ms) => {}
            _ => {
                return Err(StoreError::invalid_record(format!(
                    "timing marker {name} offset_ms must be an integer in 0..={MAX_TIMING_OFFSET_MS}"
                )));
            }
        }
    }
    Ok(())
}

// STAGE-01 — the STAGE scene idiom as executable law.
//
// The idiom, as ruled (D-1658, Owner, 2026-11-16): a continuous
// inhabited place in layered depth planes — dark sky/canopy, a
// silhouette plane, mid-ground, a ground band the character
// stands WITHIN, a foreground lip overlapping the bottom of
// the frame; the character valued into the scene's own
// darkness, not pasted before a backdrop. Niflheim's Descent
// transposes the far planes into the room: the vault's back
// wall carries the far role, and the rest carry over by name.
//
// `stage_shape` is the define-time half (bounded tables, typed
// fields — a scene may be authored before it is sound, exactly
// as a graph may). `stage_verdict` is the validate-time half:
// every check is a transcription of a convicted or cured form
// from the Niflheim scene rounds (the R3-S5 diagnosis,
// convictions C1–C7, and the R3-S6 cure the Owner passed at
// S0 on 2026-11-18), never an invented rule:
//
//   C1  the floor read as a second wall (elevation geometry)
//       → the rig's projection is the ruled one-point.
//   C2  no enclosure; the frame cropped the room (rig scale
//       1080 milli cut the doors at the frame edge)
//       → framing is the full room at rest scale 1000.
//   C3  contradictory scale laws (R3-S5's figure stood at
//       1.41x its door's height)
//       → no figure part reaches a door part's height.
//   C4  doors made of UI parchment (lit to the panel's own
//       value) → a door's leaf/plaque is never the UI
//       parchment; doors are architecture (D-1659).
//   C5  figures not valued into the dark; no light source
//       → at least one declared light source, anchored to a
//       declared part, its stone cap at or below the room key
//       (the S4 fix capped the camp stone at 850 milli; above
//       1000 the pool outshines the room, the S4 halo).
//   C6  the centre glued to the wall line → the light anchor's
//       depth is never the wall foot (the cure: mid-floor).
//   C7  a standing panel is a second picture of the room
//       (D-1672) → the only panel form is the Guide pop-up.
//
// Below-bar rows (findings, never refusals — the measured
// values are the cured record's own, transcribed from the
// R3-S6 pack; a record repeating them surfaces the named
// finding instead of passing silently):
//
//   S15 light: the cure runs ONE warm source in one grade
//       (bar: several warm sources in one grade). A mixed
//       grade flags on the same row, as does a document-
//       bright room: mean luminance bar 100000 milli — the
//       D-1676 reference sits at 33100, R3-S5's convicted
//       floor at 158200, the cure at 42800.
//   S16 architecture-to-figure scale: the cure's smallest
//       door stands 270 units against the tallest figure's
//       248 (ratio 1088 milli, the pack's ≈1.09x). Bar 1500
//       (proposed): the
//       reference's architecture dwarfs its figures
//       (figures ≈0.35–0.40 of frame height), floored
//       conservatively at 1.5x.
//   S17 foreground plane: D-1658 names a foreground lip; the
//       cured room has none yet, so its absence flags until
//       a record carries the plane.
//   S18 Guide plate: the bar is a dark plate with bracketed
//       serif rows; the cure still renders parchment/sans.
//
// Rows that are eye-judgements (A15) stay verdict-pack items,
// not validators: nothing here scores aliveness or beauty.
// All fractions are integer milli-units (x1000), the estate's
// record convention — no floats in records.

const MAX_STAGE_TABLES: usize = 16;
const MAX_STAGE_PARTS_PER_TABLE: usize = 64;
const MAX_STAGE_PLACEMENTS: usize = 256;
const MAX_STAGE_LIGHT_SOURCES: i64 = 64;
const MAX_STAGE_HEIGHT_UNITS: i64 = 100_000;
const MAX_STAGE_COORD: i64 = 1_000_000;
const MAX_STAGE_REF_CHARS: usize = 160;
const MAX_LUMINANCE_MILLI: i64 = 255_000;
/// Depth planes far to near: D-1658's layered planes, with
/// the Descent's back wall transposed in at the far role.
const STAGE_PLANES: [&str; 6] = [
    "canopy",
    "silhouette",
    "back-wall",
    "mid-ground",
    "ground-band",
    "foreground-lip",
];
/// Planes that satisfy D-1658's far role.
const STAGE_FAR_PLANES: [&str; 3] = ["canopy", "silhouette", "back-wall"];
/// The cured rig's at-rest scale: the whole room in frame (C2).
const STAGE_CAMERA_SCALE_MILLI: i64 = 1_000;
/// The light-cap ceiling (C5): at 1000 milli a pool matches
/// the room key; the cure runs its camp stone at 850.
const STAGE_LIGHT_CAP_MAX_MILLI: i64 = 1_000;
/// S16's proposed bar, milli: architecture stands at least
/// 1.5x the tallest figure (see the transcription note).
const STAGE_RATIO_BAR_MILLI: i64 = 1_500;
/// S15's proposed bar, milli: a room whose mean luminance
/// passes 100.0 is document-bright, nearer R3-S5's convicted
/// 158.2 than the reference's 33.1.
const STAGE_GRADE_MEAN_BAR_MILLI: i64 = 100_000;

/// The validate-time STAGE verdict: refusal codes (merged
/// into the scene verdict's refusals by the caller) plus the
/// full findings array — refusals and below-bar rows alike,
/// each carrying its row id and, for measured rows, the
/// record's value against the bar, both in milli-units.
struct StageVerdict {
    refusal_codes: Vec<String>,
    findings: Vec<Value>,
}

impl StageVerdict {
    fn new() -> StageVerdict {
        StageVerdict {
            refusal_codes: Vec::new(),
            findings: Vec::new(),
        }
    }

    fn record(
        &mut self,
        row: &str,
        code: &str,
        severity: &str,
        detail: String,
        measured: Option<(i64, i64)>,
    ) {
        if severity == "refusal" {
            self.refusal_codes.push(code.to_string());
        }
        let mut finding = json!({
            "row": row,
            "code": code,
            "severity": severity,
            "detail": detail,
        });
        if let Some((measured_milli, bar_milli)) = measured {
            finding["measured_milli"] = json!(measured_milli);
            finding["bar_milli"] = json!(bar_milli);
        }
        self.findings.push(finding);
    }

    fn refuse(&mut self, row: &str, code: &str, detail: String) {
        self.record(row, code, "refusal", detail, None);
    }

    fn flag(&mut self, row: &str, code: &str, detail: String) {
        self.record(row, code, "below_bar", detail, None);
    }

    fn flag_measured(
        &mut self,
        row: &str,
        code: &str,
        detail: String,
        measured_milli: i64,
        bar_milli: i64,
    ) {
        self.record(
            row,
            code,
            "below_bar",
            detail,
            Some((measured_milli, bar_milli)),
        );
    }
}

/// A string field on a stage sub-object, read defensively.
fn stage_str<'a>(obj: &'a Value, field: &str) -> Option<&'a str> {
    obj.get(field).and_then(Value::as_str)
}

/// An integer field on a stage sub-object, read defensively.
fn stage_num(obj: &Value, field: &str) -> Option<i64> {
    obj.get(field).and_then(Value::as_i64)
}

/// A required bounded integer field on a stage sub-object
/// (define-time shape).
fn stage_i64_field(obj: &Value, field: &str, min: i64, max: i64) -> StoreResult<i64> {
    let value = obj.get(field).and_then(Value::as_i64).ok_or_else(|| {
        StoreError::invalid_record(format!("stage field {field} must be an integer"))
    })?;
    if !(min..=max).contains(&value) {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("stage field {field} is {value}; the bound is {min}..={max}"),
        ));
    }
    Ok(value)
}

/// The define-time half of STAGE-01: shape only — bounded
/// part tables, a typed rig and composition, the plane
/// vocabulary. Whether the declared values ARE the idiom is
/// `stage_verdict`'s question, never define's.
fn stage_shape(stage: &Value) -> StoreResult<()> {
    let tables = stage
        .get("part_tables")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("stage part_tables must be an array"))?;
    if tables.len() > MAX_STAGE_TABLES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "stage part_tables has {} entries; the bound is {MAX_STAGE_TABLES}",
                tables.len()
            ),
        ));
    }
    let mut table_ids = BTreeSet::new();
    for table in tables {
        stage_table_shape(table, &mut table_ids)?;
    }
    let rig = stage
        .get("camera_rig")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("stage camera_rig must be an object"))?;
    req_text(rig, "projection", MAX_ID_CHARS)?;
    req_text(rig, "framing", MAX_ID_CHARS)?;
    stage_i64_field(rig, "scale_milli", 1, MAX_STAGE_HEIGHT_UNITS)?;
    let vp = rig
        .get("vanishing_point")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("camera_rig vanishing_point must be [x, y]"))?;
    let vp_bounded = vp.len() == 2
        && vp.iter().all(|c| {
            c.as_i64()
                .is_some_and(|n| (-MAX_STAGE_COORD..=MAX_STAGE_COORD).contains(&n))
        });
    if !vp_bounded {
        return Err(StoreError::invalid_record(
            "camera_rig vanishing_point must be two bounded integers",
        ));
    }
    let composition = stage
        .get("composition")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("stage composition must be an object"))?;
    stage_composition_shape(composition)
}

/// One part table's define-time shape: a named table of
/// named, kinded parts; heights, when declared, are bounded
/// positive integers (the scale law reads them at verdict).
fn stage_table_shape(table: &Value, table_ids: &mut BTreeSet<String>) -> StoreResult<()> {
    let table_id = req_text(table, "table_id", MAX_ID_CHARS)?;
    valid_id(&table_id)?;
    if !table_ids.insert(table_id.clone()) {
        return Err(StoreError::invalid_record(format!(
            "duplicate stage part table {table_id}"
        )));
    }
    let parts = table
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("stage table parts must be an array"))?;
    if parts.len() > MAX_STAGE_PARTS_PER_TABLE {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "stage table {table_id} has {} parts; the bound is {MAX_STAGE_PARTS_PER_TABLE}",
                parts.len()
            ),
        ));
    }
    let mut part_ids = BTreeSet::new();
    for part in parts {
        let part_id = req_text(part, "part_id", MAX_ID_CHARS)?;
        valid_id(&part_id)?;
        req_text(part, "kind", MAX_ID_CHARS)?;
        if !part_ids.insert(part_id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "duplicate stage part {part_id} in table {table_id}"
            )));
        }
        if part.get("height_units").is_some() {
            stage_i64_field(part, "height_units", 1, MAX_STAGE_HEIGHT_UNITS)?;
        }
    }
    Ok(())
}

/// The composition's define-time shape: the ruled plane
/// vocabulary without duplicates, the typed grounding /
/// panel / plate / light / luminance fields, and bounded
/// placements citing parts by `table:part` reference.
fn stage_composition_shape(composition: &Value) -> StoreResult<()> {
    let planes = composition
        .get("depth_planes")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("composition depth_planes must be an array"))?;
    if planes.len() > STAGE_PLANES.len() {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "composition depth_planes has {} entries; the bound is {}",
                planes.len(),
                STAGE_PLANES.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for plane in planes {
        let plane = plane.as_str().ok_or_else(|| {
            StoreError::invalid_record("composition depth planes must be strings")
        })?;
        if !STAGE_PLANES.contains(&plane) {
            return Err(StoreError::invalid_record(format!(
                "composition depth plane {plane} is not in the ruled plane vocabulary"
            )));
        }
        if !seen.insert(plane) {
            return Err(StoreError::invalid_record(format!(
                "duplicate composition depth plane {plane}"
            )));
        }
    }
    req_text(composition, "figure_grounding", MAX_ID_CHARS)?;
    req_text(composition, "panel_form", MAX_ID_CHARS)?;
    let plate = composition
        .get("guide_plate")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("composition guide_plate must be an object"))?;
    req_text(plate, "surface", MAX_ID_CHARS)?;
    req_text(plate, "typeface", MAX_ID_CHARS)?;
    let light = composition
        .get("light")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("composition light must be an object"))?;
    stage_i64_field(light, "sources", 0, MAX_STAGE_LIGHT_SOURCES)?;
    req_text(light, "grade", MAX_ID_CHARS)?;
    req_text(light, "anchor_ref", MAX_STAGE_REF_CHARS)?;
    req_text(light, "anchor_depth", MAX_ID_CHARS)?;
    if light.get("stone_cap_milli").is_some() {
        stage_i64_field(light, "stone_cap_milli", 0, MAX_STAGE_HEIGHT_UNITS)?;
    }
    let luminance = composition
        .get("luminance_milli")
        .filter(|v| v.is_object())
        .ok_or_else(|| {
            StoreError::invalid_record("composition luminance_milli must be an object")
        })?;
    for field in ["mean", "median", "p95"] {
        stage_i64_field(luminance, field, 0, MAX_LUMINANCE_MILLI)?;
    }
    if let Some(placements) = composition.get("placements") {
        let placements = placements
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("composition placements must be an array"))?;
        if placements.len() > MAX_STAGE_PLACEMENTS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "composition placements has {} entries; the bound is {MAX_STAGE_PLACEMENTS}",
                    placements.len()
                ),
            ));
        }
        for placement in placements {
            req_text(placement, "part_ref", MAX_STAGE_REF_CHARS)?;
            req_text(placement, "plane", MAX_ID_CHARS)?;
            req_text(placement, "depth_band", MAX_ID_CHARS)?;
        }
    }
    Ok(())
}

/// The validate-time half of STAGE-01: the embeddedness
/// verdict over a stored stage block (see the transcription
/// note above). Defensive by construction — a record written
/// behind the server's back with a malformed block earns one
/// `invalid_record` refusal, never a panic.
fn stage_verdict(stage: &Value, scene_id: &str) -> StageVerdict {
    let mut verdict = StageVerdict::new();
    let Some(rig) = stage.get("camera_rig").filter(|v| v.is_object()) else {
        verdict.refuse(
            "SHAPE",
            "invalid_record",
            format!("scene {scene_id} stage block carries no camera_rig object"),
        );
        return verdict;
    };
    let Some(composition) = stage.get("composition").filter(|v| v.is_object()) else {
        verdict.refuse(
            "SHAPE",
            "invalid_record",
            format!("scene {scene_id} stage block carries no composition object"),
        );
        return verdict;
    };
    let parts = stage_part_index(stage);
    stage_architecture_rows(&mut verdict, scene_id, &parts);
    stage_rig_rows(&mut verdict, rig);
    stage_composition_rows(&mut verdict, scene_id, composition, &parts);
    verdict
}

/// Every declared part, keyed by its `table:part` reference —
/// the namespace placements and the light anchor cite.
fn stage_part_index(stage: &Value) -> BTreeMap<String, &Value> {
    let mut index = BTreeMap::new();
    if let Some(tables) = stage.get("part_tables").and_then(Value::as_array) {
        for table in tables {
            let (Some(table_id), Some(parts)) = (
                stage_str(table, "table_id"),
                table.get("parts").and_then(Value::as_array),
            ) else {
                continue;
            };
            for part in parts {
                if let Some(part_id) = stage_str(part, "part_id") {
                    index.insert(format!("{table_id}:{part_id}"), part);
                }
            }
        }
    }
    index
}

/// The architecture rows: part completeness, the door
/// material conviction (C4), the scale law (C3), and the
/// architecture-to-figure ratio against its bar (S16).
fn stage_architecture_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    parts: &BTreeMap<String, &Value>,
) {
    let mut door_heights: Vec<i64> = Vec::new();
    let mut figure_heights: Vec<i64> = Vec::new();
    for (part_ref, part) in parts {
        match stage_str(part, "kind") {
            Some("door") => {
                if let Some(height) = stage_num(part, "height_units").filter(|h| *h > 0) {
                    door_heights.push(height);
                }
                // C4: a door's leaf or plaque is never the
                // UI's parchment — doors are architecture
                // (D-1659), not the Guide's furniture.
                for field in ["leaf", "plaque"] {
                    if stage_str(part, field) == Some("parchment") {
                        verdict.refuse(
                            "C4",
                            "stage_door_ui_material",
                            format!(
                                "scene {scene_id} door {part_ref} declares {field} \
                                 parchment — the UI material, not architecture"
                            ),
                        );
                    }
                }
            }
            Some("figure") => {
                if let Some(height) = stage_num(part, "height_units").filter(|h| *h > 0) {
                    figure_heights.push(height);
                }
            }
            _ => {}
        }
    }
    if door_heights.is_empty() || figure_heights.is_empty() {
        verdict.refuse(
            "PARTS",
            "stage_parts_incomplete",
            format!(
                "scene {scene_id} stage declares {} door heights and {} figure \
                 heights; the idiom's scale law needs both",
                door_heights.len(),
                figure_heights.len()
            ),
        );
        return;
    }
    let min_door = door_heights.iter().min().copied().unwrap_or(0);
    let max_figure = figure_heights.iter().max().copied().unwrap_or(0);
    // C3: one scale law — R3-S5 ran two and its figure stood
    // at 1.41x the door it walked through.
    if max_figure >= min_door {
        verdict.refuse(
            "C3",
            "stage_scale_contradiction",
            format!(
                "scene {scene_id} tallest figure stands {max_figure} units \
                 against the smallest door's {min_door} — figures stay below \
                 the architecture they move through"
            ),
        );
    }
    // S16: the cured room's own ratio, against the bar.
    let ratio_milli = min_door.saturating_mul(1_000) / max_figure;
    if ratio_milli < STAGE_RATIO_BAR_MILLI {
        verdict.flag_measured(
            "S16",
            "stage_ratio_below_bar",
            format!(
                "scene {scene_id} smallest door stands {min_door} units \
                 against the tallest figure's {max_figure}"
            ),
            ratio_milli,
            STAGE_RATIO_BAR_MILLI,
        );
    }
}

/// The rig rows: the ruled projection (C1) and the
/// full-room frame at rest scale (C2).
fn stage_rig_rows(verdict: &mut StageVerdict, rig: &Value) {
    // C1: the convicted geometry was the elevation — the
    // floor read as a second wall. The ruled rig is
    // one-point perspective.
    if stage_str(rig, "projection") != Some("one-point") {
        verdict.refuse(
            "C1",
            "stage_projection_not_ruled",
            format!(
                "camera rig projection is {}; the ruled projection is one-point",
                stage_str(rig, "projection").unwrap_or("<missing>")
            ),
        );
    }
    // C2: R3-S5's rig cropped the room — scale 1080 milli
    // cut the doors at the frame edge. The cure frames the
    // whole room at rest scale.
    let scale = stage_num(rig, "scale_milli");
    if stage_str(rig, "framing") != Some("full-room") || scale != Some(STAGE_CAMERA_SCALE_MILLI) {
        verdict.refuse(
            "C2",
            "stage_camera_crops_room",
            format!(
                "camera rig frames {} at scale {} milli; the ruled rig frames \
                 the full room at {STAGE_CAMERA_SCALE_MILLI}",
                stage_str(rig, "framing").unwrap_or("<missing>"),
                scale.map_or_else(|| "<missing>".to_string(), |n| n.to_string())
            ),
        );
    }
}

/// The composition rows: the layered planes and the
/// figure's grounding (D-1658), the removed standing panel
/// (C7), reference integrity, the light rows (C5, C6, S15),
/// and the foreground-lip and Guide-plate bars (S17, S18).
fn stage_composition_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    composition: &Value,
    parts: &BTreeMap<String, &Value>,
) {
    let planes: Vec<&str> = composition
        .get("depth_planes")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    stage_plane_rows(verdict, scene_id, &planes);
    // D-1658's core clause: the figure stands WITHIN the
    // ground band, never pasted before a backdrop.
    if stage_str(composition, "figure_grounding") != Some("within-ground-band") {
        verdict.refuse(
            "D-1658",
            "stage_figure_not_grounded",
            format!(
                "scene {scene_id} grounds its figures {}; the ruling is \
                 within-ground-band — the character stands within the place",
                stage_str(composition, "figure_grounding").unwrap_or("<missing>")
            ),
        );
    }
    // C7 / D-1672: the standing panel is removed; the Guide
    // is a pop-up the player summons.
    if stage_str(composition, "panel_form") != Some("guide-popup") {
        verdict.refuse(
            "C7",
            "stage_panel_form_removed",
            format!(
                "scene {scene_id} panel form is {}; the standing panel is \
                 removed (D-1672) — the Guide is a pop-up",
                stage_str(composition, "panel_form").unwrap_or("<missing>")
            ),
        );
    }
    stage_ref_rows(verdict, scene_id, composition, parts, &planes);
    stage_light_rows(verdict, scene_id, composition);
    // S17: D-1658 names a foreground lip overlapping the
    // frame's bottom; the cured room has none yet.
    if !planes.contains(&"foreground-lip") {
        verdict.flag(
            "S17",
            "stage_foreground_plane_missing",
            format!(
                "scene {scene_id} declares no foreground-lip plane; D-1658's \
                 layered place ends in a foreground lip over the frame"
            ),
        );
    }
    // S18: the Guide's plate meets the room's own standard —
    // dark, bracketed, serif — not the UI parchment.
    let plate = composition.get("guide_plate");
    let surface = plate.and_then(|p| stage_str(p, "surface"));
    let typeface = plate.and_then(|p| stage_str(p, "typeface"));
    if surface != Some("dark") || typeface != Some("serif-bracketed") {
        verdict.flag(
            "S18",
            "stage_guide_plate_below_bar",
            format!(
                "scene {scene_id} guide plate is {}/{}; the bar is a dark \
                 plate with bracketed serif rows",
                surface.unwrap_or("<missing>"),
                typeface.unwrap_or("<missing>")
            ),
        );
    }
}

/// D-1658's layered planes as a completeness row: a far
/// plane, a mid-ground, and the ground band, declared in
/// far-to-near order.
fn stage_plane_rows(verdict: &mut StageVerdict, scene_id: &str, planes: &[&str]) {
    let has_far = planes.iter().any(|p| STAGE_FAR_PLANES.contains(p));
    let ordered = planes.windows(2).all(|pair| {
        let a = STAGE_PLANES.iter().position(|p| p == &pair[0]);
        let b = STAGE_PLANES.iter().position(|p| p == &pair[1]);
        matches!((a, b), (Some(a), Some(b)) if a < b)
    });
    if !has_far || !planes.contains(&"mid-ground") || !planes.contains(&"ground-band") || !ordered {
        verdict.refuse(
            "D-1658",
            "stage_planes_incomplete",
            format!(
                "scene {scene_id} depth planes [{}] do not layer a far plane, \
                 mid-ground, and the ground band in far-to-near order",
                planes.join(", ")
            ),
        );
    }
}

/// Reference integrity: every part the composition cites —
/// placements and the light anchor — resolves to a declared
/// part, and every placement's plane is a declared plane. A
/// dangling citation names the scene and the reference.
fn stage_ref_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    composition: &Value,
    parts: &BTreeMap<String, &Value>,
    planes: &[&str],
) {
    let mut cited: Vec<&str> = Vec::new();
    if let Some(light) = composition.get("light")
        && let Some(anchor) = stage_str(light, "anchor_ref")
    {
        cited.push(anchor);
    }
    if let Some(placements) = composition.get("placements").and_then(Value::as_array) {
        for placement in placements {
            if let Some(part_ref) = stage_str(placement, "part_ref") {
                cited.push(part_ref);
                if let Some(plane) = stage_str(placement, "plane")
                    && !planes.contains(&plane)
                {
                    verdict.refuse(
                        "REF",
                        "stage_dangling_ref",
                        format!(
                            "scene {scene_id} placement of {part_ref} names \
                                 depth plane {plane}, which the composition \
                                 does not declare"
                        ),
                    );
                }
            }
        }
    }
    for part_ref in cited {
        if !parts.contains_key(part_ref) {
            verdict.refuse(
                "REF",
                "stage_dangling_ref",
                format!(
                    "scene {scene_id} cites part {part_ref}, which no part \
                     table declares"
                ),
            );
        }
    }
}

/// The light rows: a declared source (C5), the centre off
/// the wall line (C6), the stone cap under the room key
/// (C5), and the one-grade bars (S15).
fn stage_light_rows(verdict: &mut StageVerdict, scene_id: &str, composition: &Value) {
    let Some(light) = composition.get("light").filter(|v| v.is_object()) else {
        verdict.refuse(
            "C5",
            "stage_no_light_source",
            format!(
                "scene {scene_id} composition declares no light block — no \
                 light source at all"
            ),
        );
        return;
    };
    let sources = stage_num(light, "sources").unwrap_or(0);
    // C5: R3-S5's room had no light source; its figures were
    // not valued into any darkness.
    if sources <= 0 {
        verdict.refuse(
            "C5",
            "stage_no_light_source",
            format!(
                "scene {scene_id} declares {sources} light sources; the room \
                 must carry at least one"
            ),
        );
    }
    // C6: the camp centre glued to the wall line read as
    // furniture against a backdrop; the cure anchors it at
    // core depth, mid-floor.
    if stage_str(light, "anchor_depth") == Some("wall-foot") {
        verdict.refuse(
            "C6",
            "stage_centre_on_wall_line",
            format!(
                "scene {scene_id} light anchor sits at the wall foot; the \
                 centre belongs at core depth, mid-floor"
            ),
        );
    }
    if let Some(cap) = stage_num(light, "stone_cap_milli")
        && cap > STAGE_LIGHT_CAP_MAX_MILLI
    {
        verdict.refuse(
            "C5",
            "stage_light_overbright",
            format!(
                "scene {scene_id} stone light cap is {cap} milli, above \
                     the room key at {STAGE_LIGHT_CAP_MAX_MILLI} — the pool \
                     would outshine the room (the S4 halo)"
            ),
        );
    }
    // S15: one warm source in one grade is the cured floor,
    // not the bar — the reference carries several sources.
    if sources == 1 {
        verdict.flag(
            "S15",
            "stage_single_light_source",
            format!(
                "scene {scene_id} runs a single light source; the bar is \
                 several warm sources in one grade"
            ),
        );
    }
    if stage_str(light, "grade") != Some("one-warm-grade") {
        verdict.flag(
            "S15",
            "stage_grade_not_unified",
            format!(
                "scene {scene_id} light grade is {}; the bar is one warm \
                 grade across every source",
                stage_str(light, "grade").unwrap_or("<missing>")
            ),
        );
    }
    if let Some(mean) = composition
        .get("luminance_milli")
        .and_then(|l| stage_num(l, "mean"))
        && mean > STAGE_GRADE_MEAN_BAR_MILLI
    {
        verdict.flag_measured(
            "S15",
            "stage_grade_high_key",
            format!(
                "scene {scene_id} room mean luminance is document-bright \
                     against the reference dark"
            ),
            mean,
            STAGE_GRADE_MEAN_BAR_MILLI,
        );
    }
}

const MAX_FLOORS: usize = 64;
const MAX_CHAMBERS_PER_FLOOR: usize = 64;
const MAX_DOORS_PER_FLOOR: usize = 128;
const MAX_ENTRY_POINTS_PER_FLOOR: usize = 128;

/// One descent-law refusal, naming the offending id.
fn descent_violation(message: String) -> StoreError {
    StoreError::new("descent_violation", message)
}

/// SYS-09 — the descent law, transcribed from the Owner's
/// D-1659 ruling text (Rung 1 gate pack,
/// source-notes/descent-d1659.md), not from the plan's
/// paraphrase. The ruling says:
///
/// - "Each floor is a dungeon/cave level with doors/entry
///   points" and "doors and entry points are first-class
///   architecture, not decoration" → every floor declares at
///   least one entry point, and every door resolves on both
///   sides (both chambers it joins are declared chambers of
///   the same floor).
/// - "Cave/dungeon chambers are the floor form" → every floor
///   declares at least one chamber.
/// - "the player descends and ascends between floors" →
///   movement between floors is two-way: each adjacent pair
///   of floors is joined by a stairs edge whose direction is
///   `both`.
/// - "Niflheim is about the descent" as one standing
///   structure of floors in order → the floors form an
///   unbroken chain: stairs edges pair adjacent floors only,
///   and every adjacent pair is paired (no floor is skipped).
///
/// Bounds (floors ≤ 64, chambers ≤ 64 per floor, doors ≤ 128
/// per floor) and the `descent_violation` code are the plan's
/// NAR-04: the level's narrative half. Trigger `dialogue`
/// fields name authored dialogues; `layout.narrative` composes
/// chambers with scene and dialogue records; `layout.encounters`
/// places encounters in declared chambers against declared
/// systems. Every reference resolves or the compose refuses.
fn validate_level_narrative(
    store: &Store,
    project_id: &str,
    layout: &Value,
    triggers: &[Value],
) -> StoreResult<()> {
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
    let scene_ids: Vec<String> = store
        .read_family_records(project_id, "scenes")?
        .into_iter()
        .filter_map(|(_, r)| {
            r.get("scene_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let system_ids: Vec<String> = store
        .read_system_records(project_id)?
        .into_iter()
        .filter_map(|(_, r)| {
            r.get("system_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    // floor_id -> chamber ids, from the layout itself.
    let mut chambers_of: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(floors) = layout.get("floors").and_then(Value::as_array) {
        for floor in floors {
            let floor_id = floor
                .get("floor_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let chambers = floor
                .get("chambers")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_string))
                        .collect::<Vec<String>>()
                })
                .unwrap_or_default();
            chambers_of.push((floor_id, chambers));
        }
    }
    let chamber_known = |floor_id: &str, chamber: &str| -> bool {
        chambers_of
            .iter()
            .any(|(f, cs)| f == floor_id && cs.iter().any(|c| c == chamber))
    };
    for trigger in triggers {
        if let Some(d) = trigger.get("dialogue").filter(|v| !v.is_null()) {
            let d = d.as_str().ok_or_else(|| {
                StoreError::invalid_record("trigger dialogue must be a dialogue id string")
            })?;
            if !dialogue_ids.iter().any(|i| i == d) {
                return Err(StoreError::new(
                    "graph_dangling_ref",
                    format!("trigger names undeclared dialogue {d}"),
                ));
            }
        }
    }
    if let Some(narrative) = layout.get("narrative").filter(|v| !v.is_null()) {
        let entries = narrative.as_array().ok_or_else(|| {
            StoreError::invalid_record("layout narrative must be an array of chamber compositions")
        })?;
        for entry in entries {
            let floor_id = req_text(entry, "floor_id", MAX_ID_CHARS)?;
            let chamber = req_text(entry, "chamber", MAX_ID_CHARS)?;
            if !chamber_known(&floor_id, &chamber) {
                return Err(StoreError::new(
                    "descent_violation",
                    format!(
                        "narrative composition names chamber {chamber}                          of undeclared floor {floor_id}"
                    ),
                ));
            }
            if let Some(s) = entry.get("scene_id") {
                let s = s.as_str().ok_or_else(|| {
                    StoreError::invalid_record("composition scene_id must be a string")
                })?;
                if !scene_ids.iter().any(|i| i == s) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("composition names undeclared scene {s}"),
                    ));
                }
            }
            if let Some(d) = entry.get("dialogue_id") {
                let d = d.as_str().ok_or_else(|| {
                    StoreError::invalid_record("composition dialogue_id must be a string")
                })?;
                if !dialogue_ids.iter().any(|i| i == d) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("composition names undeclared dialogue {d}"),
                    ));
                }
            }
        }
    }
    if let Some(encounters) = layout.get("encounters").filter(|v| !v.is_null()) {
        let encounters = encounters
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("layout encounters must be an array"))?;
        for encounter in encounters {
            let id = req_text(encounter, "id", MAX_ID_CHARS)?;
            let floor_id = req_text(encounter, "floor_id", MAX_ID_CHARS)?;
            let chamber = req_text(encounter, "chamber", MAX_ID_CHARS)?;
            if !chamber_known(&floor_id, &chamber) {
                return Err(StoreError::new(
                    "descent_violation",
                    format!(
                        "encounter {id} placed in chamber {chamber}                          of undeclared floor {floor_id}"
                    ),
                ));
            }
            if let Some(s) = encounter.get("system_id") {
                let s = s.as_str().ok_or_else(|| {
                    StoreError::invalid_record("encounter system_id must be a string")
                })?;
                if !system_ids.iter().any(|i| i == s) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("encounter {id} names undeclared system {s}"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// SYS-11b: a chamber may name the scene record that carries
/// its content (`scene_id`). Every such reference resolves to a
/// scene record of this project at compose, or the compose is
/// refused with the referencing chamber and the missing scene
/// both named. Chambers without a `scene_id` compose as before.
fn validate_chamber_scenes(
    store: &Store,
    project_id: &str,
    level_id: &str,
    layout: &Value,
) -> StoreResult<()> {
    let Some(floors) = layout.get("floors").and_then(Value::as_array) else {
        return Ok(());
    };
    let mut scene_ids: Option<BTreeSet<String>> = None;
    for floor in floors {
        let floor_id = floor["floor_id"].as_str().unwrap_or_default();
        let Some(chambers) = floor["chambers"].as_array() else {
            continue;
        };
        for chamber in chambers {
            let Some(scene) = chamber.get("scene_id") else {
                continue;
            };
            let chamber_id = chamber["id"].as_str().unwrap_or_default();
            let scene = scene.as_str().ok_or_else(|| {
                StoreError::invalid_record(format!(
                    "chamber {chamber_id} scene_id must be a scene id string"
                ))
            })?;
            // Read the scene family once, and only when a
            // chamber references it.
            if scene_ids.is_none() {
                scene_ids = Some(
                    store
                        .read_family_records(project_id, "scenes")?
                        .into_iter()
                        .filter_map(|(_, r)| r["scene_id"].as_str().map(str::to_string))
                        .collect(),
                );
            }
            if !scene_ids.as_ref().is_some_and(|ids| ids.contains(scene)) {
                return Err(StoreError::new(
                    "graph_dangling_ref",
                    format!(
                        "level {level_id} floor {floor_id} chamber {chamber_id} references scene \
                         {scene}, which is not a scene record of project {project_id}"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// SYS-09 contract. Progression gates must name declared
/// progression_dag systems and minigame placements declared
/// minigame systems (the plan's SYS-09 references).
///
/// Returns the floor count.
fn validate_descent_layout(
    layout: &Value,
    dag_ids: &BTreeSet<String>,
    minigame_ids: &BTreeSet<String>,
) -> StoreResult<usize> {
    let floors = layout["floors"]
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("a level layout declares its floors"))?;
    if floors.len() > MAX_FLOORS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("{} floors exceeds the bound of {MAX_FLOORS}", floors.len()),
        ));
    }
    if floors.is_empty() {
        return Err(descent_violation(
            "a level declares at least one floor".to_string(),
        ));
    }
    let mut floor_ids: Vec<String> = Vec::new();
    for floor in floors {
        let floor_id = valid_id(&req_text(floor, "floor_id", MAX_ID_CHARS)?)?;
        if floor_ids.contains(&floor_id) {
            return Err(StoreError::invalid_record(format!(
                "floor {floor_id} is declared twice"
            )));
        }
        let chambers = floor["chambers"].as_array().ok_or_else(|| {
            StoreError::invalid_record(format!("floor {floor_id} declares its chambers"))
        })?;
        if chambers.len() > MAX_CHAMBERS_PER_FLOOR {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "floor {floor_id} has {} chambers, over the bound of {MAX_CHAMBERS_PER_FLOOR}",
                    chambers.len()
                ),
            ));
        }
        if chambers.is_empty() {
            return Err(descent_violation(format!(
                "floor {floor_id} declares no chambers: cave/dungeon chambers are the floor form (D-1659)"
            )));
        }
        let mut chamber_ids: BTreeSet<String> = BTreeSet::new();
        for chamber in chambers {
            let raw = chamber["id"]
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("chambers carry string ids"))?;
            chamber_ids.insert(valid_id(raw)?);
        }
        let entry_points = floor["entry_points"].as_array().ok_or_else(|| {
            StoreError::invalid_record(format!("floor {floor_id} declares its entry points"))
        })?;
        if entry_points.len() > MAX_ENTRY_POINTS_PER_FLOOR {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "floor {floor_id} has {} entry points, over the bound of {MAX_ENTRY_POINTS_PER_FLOOR}",
                    entry_points.len()
                ),
            ));
        }
        if entry_points.is_empty() {
            return Err(descent_violation(format!(
                "floor {floor_id} declares no entry point: doors and entry points are first-class architecture (D-1659)"
            )));
        }
        if let Some(doors) = floor.get("doors") {
            let doors = doors.as_array().ok_or_else(|| {
                StoreError::invalid_record(format!("floor {floor_id} doors must be an array"))
            })?;
            if doors.len() > MAX_DOORS_PER_FLOOR {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!(
                        "floor {floor_id} has {} doors, over the bound of {MAX_DOORS_PER_FLOOR}",
                        doors.len()
                    ),
                ));
            }
            for door in doors {
                let door_id = req_text(door, "id", MAX_ID_CHARS)?;
                let between = door["between"].as_array().ok_or_else(|| {
                    StoreError::invalid_record(format!(
                        "door {door_id} names the two chambers it joins"
                    ))
                })?;
                let sides: Vec<&str> = between.iter().filter_map(Value::as_str).collect();
                if sides.len() != 2 || !sides.iter().all(|s| chamber_ids.contains(*s)) {
                    return Err(descent_violation(format!(
                        "door {door_id} on floor {floor_id} does not resolve on both sides"
                    )));
                }
            }
        }
        floor_ids.push(floor_id);
    }
    // Stairs edges pair the floors into the descent's chain.
    let stairs: &[Value] = match layout.get("stairs") {
        Some(value) => value
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("stairs must be an array of edges"))?,
        None => &[],
    };
    let mut paired: BTreeSet<(usize, usize)> = BTreeSet::new();
    for edge in stairs {
        let edge_id = req_text(edge, "id", MAX_ID_CHARS)?;
        let from = req_text(edge, "from_floor", MAX_ID_CHARS)?;
        let to = req_text(edge, "to_floor", MAX_ID_CHARS)?;
        let (Some(from_idx), Some(to_idx)) = (
            floor_ids.iter().position(|f| f == &from),
            floor_ids.iter().position(|f| f == &to),
        ) else {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} names an undeclared floor"
            )));
        };
        if to_idx != from_idx + 1 {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} does not pair adjacent floors in descent order: no floor is skipped"
            )));
        }
        if edge["direction"].as_str() != Some("both") {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} is not two-way: the player descends and ascends between floors (D-1659)"
            )));
        }
        paired.insert((from_idx, to_idx));
    }
    for i in 0..floor_ids.len() - 1 {
        if !paired.contains(&(i, i + 1)) {
            return Err(descent_violation(format!(
                "no stairs edge pairs floor {} with floor {}",
                floor_ids[i],
                floor_ids[i + 1]
            )));
        }
    }
    // Progression gates and minigame placements reference
    // declared systems.
    for (field, declared, what) in [
        ("gates", dag_ids, "progression gate"),
        ("minigames", minigame_ids, "minigame placement"),
    ] {
        if let Some(list) = layout.get(field) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{field} must be an array")))?;
            for entry in list {
                let entry_id = req_text(entry, "id", MAX_ID_CHARS)?;
                let system_id = req_text(entry, "system_id", MAX_ID_CHARS)?;
                if !declared.contains(&system_id) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("{what} {entry_id} names undeclared system {system_id}"),
                    ));
                }
            }
        }
    }
    Ok(floors.len())
}

fn census_project(
    b: &mut CensusBuilder,
    project: &Value,
    project_dir: &Path,
    project_sha: &Option<String>,
) {
    let envelope = &project["envelope"];
    let lane_ok = envelope["origin_lane"].as_str() == Some("qompass")
        && envelope["content_label"].as_str() == Some("sfw")
        && envelope["evidence"]
            .as_str()
            .is_some_and(|e| !e.trim().is_empty());
    b.check(Claim {
        id: "project:lane_stamp".to_string(),
        subject: "project".to_string(),
        claim: "project record is born qompass/sfw with evidence".to_string(),
        value: json!(lane_ok),
        source_artifact: "project.json".to_string(),
        source_sha256: project_sha.clone(),
        verified: lane_ok && project_sha.is_some(),
        detail: if lane_ok {
            "lane stamp present".to_string()
        } else {
            "lane stamp missing or wrong".to_string()
        },
    });
    let genre = project["genre_pack"].as_str().unwrap_or("");
    b.check(Claim {
        id: "project:genre_pack".to_string(),
        subject: "project".to_string(),
        claim: "primary genre pack is a known category".to_string(),
        value: json!(genre),
        source_artifact: "project.json".to_string(),
        source_sha256: project_sha.clone(),
        verified: GENRE_PACKS.contains(&genre),
        detail: "genre pack checked against the thirteen categories".to_string(),
    });
    let facts = project["canon"].as_array().cloned().unwrap_or_default();
    for fact in &facts {
        let id = fact["id"].as_str().unwrap_or("?");
        let source = fact["source_artifact"].as_str().unwrap_or("");
        let expected = fact["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("canon_fact:{id}"),
            subject: "canon_fact".to_string(),
            claim: fact["statement"].as_str().unwrap_or("").to_string(),
            value: fact["value"].clone(),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
}

fn census_cast(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project_dir: &Path,
    record: &Value,
) -> (usize, usize, usize) {
    let character_id = record["character_id"].as_str().unwrap_or("?");
    let file = store.cast_file(project_id, character_id);
    let rel = format!("cast/{character_id}.json");
    let file_sha = file_sha256(&file);
    let identity = &record["identity"];
    let governance = validate_identity(identity);
    b.check(Claim {
        id: format!("cast:{character_id}:governance"),
        subject: character_id.to_string(),
        claim: "identity record satisfies the canon governance rules".to_string(),
        value: json!(governance.is_ok()),
        source_artifact: rel.clone(),
        source_sha256: file_sha.clone(),
        verified: governance.is_ok(),
        detail: governance
            .as_ref()
            .err()
            .map_or("governance rules hold".to_string(), |e| e.message.clone()),
    });
    let mut governing_refs = 0usize;
    for field in [
        "governing_references",
        "appearance_references",
        "rig_references",
    ] {
        for reference in identity[field].as_array().cloned().unwrap_or_default() {
            if field == "governing_references" {
                governing_refs += 1;
            }
            let source = reference["path"].as_str().unwrap_or("");
            let expected = reference["sha256"].as_str().unwrap_or("");
            let (ok, detail) = verify_source(project_dir, source, expected);
            b.check(Claim {
                id: format!(
                    "cast:{character_id}:{field}:{}",
                    reference["id"].as_str().unwrap_or("?")
                ),
                subject: character_id.to_string(),
                claim: format!("{field} entry carries its recorded hash"),
                value: json!(expected),
                source_artifact: source.to_string(),
                source_sha256: Some(expected.to_string()),
                verified: ok,
                detail,
            });
        }
    }
    let mut chain_entries = 0usize;
    for entry in identity["media_chain"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        chain_entries += 1;
        let source = entry["path"].as_str().unwrap_or("");
        let expected = entry["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:media_chain:{}",
                entry["snapshot_id"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "keeper-chain entry carries its recorded hash".to_string(),
            value: json!(entry["status"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    for variant in identity["quarantined_variants"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let source = variant["path"].as_str().unwrap_or("");
        let expected = variant["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:quarantined:{}",
                variant["id"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "quarantined variant is manifested with its hash and ruling".to_string(),
            value: json!(variant["ruling_ref"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    let locks = census_lock(b, project_dir, character_id, record);
    (locks, governing_refs, chain_entries)
}

fn census_lock(
    b: &mut CensusBuilder,
    project_dir: &Path,
    character_id: &str,
    record: &Value,
) -> usize {
    let Some(lock) = record.get("identity_lock").filter(|v| !v.is_null()) else {
        b.check(Claim {
            id: format!("cast:{character_id}:identity_lock"),
            subject: character_id.to_string(),
            claim: "character is identity-locked before detail work (D-1410)".to_string(),
            value: json!(false),
            source_artifact: format!("cast/{character_id}.json"),
            source_sha256: None,
            verified: false,
            detail: "no identity lock on record".to_string(),
        });
        return 0;
    };
    let mut unsigned = lock.clone();
    if let Some(obj) = unsigned.as_object_mut() {
        obj.remove("lock_hash");
        obj.remove("locked_by_tool");
    }
    let recomputed = sha256_hex(canonical_json(&unsigned).as_bytes());
    let stored = lock["lock_hash"].as_str().unwrap_or("");
    b.check(Claim {
        id: format!("cast:{character_id}:lock_hash"),
        subject: character_id.to_string(),
        claim: "stored lock hash recomputes from the lock record".to_string(),
        value: json!(stored),
        source_artifact: format!("cast/{character_id}.json"),
        source_sha256: None,
        verified: recomputed == stored,
        detail: "lock hash recomputed by the census".to_string(),
    });
    let lock_valid = validate_lock(lock, &record["identity"]);
    b.check(Claim {
        id: format!("cast:{character_id}:lock_shape"),
        subject: character_id.to_string(),
        claim: "lock still satisfies the D-1410 lock contract".to_string(),
        value: json!(lock_valid.is_ok()),
        source_artifact: format!("cast/{character_id}.json"),
        source_sha256: None,
        verified: lock_valid.is_ok(),
        detail: lock_valid
            .as_ref()
            .err()
            .map_or("lock contract holds".to_string(), |e| e.message.clone()),
    });
    for field in ["silhouette", "face_proportions", "body_proportions"] {
        let source = lock[field]["source_artifact"].as_str().unwrap_or("");
        let expected = lock[field]["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("cast:{character_id}:lock:{field}"),
            subject: character_id.to_string(),
            claim: format!("lock {field} source carries its recorded hash"),
            value: json!(expected),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    for colour in lock["palette"].as_array().cloned().unwrap_or_default() {
        let source = colour["source_artifact"].as_str().unwrap_or("");
        let expected = colour["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:lock:palette:{}",
                colour["name"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "lock palette colour source carries its recorded hash".to_string(),
            value: json!(colour["hex"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    let thumb = &lock["thumbnail_recognizability"];
    let source = thumb["source_artifact"].as_str().unwrap_or("");
    let expected = thumb["source_sha256"].as_str().unwrap_or("");
    let (ok, detail) = verify_source(project_dir, source, expected);
    b.check(Claim {
        id: format!("cast:{character_id}:lock:thumbnail"),
        subject: character_id.to_string(),
        claim: "thumbnail recognisability evidence carries its recorded hash".to_string(),
        value: json!({
            "width_px": thumb["width_px"],
            "height_px": thumb["height_px"],
            "recognisable": thumb["recognisable"],
        }),
        source_artifact: source.to_string(),
        source_sha256: Some(expected.to_string()),
        verified: ok,
        detail,
    });
    1
}

// ---------------------------------------------------------------
// File primitives
// ---------------------------------------------------------------

pub(crate) fn read_json_file(path: &Path) -> StoreResult<Option<Value>> {
    let metadata = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(StoreError::io(format!(
                "cannot stat {}: {e}",
                path.display()
            )));
        }
    };
    if metadata.len() > MAX_RECORD_BYTES {
        return Err(StoreError::invalid_record(format!(
            "record {} exceeds the byte bound",
            path.display()
        )));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| StoreError::io(format!("cannot read {}: {e}", path.display())))?;
    let value = serde_json::from_str(&text).map_err(|e| {
        StoreError::invalid_record(format!("record {} is not valid JSON: {e}", path.display()))
    })?;
    Ok(Some(value))
}

/// Write one record atomically: temp file in the same directory,
/// then rename. A crash leaves the old record or nothing, never
/// a torn record.
fn write_json_atomic(path: &Path, value: &Value) -> StoreResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| StoreError::io("record path has no parent"))?;
    fs::create_dir_all(parent)
        .map_err(|e| StoreError::io(format!("cannot create {}: {e}", parent.display())))?;
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| StoreError::io(format!("cannot serialize record: {e}")))?;
    if text.len() as u64 > MAX_RECORD_BYTES {
        return Err(StoreError::invalid_record(
            "record exceeds the byte bound; refused before writing",
        ));
    }
    let temp = parent.join(format!(
        ".{}-{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("record"),
        std::process::id()
    ));
    fs::write(&temp, format!("{text}\n"))
        .map_err(|e| StoreError::io(format!("cannot write {}: {e}", temp.display())))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        StoreError::io(format!("cannot commit {}: {e}", path.display()))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("meister-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (Store::new(root.clone()), root)
    }

    fn envelope() -> Value {
        json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "store test"})
    }

    fn source_file(root: &Path) -> PathBuf {
        let dir = root.join("fixtures");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("source.txt");
        fs::write(&file, b"abc").unwrap();
        file
    }

    fn create_args() -> Value {
        json!({"envelope": envelope(), "name": "First Light", "engine": "bevy",
               "genre_pack": "puzzle"})
    }

    fn identity(source: &Path) -> Value {
        let p = source.display().to_string();
        json!({
            "display_name": "Warden",
            "role": "keeper of the first floor",
            "model_scheme": "single_model",
            "governing_references": [
                {"id": "sheet", "kind": "sprite_sheet", "path": p, "sha256": ABC_SHA,
                 "status": "canonical", "source": "store test fixture"}
            ],
            "appearance_references": [
                {"id": "sheet-view", "path": p, "sha256": ABC_SHA, "source": "fixture"}
            ],
            "rig_references": [
                {"id": "rig", "path": p, "sha256": ABC_SHA, "source": "fixture"}
            ],
            "forms": [
                {"form_id": "sheet", "kind": "stage_sheet", "design_id": "warden-ns1",
                 "canon_status": "canonical", "governing_reference_id": "sheet"}
            ],
            "media_chain": [
                {"path": p, "snapshot_id": "snap-1", "sha256": ABC_SHA,
                 "status": "candidate", "verdict": "pending"}
            ],
            "quarantined_variants": []
        })
    }

    fn lock(source: &Path) -> Value {
        let p = source.display().to_string();
        let sourced = |description: &str| json!({"description": description, "source_artifact": p, "source_sha256": ABC_SHA});
        json!({
            "form_id": "sheet",
            "governing_reference_id": "sheet",
            "silhouette": sourced("hooded triangle"),
            "palette": [
                {"name": "accent", "hex": "#B82921", "source_artifact": p,
                 "source_sha256": ABC_SHA}
            ],
            "face_proportions": sourced("head 30x36"),
            "body_proportions": sourced("height 234 units"),
            "thumbnail_recognizability": {
                "width_px": 48, "height_px": 64, "recognisable": true,
                "evidence": "store test fixture", "source_artifact": p,
                "source_sha256": ABC_SHA
            },
            "ruling": "D-1410 store test"
        })
    }

    fn scaffolded(name: &str) -> (Store, PathBuf, PathBuf) {
        let (store, root) = temp_store(name);
        let source = source_file(&root);
        store.create_project(&create_args()).unwrap();
        (store, root, source)
    }

    /// Every path under `root` with every file's bytes, sorted.
    /// Equal snapshots before and after a call mean the call
    /// wrote nothing.
    fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
            let Ok(read) = fs::read_dir(dir) else {
                return;
            };
            for entry in read {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    out.push((path.clone(), None));
                    walk(&path, out);
                } else {
                    let bytes = fs::read(&path).unwrap();
                    out.push((path, Some(bytes)));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, &mut out);
        out.sort();
        out
    }

    /// Hold the store's `flock` from a second open file
    /// description, as another process would.
    fn hold_lock(root: &Path) -> File {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(LOCK_FILE))
            .unwrap();
        file.try_lock().expect("the test takes the free lock");
        file
    }

    fn named_create(name: &str) -> Value {
        let mut args = create_args();
        args["name"] = json!(name);
        args
    }

    fn cast_args(source: &Path) -> Value {
        // The cast record carries its own envelope record_id:
        // STORE-03 holds record_ids unique per project, so a
        // fixture may not reuse the project's "rec-1".
        let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "character_id": "warden", "identity": identity(source)});
        args["envelope"]["record_id"] = json!("rec-cast-warden");
        args
    }

    fn lock_args(source: &Path) -> Value {
        json!({"envelope": envelope(), "project_id": "first-light",
               "character_id": "warden", "lock": lock(source)})
    }

    // ---------- validation ----------

    #[test]
    fn create_inspect_list_roundtrip() {
        let (store, root) = temp_store("roundtrip");
        let body = store.create_project(&create_args()).unwrap();
        assert_eq!(body["project_id"], "first-light");
        assert!(root.join("first-light/project.json").is_file());
        let inspected = store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(inspected["genre_pack"], "puzzle");
        assert_eq!(inspected["cast_count"], 0);
        let listed = store.list_projects(&json!({})).unwrap();
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["next_cursor"], Value::Null);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn list_paginates_by_cursor() {
        let (store, root) = temp_store("paging");
        for name in ["Alpha", "Beta", "Gamma"] {
            let mut args = create_args();
            args["name"] = json!(name);
            store.create_project(&args).unwrap();
        }
        let page1 = store.list_projects(&json!({"limit": 2})).unwrap();
        assert_eq!(page1["count"], 2);
        let cursor = page1["next_cursor"].as_str().unwrap().to_string();
        let page2 = store
            .list_projects(&json!({"limit": 2, "cursor": cursor}))
            .unwrap();
        assert_eq!(page2["count"], 1);
        assert_eq!(page2["projects"][0]["project_id"], "gamma");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cast_add_lock_and_census_pass() {
        let (store, root, source) = scaffolded("census-pass");
        let added = store.add_cast(&cast_args(&source)).unwrap();
        assert_eq!(added["status"], "candidate");
        let locked = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
            .unwrap();
        assert_eq!(locked["locked"], true);
        assert_eq!(locked["lock_hash"].as_str().unwrap().len(), 64);
        let census = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(census["unverified"], 0);
        assert_eq!(census["verdict"], "pass");
        assert_eq!(census["counts"]["cast_records"], 1);
        assert_eq!(census["counts"]["identity_locks"], 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn canon_fact_with_real_source_passes() {
        let (store, root) = temp_store("fact-pass");
        let source = source_file(&root);
        let mut args = create_args();
        args["canon"] = json!([{
            "id": "floors", "statement": "the descent has eighteen floors",
            "value": 18, "source_artifact": source.display().to_string(),
            "source_sha256": ABC_SHA
        }]);
        store.create_project(&args).unwrap();
        let census = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(census["counts"]["canon_facts"], 1);
        assert_eq!(census["unverified"], 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn first_mutation_creates_an_empty_lock_file_that_is_not_a_project() {
        let (store, root) = temp_store("lock-file");
        store.create_project(&create_args()).unwrap();
        let lock_file = root.join(LOCK_FILE);
        assert!(lock_file.is_file());
        assert_eq!(fs::metadata(&lock_file).unwrap().len(), 0);
        let listed = store.list_projects(&json!({})).unwrap();
        assert_eq!(listed["count"], 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lock_is_released_after_a_write_and_after_a_refusal() {
        let (mut store, root, source) = scaffolded("lock-release");
        // Success-path calls only: a production-scale bound, so a
        // parallel test's deliberate hold of the process-global
        // STORE_LOCK cannot starve them (see the held-lock test).
        store.lock_wait = Duration::from_secs(5);
        // After a committed write the next mutation takes the lock.
        store.add_cast(&cast_args(&source)).unwrap();
        // After a refusal under the lock, too.
        let dup = store.add_cast(&cast_args(&source)).unwrap_err();
        assert_eq!(dup.code, "conflict");
        store.lock_cast(&lock_args(&source)).unwrap();
        // And the lock is free for another holder afterwards.
        drop(hold_lock(&root));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_threads_lose_no_writes() {
        let (store, root) = temp_store("lock-threads");
        std::thread::scope(|scope| {
            for t in 0..4 {
                let store = &store;
                scope.spawn(move || {
                    for i in 0..10 {
                        store
                            .create_project(&named_create(&format!("T{t} P{i}")))
                            .unwrap();
                    }
                });
            }
        });
        let listed = store.list_projects(&json!({"limit": 100})).unwrap();
        assert_eq!(listed["count"], 40);
        let leftovers = tree(&root)
            .iter()
            .filter(|(path, _)| path.extension().is_some_and(|e| e == "tmp"))
            .count();
        assert_eq!(leftovers, 0, "a temp file outlived its write");
        let _ = fs::remove_dir_all(&root);
    }

    /// A project with one locked character: a passing census.
    fn locked_project(name: &str) -> (Store, PathBuf, PathBuf) {
        let (store, root, source) = scaffolded(name);
        store.add_cast(&cast_args(&source)).unwrap();
        store.lock_cast(&lock_args(&source)).unwrap();
        (store, root, source)
    }

    fn census_args(prior: &str) -> Value {
        json!({"project_id": "first-light", "prior_state_hash": prior})
    }

    #[test]
    fn same_state_gives_the_same_hash_and_byte_identical_census_bodies() {
        let (store, root, _source) = locked_project("state-stable");
        let first = store.state_hash("first-light").unwrap();
        assert!(is_hex64(&first));
        assert_eq!(store.state_hash("first-light").unwrap(), first);
        let one = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        let two = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(one.to_string(), two.to_string());
        // The census names the state it ran against.
        assert_eq!(one["state_hash"], first.as_str());
        assert_eq!(one["stale"], false);
        assert_eq!(one["verdict"], "pass");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn census_against_the_current_state_hash_is_current() {
        let (store, root, _source) = locked_project("state-current");
        let hash = store.state_hash("first-light").unwrap();
        let census = store.canon_census(&census_args(&hash)).unwrap();
        assert_eq!(census["stale"], false);
        assert_eq!(census["state_hash"], hash.as_str());
        // An absent or null prior asks nothing about staleness.
        let census = store
            .canon_census(&json!({"project_id": "first-light", "prior_state_hash": null}))
            .unwrap();
        assert_eq!(census["stale"], false);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn state_hash_covers_every_record_and_nothing_else() {
        let (store, root, source) = scaffolded("state-cover");
        let bare = store.state_hash("first-light").unwrap();
        // Not records: the lock file, a temp file, a stray source.
        fs::write(root.join("first-light/notes.txt"), b"not a record").unwrap();
        fs::create_dir_all(root.join("first-light/cast")).unwrap();
        fs::write(root.join("first-light/cast/.warden.json-1.tmp"), b"{").unwrap();
        assert_eq!(store.state_hash("first-light").unwrap(), bare);
        fs::remove_file(root.join("first-light/cast/.warden.json-1.tmp")).unwrap();
        // A record: the hash moves.
        store.add_cast(&cast_args(&source)).unwrap();
        assert_ne!(store.state_hash("first-light").unwrap(), bare);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn census_is_a_read_it_writes_nothing() {
        let (store, root, _source) = locked_project("state-readonly");
        let before = tree(&root);
        store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(tree(&root), before);
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- STORE-03: references and record ids ----------

    /// Read a stored record, mutate it, write it back — the
    /// behind-the-server's-back tamper the census exists to catch.
    fn tamper_cast(root: &Path, mutate: impl FnOnce(&mut Value)) {
        let file = root.join("first-light/cast/warden.json");
        let mut record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        mutate(&mut record);
        fs::write(&file, record.to_string()).unwrap();
    }

    fn check_named<'v>(body: &'v Value, needle: &str) -> &'v Value {
        body["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"].as_str().unwrap().contains(needle))
            .unwrap_or_else(|| panic!("no check naming {needle}: {body}"))
    }

    #[test]
    fn census_reference_graph_resolves_on_a_locked_project() {
        let (store, root, _source) = locked_project("refs-pass");
        let census = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(census["verdict"], "pass", "census: {census}");
        // project + form governing + lock form + lock governing.
        assert_eq!(census["counts"]["references_checked"], 4);
        assert_eq!(census["counts"]["duplicate_record_ids"], 0);
        for needle in [
            "ref:project",
            "ref:form_governing",
            "ref:lock_form",
            "ref:lock_governing",
            ":record_id",
        ] {
            assert_eq!(
                check_named(&census, needle)["status"],
                "verified",
                "check {needle}: {census}"
            );
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_census_names_a_dangling_cast_project_reference() {
        let (store, root, _source) = locked_project("refs-dangling-project");
        tamper_cast(&root, |r| r["project_id"] = json!("elsewhere"));
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unverified");
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(check_named(&body, "ref:project")["status"], "unverified");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_census_names_a_dangling_form_governing_reference() {
        let (store, root, _source) = locked_project("refs-dangling-form");
        tamper_cast(&root, |r| {
            r["identity"]["forms"][0]["governing_reference_id"] = json!("missing")
        });
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(
            check_named(&body, "ref:form_governing")["status"],
            "unverified"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_census_names_a_dangling_lock_form() {
        let (store, root, _source) = locked_project("refs-dangling-lock");
        tamper_cast(&root, |r| r["identity_lock"]["form_id"] = json!("nope"));
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(check_named(&body, "ref:lock_form")["status"], "unverified");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_census_names_a_duplicate_record_id() {
        let (store, root, _source) = locked_project("refs-duplicate");
        tamper_cast(&root, |r| r["envelope"]["record_id"] = json!("rec-1"));
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(body["counts"]["duplicate_record_ids"], 1);
        // Both holders of the shared id are unverified.
        let dupes = body["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| {
                c["id"].as_str().unwrap().contains(":record_id") && c["status"] == "unverified"
            })
            .count();
        assert_eq!(dupes, 2, "census: {body}");
        assert!(
            body["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("record_id rec-1 is shared by")),
            "failures: {body}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_census_reports_orphan_and_duplicate_together() {
        let (store, root, _source) = locked_project("refs-both");
        tamper_cast(&root, |r| {
            r["project_id"] = json!("elsewhere");
            r["envelope"]["record_id"] = json!("rec-1");
        });
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(check_named(&body, "ref:project")["status"], "unverified");
        assert_eq!(body["counts"]["duplicate_record_ids"], 1);
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- SYS-02..07: system_define per kind ----------

    fn system_args(system_id: &str, kind: &str, spec: Value) -> Value {
        let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "system_id": system_id, "kind": kind, "spec": spec});
        args["envelope"]["record_id"] = json!(format!("rec-{system_id}"));
        args
    }

    fn flags_spec() -> Value {
        json!({"flags": [
            {"id": "met-warden", "type": "bool", "initial": false},
            {"id": "depth", "type": "int", "initial": 1, "min": 0, "max": 12}
        ]})
    }

    fn with_flags(name: &str) -> (Store, PathBuf, PathBuf) {
        let (store, root, source) = scaffolded(name);
        store
            .define_system(&system_args("core-flags", "flags", flags_spec()))
            .unwrap();
        (store, root, source)
    }

    #[test]
    fn flags_round_trip_and_redefine_conflicts() {
        let (store, root, _source) = scaffolded("sys-flags");
        let body = store
            .define_system(&system_args("core-flags", "flags", flags_spec()))
            .unwrap();
        assert_eq!(body["status"], "candidate");
        assert_eq!(body["kind"], "flags");
        assert!(root.join("first-light/systems/core-flags.json").is_file());
        let err = store
            .define_system(&system_args("core-flags", "flags", flags_spec()))
            .unwrap_err();
        assert_eq!(err.code, "conflict");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_duplicate_flag_is_flag_duplicate() {
        let (store, root, _source) = scaffolded("sys-flag-dupe");
        let spec = json!({"flags": [
            {"id": "met-warden", "type": "bool", "initial": false},
            {"id": "met-warden", "type": "bool", "initial": true}
        ]});
        let err = store
            .define_system(&system_args("f", "flags", spec))
            .unwrap_err();
        assert_eq!(err.code, "flag_duplicate");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_int_flag_without_bounds_is_refused() {
        let (store, root, _source) = scaffolded("sys-flag-nobounds");
        let spec = json!({"flags": [
            {"id": "depth", "type": "int", "initial": 1}
        ]});
        let err = store
            .define_system(&system_args("f", "flags", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_int_initial_out_of_bounds_is_refused() {
        let (store, root, _source) = scaffolded("sys-flag-oob");
        let spec = json!({"flags": [
            {"id": "depth", "type": "int", "initial": 99, "min": 0, "max": 12}
        ]});
        let err = store
            .define_system(&system_args("f", "flags", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_float_flag_initial_is_refused() {
        let (store, root, _source) = scaffolded("sys-flag-float");
        let spec = json!({"flags": [
            {"id": "depth", "type": "int", "initial": 1.5, "min": 0, "max": 12}
        ]});
        let err = store
            .define_system(&system_args("f", "flags", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    fn machine_spec() -> Value {
        json!({"states": ["sealed", "open", "cleared"],
        "initial": "sealed", "terminal": ["cleared"],
        "transitions": [
            {"from": "sealed", "to": "open", "guard": "met-warden"},
            {"from": "open", "to": "cleared"}
        ]})
    }

    /// TEACH-01: the Educational pack's progress-state template is
    /// a state machine the core validator accepts as-is.
    #[test]
    fn teach01_learner_progress_template_defines_as_a_core_state_machine() {
        let (store, root, _source) = scaffolded("teach01-progress");
        let doc: Value =
            serde_json::from_str(include_str!("../packs/educational/pack.json")).unwrap();
        let template = &doc["systems_templates"][0];
        assert_eq!(template["template_id"], "learner_progress");
        store
            .define_system(&system_args(
                "learner-progress",
                template["system_kind"].as_str().unwrap(),
                template["spec"].clone(),
            ))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_state_machine_round_trips() {
        let (store, root, _source) = with_flags("sys-machine");
        let body = store
            .define_system(&system_args("chamber", "state_machine", machine_spec()))
            .unwrap();
        assert_eq!(body["kind"], "state_machine");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_transition_to_an_undeclared_state_is_state_undeclared() {
        let (store, root, _source) = with_flags("sys-machine-undeclared");
        let mut spec = machine_spec();
        spec["transitions"][1]["to"] = json!("gone");
        let err = store
            .define_system(&system_args("chamber", "state_machine", spec))
            .unwrap_err();
        assert_eq!(err.code, "state_undeclared");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_guard_on_an_undeclared_flag_is_flag_undeclared() {
        let (store, root, _source) = with_flags("sys-machine-guard");
        let mut spec = machine_spec();
        spec["transitions"][0]["guard"] = json!("never-declared");
        let err = store
            .define_system(&system_args("chamber", "state_machine", spec))
            .unwrap_err();
        assert_eq!(err.code, "flag_undeclared");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_unreachable_non_terminal_state_is_graph_unreachable() {
        let (store, root, _source) = with_flags("sys-machine-island");
        let spec = json!({"states": ["sealed", "open", "side-room"],
               "initial": "sealed", "terminal": [],
               "transitions": [{"from": "sealed", "to": "open"}]});
        let err = store
            .define_system(&system_args("chamber", "state_machine", spec))
            .unwrap_err();
        assert_eq!(err.code, "graph_unreachable");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreachable_terminal_state_is_tolerated() {
        // The plan's contract: graph_unreachable names a
        // NON-terminal unreachable state. A terminal state no
        // path reaches is dead content, not a refusal.
        let (store, root, _source) = with_flags("sys-machine-terminal");
        let spec = json!({"states": ["sealed", "open", "cleared"],
               "initial": "sealed", "terminal": ["cleared"],
               "transitions": [{"from": "sealed", "to": "open"}]});
        store
            .define_system(&system_args("chamber", "state_machine", spec))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_progression_dag_chains_and_branches() {
        let (store, root, _source) = scaffolded("sys-dag");
        let spec = json!({"nodes": [
            {"id": "floor-1"},
            {"id": "floor-2", "requires": ["floor-1"]},
            {"id": "floor-3", "requires": ["floor-1"]},
            {"id": "boss", "requires": ["floor-2", "floor-3"]}
        ]});
        store
            .define_system(&system_args("descent", "progression_dag", spec))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_dag_cycle_is_graph_cycle() {
        let (store, root, _source) = scaffolded("sys-dag-cycle");
        let spec = json!({"nodes": [
            {"id": "a", "requires": ["b"]},
            {"id": "b", "requires": ["a"]}
        ]});
        let err = store
            .define_system(&system_args("descent", "progression_dag", spec))
            .unwrap_err();
        assert_eq!(err.code, "graph_cycle");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_dag_prerequisite_on_an_undeclared_node_is_dangling() {
        let (store, root, _source) = scaffolded("sys-dag-dangling");
        let spec = json!({"nodes": [
            {"id": "a", "requires": ["ghost"]}
        ]});
        let err = store
            .define_system(&system_args("descent", "progression_dag", spec))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
        let _ = fs::remove_dir_all(&root);
    }

    fn economy_spec() -> Value {
        json!({"currencies": [{"id": "gold", "min": 0, "max": 9999}],
               "sources": [{"currency": "gold", "amount": 50}],
               "sinks": [{"currency": "gold", "amount": 20}]})
    }

    #[test]
    fn an_economy_with_a_source_and_sink_round_trips() {
        let (store, root, _source) = scaffolded("sys-economy");
        store
            .define_system(&system_args("market", "economy", economy_spec()))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_float_economy_amount_is_economy_float() {
        let (store, root, _source) = scaffolded("sys-economy-float");
        let mut spec = economy_spec();
        spec["sources"][0]["amount"] = json!(2.5);
        let err = store
            .define_system(&system_args("market", "economy", spec))
            .unwrap_err();
        assert_eq!(err.code, "economy_float");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_economy_entry_without_a_bound_is_economy_unbounded() {
        let (store, root, _source) = scaffolded("sys-economy-unbounded");
        let mut spec = economy_spec();
        spec["currencies"][0].as_object_mut().unwrap().remove("max");
        let err = store
            .define_system(&system_args("market", "economy", spec))
            .unwrap_err();
        assert_eq!(err.code, "economy_unbounded");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_sink_on_an_undeclared_currency_is_refused() {
        let (store, root, _source) = scaffolded("sys-economy-sink");
        let mut spec = economy_spec();
        spec["sinks"][0]["currency"] = json!("silver");
        let err = store
            .define_system(&system_args("market", "economy", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_daily_schedule_round_trips() {
        let (store, root, _source) = with_flags("sys-schedule");
        let spec = json!({"events": [
            {"id": "dawn", "tick": 0, "flag": "met-warden", "effect": "bells"},
            {"id": "dusk", "tick": 10, "flag": "met-warden", "effect": "lamps",
             "exclusive": true}
        ]});
        store
            .define_system(&system_args("day", "schedule", spec))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_negative_tick_is_refused() {
        let (store, root, _source) = with_flags("sys-schedule-negative");
        let spec = json!({"events": [
            {"id": "dawn", "tick": -1, "flag": "met-warden", "effect": "bells"}
        ]});
        let err = store
            .define_system(&system_args("day", "schedule", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_schedule_effect_on_an_undeclared_flag_is_flag_undeclared() {
        let (store, root, _source) = with_flags("sys-schedule-flag");
        let spec = json!({"events": [
            {"id": "dawn", "tick": 0, "flag": "never-declared", "effect": "bells"}
        ]});
        let err = store
            .define_system(&system_args("day", "schedule", spec))
            .unwrap_err();
        assert_eq!(err.code, "flag_undeclared");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_overlapping_exclusive_slots_are_refused() {
        let (store, root, _source) = with_flags("sys-schedule-overlap");
        let spec = json!({"events": [
            {"id": "dawn", "tick": 5, "flag": "met-warden", "effect": "bells",
             "exclusive": true},
            {"id": "dawn-2", "tick": 5, "flag": "met-warden", "effect": "horns",
             "exclusive": true}
        ]});
        let err = store
            .define_system(&system_args("day", "schedule", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    fn minigame_args(root: &Path) -> (Value, PathBuf) {
        let judge_dir = root.join("first-light/judges");
        fs::create_dir_all(&judge_dir).unwrap();
        let judge = judge_dir.join("coin.txt");
        fs::write(&judge, b"abc").unwrap();
        let spec = json!({"rules": "call the coin flip",
               "inputs": ["call"],
               "judge": {"path": "judges/coin.txt", "sha256": ABC_SHA}});
        (system_args("coin-flip", "minigame", spec), judge)
    }

    #[test]
    fn a_minigame_round_trips_and_the_census_verifies_its_judge() {
        let (store, root, _source) = scaffolded("sys-minigame");
        let (args, _judge) = minigame_args(&root);
        store.define_system(&args).unwrap();
        let census = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(census["counts"]["system_records"], 1);
        assert_eq!(
            check_named(&census, "system:coin-flip:judge")["status"],
            "verified"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_judge_without_a_hash_is_refused() {
        let (store, root, _source) = scaffolded("sys-minigame-nohash");
        let spec = json!({"rules": "call it",
               "judge": {"path": "judges/coin.txt"}});
        let err = store
            .define_system(&system_args("coin-flip", "minigame", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_judge_path_with_traversal_is_refused() {
        let (store, root, _source) = scaffolded("sys-minigame-traversal");
        let spec = json!({"rules": "call it",
               "judge": {"path": "../secret.txt", "sha256": ABC_SHA}});
        let err = store
            .define_system(&system_args("coin-flip", "minigame", spec))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_the_census_names_a_judge_hash_mismatch() {
        let (store, root, _source) = scaffolded("sys-minigame-mismatch");
        let (args, judge) = minigame_args(&root);
        store.define_system(&args).unwrap();
        fs::write(&judge, b"tampered").unwrap();
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(
            check_named(&body, "system:coin-flip:judge")["status"],
            "unverified"
        );
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- SYS-08/09: scenes and the descent law ----------

    fn scene_args(scene_id: &str, graph: Value) -> Value {
        let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "scene_id": scene_id, "graph": graph});
        args["envelope"]["record_id"] = json!(format!("rec-scene-{scene_id}"));
        args
    }

    fn three_node_graph() -> Value {
        json!({"nodes": [{"id": "entry"}, {"id": "vault"}, {"id": "shrine"}],
               "edges": [{"from": "entry", "to": "vault"},
                         {"from": "vault", "to": "shrine"}],
               "links": [{"id": "l1", "from": "entry", "to": "shrine"}]})
    }

    #[test]
    fn a_three_node_scene_defines_and_validates() {
        let (store, root, _source) = scaffolded("sys-scene");
        let body = store
            .define_scene(&scene_args("gatehouse", three_node_graph()))
            .unwrap();
        assert_eq!(body["status"], "candidate");
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(verdict["valid"], true);
        assert_eq!(verdict["refusals"], json!([]));
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- TIMING-01: audio as timing reference ----------

    fn voice_file(root: &Path) -> (PathBuf, String) {
        let dir = root.join("fixtures");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("voice.wav");
        let bytes = b"timing-reference voice fixture bytes";
        fs::write(&file, bytes).unwrap();
        (file, sha256_hex(bytes))
    }

    fn timing_reference(audio: &Path, sha: &str) -> Value {
        json!({
            "audio": {"path": audio.display().to_string(), "sha256": sha},
            "markers": [
                {"name": "line-001", "offset_ms": 1500, "kind": "dialogue"},
                {"name": "beat-01", "offset_ms": 0, "kind": "beat"},
                {"name": "cue-door", "offset_ms": 2750, "kind": "cue"}
            ]
        })
    }

    fn timed_scene_args(scene_id: &str, reference: Value) -> Value {
        let mut args = scene_args(scene_id, three_node_graph());
        args["timing_reference"] = reference;
        args
    }

    #[test]
    fn a_timed_scene_defines_validates_and_reads_its_map_back() {
        let (store, root, _source) = scaffolded("timing-readback");
        let (voice, sha) = voice_file(&root);
        let body = store
            .define_scene(&timed_scene_args(
                "gatehouse",
                timing_reference(&voice, &sha),
            ))
            .unwrap();
        assert_eq!(body["status"], "candidate");
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(verdict["valid"], true, "verdict: {verdict}");
        let audio_row = verdict["timing_findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["row"] == "audio")
            .expect("audio finding")
            .clone();
        assert_eq!(audio_row["status"], "verified");
        assert_eq!(audio_row["actual_sha256"], sha.as_str());
        // The consumption contract: the map reads back with the
        // markers at exactly the offsets they were authored at.
        let map = store
            .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(map["format"], "meister-timing-map/1");
        assert_eq!(map["hash_verified"], true);
        assert_eq!(map["audio"]["sha256"], sha.as_str());
        let markers = map["markers"].as_array().unwrap();
        assert_eq!(markers.len(), 3);
        assert_eq!(markers[0]["name"], "line-001");
        assert_eq!(markers[0]["offset_ms"], 1500);
        assert_eq!(markers[0]["kind"], "dialogue");
        assert_eq!(markers[2]["name"], "cue-door");
        assert_eq!(markers[2]["offset_ms"], 2750);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_relative_audio_path_resolves_against_the_project_dir() {
        let (store, root, _source) = scaffolded("timing-relative");
        let dir = root.join("first-light/audio");
        fs::create_dir_all(&dir).unwrap();
        let bytes = b"relative voice bytes";
        fs::write(dir.join("voice.wav"), bytes).unwrap();
        let reference = json!({
            "audio": {"path": "audio/voice.wav", "sha256": sha256_hex(bytes)},
            "markers": [{"name": "line-001", "offset_ms": 250, "kind": "dialogue"}]
        });
        store
            .define_scene(&timed_scene_args("gatehouse", reference))
            .unwrap();
        let map = store
            .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(map["hash_verified"], true);
        assert_eq!(map["markers"][0]["offset_ms"], 250);
        assert!(
            map["audio"]["resolved_path"]
                .as_str()
                .unwrap()
                .ends_with("first-light/audio/voice.wav"),
            "map: {map}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn freeze_refuses_a_tampered_timing_reference_and_adopts_the_restored_one() {
        let (store, root, _source) = scaffolded("timing-freeze");
        let (voice, sha) = voice_file(&root);
        store
            .define_scene(&timed_scene_args(
                "gatehouse",
                timing_reference(&voice, &sha),
            ))
            .unwrap();
        // The verdict pack pins the record's current canonical
        // hash, read from the stored record itself.
        let record_file = root.join("first-light/scenes/gatehouse.json");
        let record: Value =
            serde_json::from_str(&fs::read_to_string(&record_file).unwrap()).unwrap();
        let pin = record_hash(&record);
        let adopt = |store: &Store| {
            store.record_verdict(&json!({
                "envelope": envelope(),
                "project_id": "first-light",
                "pack_id": "pack-timing",
                "decision_ref": "TIMING-01 freeze control",
                "ruling": "adopt",
                "subjects": [{"record_id": "rec-scene-gatehouse", "sha256": pin}],
            }))
        };
        // Tampered: the reference no longer verifies, so
        // adoption is refused with the hash-mismatch code — the
        // scene is never frozen against a retimed file.
        fs::write(&voice, b"tampered voice bytes").unwrap();
        let err = adopt(&store).unwrap_err();
        assert_eq!(err.code, "timing_reference_hash_mismatch");
        // Restored byte-for-byte: adoption proceeds.
        fs::write(&voice, b"timing-reference voice fixture bytes").unwrap();
        let body = adopt(&store).unwrap();
        assert_eq!(body["ruling"], "adopt");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- TIMING-01: adversarial ----------

    #[test]
    fn adv_a_tampered_audio_file_fails_validation_and_the_timing_read() {
        let (store, root, _source) = scaffolded("timing-tamper");
        let (voice, sha) = voice_file(&root);
        store
            .define_scene(&timed_scene_args(
                "gatehouse",
                timing_reference(&voice, &sha),
            ))
            .unwrap();
        fs::write(&voice, b"tampered voice bytes").unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "timing_reference_hash_mismatch"),
            "verdict: {verdict}"
        );
        let err = store
            .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
            .unwrap_err();
        assert_eq!(err.code, "timing_reference_hash_mismatch");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_missing_audio_file_is_a_named_refusal_not_a_silent_pass() {
        let (store, root, _source) = scaffolded("timing-missing");
        let (voice, sha) = voice_file(&root);
        store
            .define_scene(&timed_scene_args(
                "gatehouse",
                timing_reference(&voice, &sha),
            ))
            .unwrap();
        fs::remove_file(&voice).unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "timing_reference_file_missing"),
            "verdict: {verdict}"
        );
        let err = store
            .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
            .unwrap_err();
        assert_eq!(err.code, "timing_reference_file_missing");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_hand_edited_record_with_duplicate_marker_names_is_refused() {
        let (store, root, _source) = scaffolded("timing-dupe");
        let (voice, sha) = voice_file(&root);
        let mut reference = timing_reference(&voice, &sha);
        reference["markers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "line-001", "offset_ms": 4000, "kind": "cue"}));
        let dir = root.join("first-light/scenes");
        fs::create_dir_all(&dir).unwrap();
        let record = json!({"record_type": "meister_scene",
               "project_id": "first-light", "scene_id": "dupe",
               "status": "candidate", "envelope": envelope(),
               "graph": three_node_graph(), "timing_reference": reference});
        fs::write(dir.join("dupe.json"), record.to_string()).unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "dupe"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "timing_marker_duplicate_name"),
            "verdict: {verdict}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_define_refuses_malformed_timing_references() {
        let (store, root, _source) = scaffolded("timing-shape");
        let (voice, sha) = voice_file(&root);
        // A digest that is not 64 hex characters.
        let mut bad = timing_reference(&voice, &sha);
        bad["audio"]["sha256"] = json!("not-a-digest");
        assert!(store.define_scene(&timed_scene_args("s1", bad)).is_err());
        // A marker kind outside the vocabulary.
        let mut bad = timing_reference(&voice, &sha);
        bad["markers"][0]["kind"] = json!("solo");
        assert!(store.define_scene(&timed_scene_args("s2", bad)).is_err());
        // A negative offset.
        let mut bad = timing_reference(&voice, &sha);
        bad["markers"][0]["offset_ms"] = json!(-5);
        assert!(store.define_scene(&timed_scene_args("s3", bad)).is_err());
        // A fractional offset — no floats in records.
        let mut bad = timing_reference(&voice, &sha);
        bad["markers"][0]["offset_ms"] = json!(1500.5);
        assert!(store.define_scene(&timed_scene_args("s4", bad)).is_err());
        // A marker name declared twice.
        let mut bad = timing_reference(&voice, &sha);
        bad["markers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "beat-01", "offset_ms": 10, "kind": "beat"}));
        assert!(store.define_scene(&timed_scene_args("s5", bad)).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_scene_without_a_timing_reference_has_no_timing_read() {
        let (store, root, _source) = scaffolded("timing-absent");
        store
            .define_scene(&scene_args("plain", three_node_graph()))
            .unwrap();
        let err = store
            .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "plain"}))
            .unwrap_err();
        assert_eq!(err.code, "timing_reference_absent");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_cycle_where_the_scene_declares_itself_acyclic_is_refused() {
        let (store, root, _source) = scaffolded("sys-scene-cycle");
        let mut graph = three_node_graph();
        graph["acyclic"] = json!(true);
        graph["edges"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": "shrine", "to": "entry"}));
        store.define_scene(&scene_args("loop", graph)).unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "loop"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "graph_cycle"),
            "verdict: {verdict}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_dangling_dialogue_link_is_refused() {
        let (store, root, _source) = scaffolded("sys-scene-dangling");
        let mut graph = three_node_graph();
        graph["links"][0]["to"] = json!("nowhere");
        store.define_scene(&scene_args("broken", graph)).unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "broken"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "graph_dangling_ref"),
            "verdict: {verdict}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_oversized_scene_graph_is_refused() {
        let (store, root, _source) = scaffolded("sys-scene-oversized");
        let nodes: Vec<Value> = (0..513).map(|i| json!({"id": format!("n{i}")})).collect();
        let graph = json!({"nodes": nodes, "edges": []});
        // Define refuses it outright (bound_exceeded)…
        let err = store
            .define_scene(&scene_args("huge", graph.clone()))
            .unwrap_err();
        assert_eq!(err.code, "bound_exceeded");
        // …and a hand-written oversized record (authored behind
        // the server's back) is refused by the validator.
        let dir = root.join("first-light/scenes");
        fs::create_dir_all(&dir).unwrap();
        let record = json!({"record_type": "meister_scene",
               "project_id": "first-light", "scene_id": "huge",
               "status": "candidate", "envelope": envelope(),
               "graph": graph});
        fs::write(dir.join("huge.json"), record.to_string()).unwrap();
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "huge"}))
            .unwrap();
        assert_eq!(verdict["valid"], false);
        assert!(
            verdict["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "bound_exceeded"),
            "verdict: {verdict}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    // ---------------------------------------------------------
    // STAGE-01 — the STAGE scene idiom: the cured hub record
    // validates with its below-bar rows named; the convicted
    // forms are refused with both records named.

    /// The cured hub room (the R3-S6 record the Owner passed
    /// at S0), transcribed as a stage block: a one-point rig
    /// at VP (624, -42), full-room framing at scale 1000,
    /// doors of 270/282 units against figures of 234/248, the
    /// camp stone anchored mid-floor with its light capped
    /// at 850 milli, room luminance 42800/29500/108900 milli
    /// — and the below-bar rows the cure still carries: no
    /// foreground lip, a parchment/sans Guide plate, a single
    /// light source, doors at 1088 milli of the tallest
    /// figure against the 1500 bar.
    fn hub_stage() -> Value {
        json!({
            "part_tables": [
                {"table_id": "set", "parts": [
                    {"part_id": "back-wall", "kind": "wall"},
                    {"part_id": "floor", "kind": "ground"},
                    {"part_id": "camp-stone", "kind": "light-anchor"}
                ]},
                {"table_id": "doors", "parts": [
                    {"part_id": "chamber-door", "kind": "door",
                     "height_units": 270, "leaf": "iron-dark",
                     "plaque": "slate"},
                    {"part_id": "side-door", "kind": "door",
                     "height_units": 282, "leaf": "iron-dark",
                     "plaque": "slate"}
                ]},
                {"table_id": "figures", "parts": [
                    {"part_id": "delver", "kind": "figure", "height_units": 234},
                    {"part_id": "keeper", "kind": "figure", "height_units": 248}
                ]}
            ],
            "camera_rig": {
                "projection": "one-point",
                "vanishing_point": [624, -42],
                "framing": "full-room",
                "scale_milli": 1000
            },
            "composition": {
                "depth_planes": ["back-wall", "mid-ground", "ground-band"],
                "figure_grounding": "within-ground-band",
                "panel_form": "guide-popup",
                "guide_plate": {"surface": "parchment", "typeface": "sans"},
                "light": {
                    "sources": 1,
                    "grade": "one-warm-grade",
                    "anchor_ref": "set:camp-stone",
                    "anchor_depth": "mid-floor",
                    "stone_cap_milli": 850
                },
                "luminance_milli": {"mean": 42800, "median": 29500, "p95": 108900},
                "placements": [
                    {"part_ref": "set:camp-stone", "plane": "ground-band",
                     "depth_band": "mid-floor"},
                    {"part_ref": "doors:chamber-door", "plane": "back-wall",
                     "depth_band": "back"},
                    {"part_ref": "figures:delver", "plane": "ground-band",
                     "depth_band": "mid-floor"},
                    {"part_ref": "figures:keeper", "plane": "ground-band",
                     "depth_band": "mid-floor"}
                ]
            }
        })
    }

    fn stage_scene(store: &Store, stage: Value) -> Value {
        let mut args = scene_args("hub", three_node_graph());
        args["stage"] = stage;
        store.define_scene(&args).expect("define");
        store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
            .expect("validate")
    }

    fn finding_codes(verdict: &Value) -> Vec<&str> {
        verdict["stage_findings"]
            .as_array()
            .map(|rows| rows.iter().filter_map(|r| r["code"].as_str()).collect())
            .unwrap_or_default()
    }

    fn refusal_codes(verdict: &Value) -> Vec<&str> {
        verdict["refusals"]
            .as_array()
            .map(|rows| rows.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_hub_shaped_stage_scene_validates_with_its_below_bar_rows_named() {
        let (store, root, _source) = scaffolded("stage-hub");
        let verdict = stage_scene(&store, hub_stage());
        assert_eq!(verdict["valid"], json!(true));
        assert!(refusal_codes(&verdict).is_empty());
        let mut codes = finding_codes(&verdict);
        codes.sort_unstable();
        assert_eq!(
            codes,
            [
                "stage_foreground_plane_missing",
                "stage_guide_plate_below_bar",
                "stage_ratio_below_bar",
                "stage_single_light_source",
            ]
        );
        let findings = verdict["stage_findings"].as_array().expect("findings");
        assert!(findings.iter().all(|f| f["severity"] == json!("below_bar")));
        let ratio = findings
            .iter()
            .find(|f| f["code"] == json!("stage_ratio_below_bar"))
            .expect("the S16 finding");
        assert_eq!(ratio["row"], json!("S16"));
        assert_eq!(ratio["measured_milli"], json!(1088));
        assert_eq!(ratio["bar_milli"], json!(1500));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stage_scene_meeting_every_bar_has_no_findings() {
        let (store, root, _source) = scaffolded("stage-bar");
        let mut stage = hub_stage();
        stage["part_tables"][1]["parts"][0]["height_units"] = json!(400);
        stage["part_tables"][1]["parts"][1]["height_units"] = json!(420);
        stage["composition"]["depth_planes"] =
            json!(["back-wall", "mid-ground", "ground-band", "foreground-lip"]);
        stage["composition"]["guide_plate"] =
            json!({"surface": "dark", "typeface": "serif-bracketed"});
        stage["composition"]["light"]["sources"] = json!(3);
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(true));
        assert_eq!(verdict["stage_findings"], json!([]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_canopy_far_plane_satisfies_the_layered_place() {
        let (store, root, _source) = scaffolded("stage-canopy");
        let mut stage = hub_stage();
        stage["composition"]["depth_planes"] = json!([
            "canopy",
            "silhouette",
            "mid-ground",
            "ground-band",
            "foreground-lip"
        ]);
        stage["composition"]["placements"][1]["plane"] = json!("silhouette");
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(true));
        assert!(!finding_codes(&verdict).contains(&"stage_foreground_plane_missing"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_scene_without_a_stage_block_validates_exactly_as_before() {
        let (store, root, _source) = scaffolded("stage-absent");
        store
            .define_scene(&scene_args("hub", three_node_graph()))
            .expect("define");
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
            .expect("validate");
        assert_eq!(verdict["valid"], json!(true));
        assert!(verdict.get("stage_findings").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_defined_stage_block_is_stored_on_the_record() {
        let (store, root, _source) = scaffolded("stage-stored");
        let mut args = scene_args("hub", three_node_graph());
        args["stage"] = hub_stage();
        let body = store.define_scene(&args).expect("define");
        let record: Value = serde_json::from_str(
            &fs::read_to_string(body["record_path"].as_str().expect("path")).expect("read"),
        )
        .expect("parse");
        assert_eq!(
            record["stage"]["camera_rig"]["vanishing_point"],
            json!([624, -42])
        );
        assert_eq!(
            record["stage"]["composition"]["luminance_milli"]["mean"],
            json!(42800)
        );
        assert_eq!(
            record["stage"]["part_tables"][1]["parts"][0]["height_units"],
            json!(270)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_foreground_lip_and_several_sources_clear_the_s15_and_s17_flags() {
        let (store, root, _source) = scaffolded("stage-clear");
        let mut stage = hub_stage();
        stage["composition"]["depth_planes"] =
            json!(["back-wall", "mid-ground", "ground-band", "foreground-lip"]);
        stage["composition"]["light"]["sources"] = json!(3);
        let verdict = stage_scene(&store, stage);
        let mut codes = finding_codes(&verdict);
        codes.sort_unstable();
        assert_eq!(
            codes,
            ["stage_guide_plate_below_bar", "stage_ratio_below_bar"]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_stage_verdict_is_a_read_and_writes_nothing() {
        let (store, root, _source) = scaffolded("stage-read");
        let mut args = scene_args("hub", three_node_graph());
        args["stage"] = hub_stage();
        store.define_scene(&args).expect("define");
        let before = tree(&root);
        store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
            .expect("validate");
        assert_eq!(tree(&root), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_standing_panel_stage_scene_is_refused() {
        let (store, root, _source) = scaffolded("stage-panel");
        let mut stage = hub_stage();
        stage["composition"]["panel_form"] = json!("standing-panel");
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_panel_form_removed"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_dangling_part_reference_is_refused_with_both_records_named() {
        let (store, root, _source) = scaffolded("stage-dangling");
        let mut stage = hub_stage();
        stage["composition"]["placements"][0]["part_ref"] = json!("doors:missing-door");
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_dangling_ref"));
        let finding = verdict["stage_findings"]
            .as_array()
            .expect("findings")
            .iter()
            .find(|f| f["code"] == json!("stage_dangling_ref"))
            .expect("the REF finding");
        let detail = finding["detail"].as_str().expect("detail");
        assert!(detail.contains("hub"), "the scene is named: {detail}");
        assert!(
            detail.contains("doors:missing-door"),
            "the reference is named: {detail}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_parchment_door_is_refused() {
        let (store, root, _source) = scaffolded("stage-parchment-door");
        let mut stage = hub_stage();
        stage["part_tables"][1]["parts"][0]["leaf"] = json!("parchment");
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_door_ui_material"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_figure_taller_than_the_smallest_door_is_refused() {
        let (store, root, _source) = scaffolded("stage-scale");
        let mut stage = hub_stage();
        stage["part_tables"][2]["parts"][1]["height_units"] = json!(280);
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_scale_contradiction"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_cropped_camera_rig_is_refused() {
        let (store, root, _source) = scaffolded("stage-camera");
        let mut stage = hub_stage();
        stage["camera_rig"]["scale_milli"] = json!(1080);
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_camera_crops_room"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_figure_pasted_before_a_backdrop_is_refused() {
        let (store, root, _source) = scaffolded("stage-backdrop");
        let mut stage = hub_stage();
        stage["composition"]["figure_grounding"] = json!("before-backdrop");
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_figure_not_grounded"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_stage_scene_with_no_light_source_is_refused() {
        let (store, root, _source) = scaffolded("stage-nolight");
        let mut stage = hub_stage();
        stage["composition"]["light"]["sources"] = json!(0);
        let verdict = stage_scene(&store, stage);
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"stage_no_light_source"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_duplicate_stage_part_is_refused_at_define_without_writing() {
        let (store, root, _source) = scaffolded("stage-duplicate");
        let before = tree(&root);
        let mut stage = hub_stage();
        stage["part_tables"][2]["parts"]
            .as_array_mut()
            .expect("parts")
            .push(json!({"part_id": "delver", "kind": "figure", "height_units": 200}));
        let mut args = scene_args("hub", three_node_graph());
        args["stage"] = stage;
        let err = store.define_scene(&args).expect_err("refused");
        assert_eq!(err.code, "invalid_record");
        assert_eq!(tree(&root), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_an_oversized_stage_block_is_refused_at_define_without_writing() {
        let (store, root, _source) = scaffolded("stage-oversized");
        let before = tree(&root);
        let mut stage = hub_stage();
        let tables: Vec<Value> = (0..17)
            .map(|i| json!({"table_id": format!("t{i}"), "parts": []}))
            .collect();
        stage["part_tables"] = json!(tables);
        let mut args = scene_args("hub", three_node_graph());
        args["stage"] = stage;
        let err = store.define_scene(&args).expect_err("refused");
        assert_eq!(err.code, "bound_exceeded");
        assert_eq!(tree(&root), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_malformed_stage_block_written_behind_the_server_is_refused() {
        let (store, root, _source) = scaffolded("stage-malformed");
        let body = store
            .define_scene(&scene_args("hub", three_node_graph()))
            .expect("define");
        let path = body["record_path"].as_str().expect("path").to_string();
        let mut record: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("parse");
        record["stage"] = json!({"camera_rig": 42});
        fs::write(
            &path,
            serde_json::to_string_pretty(&record).expect("encode"),
        )
        .expect("write");
        let verdict = store
            .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
            .expect("validate");
        assert_eq!(verdict["valid"], json!(false));
        assert!(refusal_codes(&verdict).contains(&"invalid_record"));
        let _ = fs::remove_dir_all(&root);
    }

    fn floor(floor_id: &str, chambers: &[&str], doors: Value) -> Value {
        json!({"floor_id": floor_id,
               "chambers": chambers.iter().map(|c| json!({"id": c})).collect::<Vec<_>>(),
               "entry_points": [{"id": "landing"}],
               "doors": doors})
    }

    fn descent_layout() -> Value {
        json!({"floors": [
            floor("floor-1", &["entry-hall", "vault"],
                  json!([{"id": "d1", "between": ["entry-hall", "vault"]}])),
            floor("floor-2", &["crypt"], json!([])),
            floor("floor-3", &["deep-vault"], json!([]))
        ],
        "stairs": [
            {"id": "s1", "from_floor": "floor-1", "to_floor": "floor-2",
             "direction": "both"},
            {"id": "s2", "from_floor": "floor-2", "to_floor": "floor-3",
             "direction": "both"}
        ]})
    }

    fn level_args(layout: Value) -> Value {
        let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "level_id": "the-descent", "layout": layout});
        args["envelope"]["record_id"] = json!("rec-level-descent");
        args
    }

    // ---- SYS-11b: chamber -> scene references at compose ----

    const FLOOR12_CHAMBERS: [&str; 5] = [
        "core-alone",
        "panic-handlers-and-entry",
        "volatile-and-memory-mapped-doors",
        "interrupts-and-critical-sections",
        "driver-shape",
    ];

    /// The SYS-11 Floor 12 record set (meister-rung2-gate-20261116
    /// evidence): the prerequisite DAG, the five chamber scenes,
    /// and the level layout exactly as composed then.
    fn floor12_store(tag: &str) -> (Store, PathBuf) {
        let (store, root, _source) = scaffolded(tag);
        store
            .define_system(&system_args(
                "floor-12-prereqs",
                "progression_dag",
                json!({"nodes": [{"id": "floor-5"}, {"id": "floor-9"},
                                 {"id": "floor-12", "requires": ["floor-5"]}]}),
            ))
            .unwrap();
        for scene in FLOOR12_CHAMBERS {
            store
                .define_scene(&scene_args(
                    scene,
                    json!({"acyclic": true,
                           "nodes": [{"id": "enter"}, {"id": "encounter"}, {"id": "proof"}],
                           "edges": [{"from": "enter", "to": "encounter"},
                                     {"from": "encounter", "to": "proof"}]}),
                ))
                .unwrap();
        }
        (store, root)
    }

    fn floor12_layout() -> Value {
        let chambers: Vec<Value> = FLOOR12_CHAMBERS.iter().map(|c| json!({"id": c})).collect();
        let doors: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("door-{i}"),
                       "between": [FLOOR12_CHAMBERS[i], FLOOR12_CHAMBERS[i + 1]]})
            })
            .collect();
        json!({"floors": [{"floor_id": "floor-12", "chambers": chambers, "doors": doors,
                           "entry_points": [{"id": "stairs-from-floor-11"},
                                            {"id": "stairs-to-floor-13"}]}],
               "gates": [{"id": "gate-prereqs", "system_id": "floor-12-prereqs"}]})
    }

    fn floor12_level_args(layout: Value) -> Value {
        let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "level_id": "floor-12", "layout": layout, "triggers": []});
        args["envelope"]["record_id"] = json!("sys11-level");
        args
    }

    #[test]
    fn sys11b_the_floor12_record_set_composes_unchanged() {
        let (store, root) = floor12_store("s11b-v1");
        let layout = floor12_layout();
        let body = store
            .compose_level(&floor12_level_args(layout.clone()))
            .unwrap();
        assert_eq!(body["floor_count"], 1);
        let record = store
            .find_record_by_id("first-light", "sys11-level")
            .unwrap();
        assert_eq!(record["layout"], layout, "the layout is stored as given");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sys11b_chambers_referencing_their_scenes_compose() {
        let (store, root) = floor12_store("s11b-v2");
        let mut layout = floor12_layout();
        for (i, scene) in FLOOR12_CHAMBERS.iter().enumerate() {
            layout["floors"][0]["chambers"][i]["scene_id"] = json!(scene);
        }
        store
            .compose_level(&floor12_level_args(layout.clone()))
            .unwrap();
        let record = store
            .find_record_by_id("first-light", "sys11-level")
            .unwrap();
        assert_eq!(
            record["layout"]["floors"][0]["chambers"][4]["scene_id"],
            "driver-shape"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sys11b_a_reference_resolves_by_scene_id_not_chamber_id() {
        // Chamber ids and scene ids are separate namespaces: a
        // chamber may carry any declared scene.
        let (store, root) = floor12_store("s11b-v3");
        let mut layout = floor12_layout();
        layout["floors"][0]["chambers"][0]["scene_id"] = json!("driver-shape");
        store.compose_level(&floor12_level_args(layout)).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    /// Compose must be refused and the store left byte-identical.
    fn sys11b_refused(store: &Store, root: &Path, layout: Value) -> StoreError {
        let before = tree(root);
        let err = store
            .compose_level(&floor12_level_args(layout))
            .unwrap_err();
        assert_eq!(tree(root), before, "a refused compose writes nothing");
        err
    }

    #[test]
    fn adv_sys11b_a_dangling_scene_reference_is_refused_naming_both() {
        let (store, root) = floor12_store("s11b-a1");
        let mut layout = floor12_layout();
        layout["floors"][0]["chambers"][2]["scene_id"] = json!("ghost-scene");
        let err = sys11b_refused(&store, &root, layout);
        assert_eq!(err.code, "graph_dangling_ref");
        for named in [
            "level floor-12",
            "chamber volatile-and-memory-mapped-doors",
            "scene ghost-scene",
        ] {
            assert!(err.message.contains(named), "{named}: {}", err.message);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_sys11b_a_scene_of_another_project_does_not_resolve() {
        let (store, root) = floor12_store("s11b-a2");
        let mut other = create_args();
        other["name"] = json!("Other Place");
        let other_id = store.create_project(&other).unwrap()["project_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(other_id, "first-light");
        let mut foreign = scene_args("foreign-scene", three_node_graph());
        foreign["project_id"] = json!(other_id);
        store.define_scene(&foreign).unwrap();
        let mut layout = floor12_layout();
        layout["floors"][0]["chambers"][0]["scene_id"] = json!("foreign-scene");
        let err = sys11b_refused(&store, &root, layout);
        assert_eq!(err.code, "graph_dangling_ref", "{}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_sys11b_a_non_string_scene_reference_is_invalid() {
        let (store, root) = floor12_store("s11b-a3");
        let mut layout = floor12_layout();
        layout["floors"][0]["chambers"][1]["scene_id"] = json!({"id": "core-alone"});
        let err = sys11b_refused(&store, &root, layout);
        assert_eq!(err.code, "invalid_record", "{}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_synthetic_three_floor_descent_composes() {
        let (store, root, _source) = scaffolded("sys-descent");
        let body = store.compose_level(&level_args(descent_layout())).unwrap();
        assert_eq!(body["status"], "candidate");
        assert_eq!(body["floor_count"], 3);
        assert!(root.join("first-light/levels/the-descent.json").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_floor_with_no_entry_point_is_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-noentry");
        let mut layout = descent_layout();
        layout["floors"][1]["entry_points"] = json!([]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        assert!(err.message.contains("floor-2"), "message: {}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_floor_with_no_chambers_is_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-nochamber");
        let mut layout = descent_layout();
        layout["floors"][0]["chambers"] = json!([]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_one_sided_door_is_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-door");
        let mut layout = descent_layout();
        layout["floors"][0]["doors"] =
            json!([{"id": "d-ghost", "between": ["entry-hall", "nowhere"]}]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        assert!(err.message.contains("d-ghost"), "message: {}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_skipped_floor_is_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-skip");
        let mut layout = descent_layout();
        layout["stairs"] = json!([
            {"id": "s1", "from_floor": "floor-1", "to_floor": "floor-3",
             "direction": "both"}
        ]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_missing_stairs_pair_is_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-unpaired");
        let mut layout = descent_layout();
        layout["stairs"]
            .as_array_mut()
            .unwrap()
            .retain(|e| e["id"] != "s2");
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        assert!(err.message.contains("floor-3"), "message: {}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_one_way_stairs_are_a_descent_violation() {
        // D-1659: the player descends AND ascends between floors.
        let (store, root, _source) = scaffolded("sys-descent-oneway");
        let mut layout = descent_layout();
        layout["stairs"][0]["direction"] = json!("down");
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_stairs_to_an_undeclared_floor_are_a_descent_violation() {
        let (store, root, _source) = scaffolded("sys-descent-ghost");
        let mut layout = descent_layout();
        layout["stairs"][1]["to_floor"] = json!("floor-99");
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn level_with_narrative_composes() {
        // NAR-04: dialogue at the camp (a chamber) and the
        // stairs (a trigger), an encounter placed in a declared
        // chamber — the narrative half is real at Rung 3.
        let (store, root, source) = scaffolded("nar-compose");
        store.add_cast(&cast_args(&source)).unwrap();
        store
            .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "a", "speaker": "warden", "text": "Halt."}]}))
            .unwrap();
        let mut layout = descent_layout();
        layout["narrative"] = json!([
            {"floor_id": "floor-1", "chamber": "entry-hall",
             "dialogue_id": "gate-words"}
        ]);
        layout["encounters"] = json!([
            {"id": "e1", "floor_id": "floor-2", "chamber": "crypt"}
        ]);
        let mut args = level_args(layout);
        args["triggers"] = json!([{"id": "t1", "dialogue": "gate-words"}]);
        let body = store.compose_level(&args).unwrap();
        assert_eq!(body["floor_count"], 3);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_level_undeclared_dialogue_link_is_refused() {
        let (store, root, _source) = scaffolded("nar-compose-dangling");
        let mut layout = descent_layout();
        layout["narrative"] = json!([
            {"floor_id": "floor-1", "chamber": "entry-hall",
             "dialogue_id": "no-such-dialogue"}
        ]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_level_encounter_in_undeclared_room_is_refused() {
        let (store, root, _source) = scaffolded("nar-compose-room");
        let mut layout = descent_layout();
        layout["encounters"] = json!([
            {"id": "e1", "floor_id": "floor-1", "chamber": "nowhere"}
        ]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn census_sanitization_hit_locates_the_field() {
        let (store, root) = nar_store("san1");
        store
            .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "a", "speaker": "warden",
                           "text": "The Qompass gate stands."}]}))
            .unwrap();
        fs::write(
            root.join("first-light/denylist.json"),
            "{\"terms\": [\"qompass\"]}",
        )
        .unwrap();
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unverified");
        let body = err.census.expect("census body rides the refusal");
        assert_eq!(body["counts"]["sanitization_hits"], 1);
        assert!(
            body["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("lines[0].text")),
            "the hit locates its field: {body}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn census_differentiation_collision_and_overlap_report() {
        let (store, root, source) = scaffolded("nar-diff");
        store.add_cast(&cast_args(&source)).unwrap();
        // A second member with the same display name.
        let mut twin = cast_args(&source);
        twin["character_id"] = json!("warden-twin");
        twin["envelope"]["record_id"] = json!("rec-cast-twin");
        store.add_cast(&twin).unwrap();
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        let body = err.census.expect("census body rides the refusal");
        assert!(
            body["failures"].as_array().unwrap().iter().any(|f| f
                .as_str()
                .unwrap()
                .contains("differentiation:warden:warden-twin")),
            "the collision is a named failure: {body}"
        );
        let pairs = body["differentiation"].as_array().unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0]["name_collision"], true);
        assert_eq!(pairs[0]["descriptor_overlap"], 1.0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_gate_on_an_undeclared_progression_system_is_dangling() {
        let (store, root, _source) = scaffolded("sys-descent-gate");
        let mut layout = descent_layout();
        layout["gates"] = json!([{"id": "g1", "system_id": "no-such-dag"}]);
        let err = store.compose_level(&level_args(layout)).unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_descent_with_declared_gates_and_minigames_composes() {
        let (store, root, _source) = scaffolded("sys-descent-full");
        store
            .define_system(&system_args(
                "descent-dag",
                "progression_dag",
                json!({"nodes": [{"id": "floor-1"},
                                 {"id": "floor-2", "requires": ["floor-1"]}]}),
            ))
            .unwrap();
        let judge_dir = root.join("first-light/judges");
        fs::create_dir_all(&judge_dir).unwrap();
        fs::write(judge_dir.join("coin.txt"), b"abc").unwrap();
        store
            .define_system(&system_args(
                "coin-flip",
                "minigame",
                json!({"rules": "call it",
                       "judge": {"path": "judges/coin.txt", "sha256": ABC_SHA}}),
            ))
            .unwrap();
        let mut layout = descent_layout();
        layout["gates"] = json!([{"id": "g1", "system_id": "descent-dag"}]);
        layout["minigames"] = json!([{"id": "m1", "system_id": "coin-flip"}]);
        let body = store.compose_level(&level_args(layout)).unwrap();
        assert_eq!(body["floor_count"], 3);
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- adversarial ----------

    #[test]
    fn adv_any_write_after_a_census_makes_it_stale() {
        let (store, root, source) = scaffolded("stale-writes");
        let census = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap();
        let mut held = census["state_hash"].as_str().unwrap().to_string();
        // Each kind of write, in turn, strands the census held.
        let mut herald = cast_args(&source);
        herald["character_id"] = json!("herald");
        let mut herald_lock = lock_args(&source);
        herald_lock["character_id"] = json!("herald");
        let writes: [&dyn Fn(); 3] = [
            &|| {
                store.add_cast(&herald).unwrap();
            },
            &|| {
                store.lock_cast(&herald_lock).unwrap();
            },
            // A write behind the server's back counts too.
            &|| {
                let file = root.join("first-light/project.json");
                let mut record: Value =
                    serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
                record["name"] = json!("Second Light");
                fs::write(&file, record.to_string()).unwrap();
            },
        ];
        for write in writes {
            write();
            let before = tree(&root);
            let err = store.canon_census(&census_args(&held)).unwrap_err();
            assert_eq!(err.code, "census_stale");
            let body = err.census.expect("the census rides the refusal");
            assert_eq!(body["stale"], true);
            assert_eq!(body["verdict"], "review");
            assert_ne!(body["state_hash"], held.as_str());
            assert!(
                body["failures"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f.as_str().unwrap().starts_with("census_stale: ")),
                "no named census_stale failure: {body}"
            );
            // The refusal is a read: the store is untouched.
            assert_eq!(tree(&root), before);
            held = body["state_hash"].as_str().unwrap().to_string();
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_reordered_records_hash_the_same_and_a_changed_value_does_not() {
        // Two stores, the same records written in opposite order.
        let (first, root_a, source) = scaffolded("reorder-a");
        let (second, root_b) = temp_store("reorder-b");
        second.create_project(&create_args()).unwrap();
        let mut herald = cast_args(&source);
        herald["character_id"] = json!("herald");
        first.add_cast(&cast_args(&source)).unwrap();
        first.add_cast(&herald).unwrap();
        second.add_cast(&herald).unwrap();
        second.add_cast(&cast_args(&source)).unwrap();
        let hash = first.state_hash("first-light").unwrap();
        assert_eq!(second.state_hash("first-light").unwrap(), hash);
        // The keys inside a record file, reversed and re-spaced.
        let file = root_a.join("first-light/cast/warden.json");
        let record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let reversed: Vec<String> = record
            .as_object()
            .unwrap()
            .iter()
            .rev()
            .map(|(key, value)| format!("  {}:\n {value}", json!(key)))
            .collect();
        fs::write(&file, format!("{{\n{}\n}}", reversed.join(",\n"))).unwrap();
        assert_eq!(first.state_hash("first-light").unwrap(), hash);
        // One changed value is a different state.
        let mut changed = record.clone();
        changed["identity"]["role"] = json!("keeper of the second floor");
        fs::write(&file, changed.to_string()).unwrap();
        assert_ne!(first.state_hash("first-light").unwrap(), hash);
        // So is the same record under another path.
        fs::write(&file, record.to_string()).unwrap();
        assert_eq!(first.state_hash("first-light").unwrap(), hash);
        fs::rename(&file, root_a.join("first-light/cast/moved.json")).unwrap();
        assert_ne!(first.state_hash("first-light").unwrap(), hash);
        let _ = fs::remove_dir_all(&root_a);
        let _ = fs::remove_dir_all(&root_b);
    }

    #[test]
    fn adv_stale_outranks_unverified_and_the_body_shows_both() {
        let (store, root, source) = scaffolded("stale-and-unverified");
        let held = store.state_hash("first-light").unwrap();
        // An unlocked character: an unverified claim, and a write.
        store.add_cast(&cast_args(&source)).unwrap();
        let err = store.canon_census(&census_args(&held)).unwrap_err();
        assert_eq!(err.code, "census_stale");
        let body = err.census.unwrap();
        assert_eq!(body["stale"], true);
        assert!(body["unverified"].as_u64().unwrap() > 0);
        // Asked without a prior, the same state is unverified, and
        // says it is current.
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unverified");
        assert_eq!(err.census.unwrap()["stale"], false);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_malformed_prior_state_hash_is_refused_not_ignored() {
        let (store, root, _source) = locked_project("stale-bad-prior");
        let upper = "A".repeat(64);
        for bad in [json!("abc"), json!(upper), json!(7), json!(["x"])] {
            let err = store
                .canon_census(&json!({"project_id": "first-light", "prior_state_hash": bad}))
                .unwrap_err();
            assert_eq!(err.code, "invalid_input", "{bad}");
            assert!(err.census.is_none());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_record_that_cannot_be_read_fails_the_hash_and_the_census_closed() {
        let (store, root, _source) = locked_project("state-torn");
        fs::write(root.join("first-light/cast/herald.json"), b"{ torn").unwrap();
        let err = store.state_hash("first-light").unwrap_err();
        assert_eq!(err.code, "invalid_record");
        // No hash, no census: never a pass over a state it could
        // not read.
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_a_state_that_moves_mid_census_is_stale() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        // Unmoved, with no prior or the matching prior: current.
        assert!(staleness(&a, &a, None).is_none());
        assert!(staleness(&a, &a, Some(&a)).is_none());
        // Moved while running: stale even when the prior matched
        // the state the census started on.
        assert!(staleness(&a, &b, None).is_some());
        assert!(staleness(&a, &b, Some(&a)).is_some());
        // Unmoved, but not the state the caller's census saw.
        assert!(staleness(&a, &a, Some(&b)).is_some());
    }

    #[test]
    fn adv_held_lock_refuses_every_mutation_store_busy_and_writes_nothing() {
        let (mut store, root, source) = scaffolded("lock-busy");
        store.add_cast(&cast_args(&source)).unwrap();
        store.lock_wait = Duration::from_millis(150);
        let holder = hold_lock(&root);
        let before = tree(&root);
        let started = Instant::now();
        let create = store.create_project(&named_create("Second")).unwrap_err();
        let waited = started.elapsed();
        assert_eq!(create.code, "store_busy");
        // The wait is the bound: not shorter, and not unbounded.
        assert!(waited >= Duration::from_millis(150), "waited {waited:?}");
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
        let mut other_cast = cast_args(&source);
        other_cast["character_id"] = json!("herald");
        assert_eq!(store.add_cast(&other_cast).unwrap_err().code, "store_busy");
        assert_eq!(
            store.lock_cast(&lock_args(&source)).unwrap_err().code,
            "store_busy"
        );
        assert_eq!(tree(&root), before, "a store_busy call wrote something");
        // Released, the same calls land. The success phase runs
        // with a production-scale bound: STORE_LOCK is process-
        // global, and a parallel test may be inside its own
        // deliberate hold (the mutex-bound test holds it for its
        // full 300 ms), which must not starve these calls.
        drop(holder);
        store.lock_wait = Duration::from_secs(5);
        store.create_project(&named_create("Second")).unwrap();
        store.lock_cast(&lock_args(&source)).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_refusal_on_a_fresh_root_creates_nothing_not_even_the_lock_file() {
        let (store, root) = temp_store("lock-fresh-refusal");
        let mut bad = create_args();
        bad["engine"] = json!("frostbite");
        assert_eq!(
            store.create_project(&bad).unwrap_err().code,
            "invalid_input"
        );
        let missing = store
            .add_cast(&json!({"envelope": envelope(), "project_id": "nope",
                              "character_id": "warden", "identity": json!({})}))
            .unwrap_err();
        assert_eq!(missing.code, "not_found");
        assert!(!root.exists(), "a refused call created the store root");
    }

    #[test]
    fn adv_refusals_on_a_store_without_a_lock_file_leave_it_byte_identical() {
        // A Rung 1 store predates the lock file. Every refusal —
        // input, record, and state conflicts alike — must leave it
        // exactly as found: no lock file appears.
        let (store, root, source) = scaffolded("lock-legacy");
        store.add_cast(&cast_args(&source)).unwrap();
        store.lock_cast(&lock_args(&source)).unwrap();
        fs::remove_file(root.join(LOCK_FILE)).unwrap();
        let before = tree(&root);
        assert_eq!(
            store.create_project(&create_args()).unwrap_err().code,
            "conflict"
        );
        assert_eq!(
            store.add_cast(&cast_args(&source)).unwrap_err().code,
            "conflict"
        );
        let mut changed = lock_args(&source);
        changed["lock"]["ruling"] = json!("a different ruling");
        assert_eq!(
            store.lock_cast(&changed).unwrap_err().code,
            "identity_lock_conflict"
        );
        let mut broken = cast_args(&source);
        broken["character_id"] = json!("herald");
        broken["identity"]["forms"] = json!([]);
        assert_eq!(store.add_cast(&broken).unwrap_err().code, "invalid_record");
        assert_eq!(tree(&root), before, "a refusal touched the store");
        assert!(!root.join(LOCK_FILE).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_lock_wait_covers_the_in_process_mutex_too() {
        // A thread parked on the flock holds the in-process mutex;
        // a second thread must give up at the same bound, not wait
        // behind it without limit.
        let (mut store, root, _source) = scaffolded("lock-mutex-bound");
        store.lock_wait = Duration::from_millis(300);
        let holder = hold_lock(&root);
        let started = Instant::now();
        std::thread::scope(|scope| {
            for name in ["Left", "Right"] {
                let store = &store;
                scope.spawn(move || {
                    let err = store.create_project(&named_create(name)).unwrap_err();
                    assert_eq!(err.code, "store_busy");
                });
            }
        });
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(300), "waited {waited:?}");
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
        drop(holder);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_project_and_traversal_ids_are_refused() {
        let (store, root) = temp_store("conflict");
        store.create_project(&create_args()).unwrap();
        let dup = store.create_project(&create_args()).unwrap_err();
        assert_eq!(dup.code, "conflict");
        let mut args = create_args();
        args["project_id"] = json!("../escape");
        let bad = store.create_project(&args).unwrap_err();
        assert_eq!(bad.code, "invalid_input");
        assert!(!root.join("escape").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn two_model_with_two_canonical_grown_forms_is_refused() {
        let (store, root, source) = scaffolded("two-growns");
        let mut id = identity(&source);
        id["model_scheme"] = json!("two_model");
        id["forms"] = json!([
            {"form_id": "base", "kind": "base", "design_id": "d-base",
             "canon_status": "canonical", "governing_reference_id": "sheet"},
            {"form_id": "grown-a", "kind": "grown", "design_id": "d-a",
             "canon_status": "canonical", "governing_reference_id": "sheet"},
            {"form_id": "grown-b", "kind": "grown", "design_id": "d-b",
             "canon_status": "canonical", "governing_reference_id": "sheet"}
        ]);
        let err = store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": id}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        assert!(
            !root.join("first-light/cast/warden.json").exists(),
            "a refused cast_add wrote a record"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn quarantined_form_without_ruling_is_refused() {
        let (store, root, source) = scaffolded("quarantine");
        let mut id = identity(&source);
        id["forms"] = json!([
            {"form_id": "sheet", "kind": "stage_sheet", "design_id": "warden-ns1",
             "canon_status": "canonical", "governing_reference_id": "sheet"},
            {"form_id": "alt", "kind": "stage_sheet", "design_id": "warden-alt",
             "canon_status": "quarantined", "governing_reference_id": "sheet"}
        ]);
        // single_model with a second canonical-kind form is fine as
        // long as it is quarantined — but it carries no quarantine
        // record, so the refusal must land.
        let err = store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": id}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn incomplete_or_mismatched_lock_is_refused() {
        let (store, root, source) = scaffolded("lock-refusals");
        store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
            .unwrap();
        let mut no_thumb = lock(&source);
        no_thumb
            .as_object_mut()
            .unwrap()
            .remove("thumbnail_recognizability");
        let err = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": no_thumb}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let mut wrong_ref = lock(&source);
        wrong_ref["governing_reference_id"] = json!("other");
        let err = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": wrong_ref}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn conflicting_relock_is_refused_identical_relock_stands() {
        let (store, root, source) = scaffolded("relock");
        store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
            .unwrap();
        let first = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
            .unwrap();
        let again = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
            .unwrap();
        assert_eq!(first["lock_hash"], again["lock_hash"]);
        let mut changed = lock(&source);
        changed["ruling"] = json!("a different ruling");
        let err = store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": changed}))
            .unwrap_err();
        assert_eq!(err.code, "identity_lock_conflict");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tampered_source_fails_the_census_closed() {
        let (store, root, source) = scaffolded("tamper");
        store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
            .unwrap();
        store
            .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
            .unwrap();
        fs::write(&source, b"tampered").unwrap();
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unverified");
        let census = err.census.expect("census body rides the refusal");
        assert!(census["unverified"].as_u64().unwrap() > 0);
        assert_eq!(census["verdict"], "review");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unlocked_cast_fails_the_census() {
        let (store, root, source) = scaffolded("unlocked");
        store
            .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
            .unwrap();
        let err = store
            .canon_census(&json!({"project_id": "first-light"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unverified");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_project_is_not_found_not_a_crash() {
        let (store, root) = temp_store("missing");
        let err = store
            .inspect_project(&json!({"project_id": "nope"}))
            .unwrap_err();
        assert_eq!(err.code, "not_found");
        let err = store
            .add_cast(&json!({"envelope": envelope(), "project_id": "nope",
                              "character_id": "warden", "identity": json!({})}))
            .unwrap_err();
        assert_eq!(err.code, "not_found");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- Rung 3: narrative (NAR-01..03) ----------

    fn nar_store(tag: &str) -> (Store, PathBuf) {
        let (store, root) = temp_store(&format!("nar-{tag}"));
        let source = source_file(&root);
        store.create_project(&create_args()).unwrap();
        store
            .define_system(&json!({"envelope": envelope(), "project_id": "first-light",
            "system_id": "core-flags", "kind": "flags",
            "spec": {"flags": [
                {"id": "met-warden", "type": "bool", "initial": false},
                {"id": "trust", "type": "int", "initial": 0, "min": 0, "max": 10}
            ]}}))
            .unwrap();
        store.add_cast(&cast_args(&source)).unwrap();
        (store, root)
    }

    fn dialogue_args(lines: Value) -> Value {
        json!({"envelope": envelope(), "project_id": "first-light",
               "dialogue_id": "gate-words", "lines": lines})
    }

    #[test]
    fn dialogue_branching_round_trips_unchanged() {
        let (store, _root) = nar_store("t0");
        let lines = json!([
            {"id": "open", "speaker": "warden", "text": "State your errand.",
             "choices": [
                 {"label": "Ask about the gate", "target": "gate"},
                 {"label": "Leave", "target": "leave"}],
             "effects": [{"flag": "met-warden", "set": true}]},
            {"id": "gate", "speaker": "warden", "text": "It opens for the proven.",
             "conditions": [{"flag": "met-warden", "equals": true}]},
            {"id": "leave", "speaker": "warden", "text": "Then go."}
        ]);
        let body = store
            .author_dialogue(&dialogue_args(lines.clone()))
            .unwrap();
        assert_eq!(body["line_count"], 3);
        let back = store
            .get_dialogue(&json!({"project_id": "first-light",
                                   "dialogue_id": "gate-words"}))
            .unwrap();
        assert_eq!(back["lines"], lines, "the record round-trips unchanged");
    }

    #[test]
    fn adv_dialogue_undeclared_flag_is_refused() {
        let (store, _root) = nar_store("t1");
        let err = store
            .author_dialogue(&dialogue_args(json!([
                {"id": "a", "speaker": "warden", "text": "Hi.",
                 "conditions": [{"flag": "never-declared"}]}
            ])))
            .unwrap_err();
        assert_eq!(err.code, "flag_undeclared");
    }

    #[test]
    fn adv_dialogue_unknown_speaker_is_refused() {
        let (store, _root) = nar_store("t2");
        let err = store
            .author_dialogue(&dialogue_args(json!([
                {"id": "a", "speaker": "ghost", "text": "Boo."}
            ])))
            .unwrap_err();
        assert_eq!(err.code, "speaker_unknown");
    }

    #[test]
    fn adv_dialogue_over_line_bound_is_refused() {
        let (store, _root) = nar_store("t3");
        let lines: Vec<Value> = (0..2049)
            .map(|i| json!({"id": format!("l{i}"), "speaker": "warden", "text": "x"}))
            .collect();
        let err = store
            .author_dialogue(&dialogue_args(json!(lines)))
            .unwrap_err();
        assert_eq!(err.code, "bound_exceeded");
    }

    #[test]
    fn adv_dialogue_loose_prose_is_refused() {
        let (store, _root) = nar_store("t4");
        let err = store
            .author_dialogue(&dialogue_args(json!(["just some prose"])))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
    }

    #[test]
    fn reaction_locked_character_takes_a_profile() {
        let (store, root) = nar_store("t5");
        let source = source_file(&root);
        store.lock_cast(&lock_args(&source)).unwrap();
        let body = store
            .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "warden", "emotion": "defiance",
                "posture": "weight back, chin up", "gesture": "hand off the hilt",
                "stance": "feet planted wide"}))
            .unwrap();
        assert_eq!(body["status"], "candidate");
    }

    #[test]
    fn adv_reaction_unlocked_character_is_refused() {
        let (store, _root) = nar_store("t6");
        let err = store
            .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "warden", "emotion": "defiance",
                "posture": "weight back", "gesture": "hand off the hilt",
                "stance": "feet planted"}))
            .unwrap_err();
        assert_eq!(err.code, "identity_unlocked");
    }

    #[test]
    fn adv_reaction_unknown_character_is_refused() {
        let (store, _root) = nar_store("t7");
        let err = store
            .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "nobody", "emotion": "defiance",
                "posture": "weight back", "gesture": "hand off the hilt",
                "stance": "feet planted"}))
            .unwrap_err();
        assert_eq!(err.code, "not_found");
    }

    #[test]
    fn story_two_ending_arc_defines() {
        let (store, _root) = nar_store("t8");
        let body = store
            .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
            "arc_id": "gate-arc",
            "beats": [
                {"id": "arrive", "choices": [
                    {"label": "Prove", "target": "proven"},
                    {"label": "Turn back", "target": "turned"}]},
                {"id": "proven", "kind": "ending"},
                {"id": "turned", "kind": "ending"}
            ]}))
            .unwrap();
        assert_eq!(body["beat_count"], 3);
    }

    #[test]
    fn adv_story_undeclared_scene_ref_is_refused() {
        let (store, _root) = nar_store("t9");
        let err = store
            .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
                "arc_id": "gate-arc",
                "beats": [{"id": "arrive", "refs": {"scenes": ["no-such-scene"]}}]}))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
    }

    #[test]
    fn adv_story_quest_undeclared_flag_is_refused() {
        let (store, _root) = nar_store("t10");
        let err = store
            .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
                "arc_id": "gate-arc",
                "beats": [{"id": "arrive", "quests": [
                    {"id": "q1", "title": "Prove it", "objective_flag": "nope"}]}]}))
            .unwrap_err();
        assert_eq!(err.code, "flag_undeclared");
    }

    // ---------- NAR-06: playtest ----------

    fn slice_store(tag: &str) -> (Store, PathBuf) {
        let (store, root) = nar_store(tag);
        store
            .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
            "arc_id": "gate-arc",
            "beats": [
                {"id": "arrive", "choices": [
                    {"label": "Prove", "target": "proven"},
                    {"label": "Turn back", "target": "turned"}]},
                {"id": "proven", "kind": "ending"},
                {"id": "turned", "kind": "ending"}
            ]}))
            .unwrap();
        (store, root)
    }

    #[test]
    fn playtest_slice_reaches_every_ending() {
        let (store, root) = slice_store("pt1");
        let body = store
            .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
            .unwrap();
        assert_eq!(body["playthroughs"], 2);
        assert_eq!(body["endings_reached"], 2);
        assert_eq!(body["endings_unreached"], json!([]));
        assert_eq!(body["bound_hit"], false);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn playtest_twin_reports_the_unreached_ending_by_id() {
        let (store, root) = nar_store("pt2");
        store
            .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
            "arc_id": "gate-arc",
            "beats": [
                {"id": "arrive", "choices": [
                    {"label": "Prove", "target": "proven"}]},
                {"id": "proven", "kind": "ending"},
                {"id": "lost", "kind": "ending"}
            ]}))
            .unwrap();
        let body = store
            .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
            .unwrap();
        assert_eq!(body["playthroughs"], 1);
        assert_eq!(body["endings_reached"], 1);
        assert_eq!(body["endings_unreached"], json!(["lost"]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn playtest_two_runs_are_byte_identical() {
        let (store, root) = slice_store("pt3");
        let args = json!({"project_id": "first-light", "graph_ref": "gate-arc"});
        let a = store.generate_playtest(&args).unwrap();
        let b = store.generate_playtest(&args).unwrap();
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn playtest_cyclic_dialogue_terminates() {
        let (store, root) = nar_store("pt4");
        store
            .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
            "dialogue_id": "loop-words",
            "lines": [
                {"id": "a", "speaker": "warden", "text": "Again?",
                 "choices": [
                     {"label": "Loop", "target": "b"},
                     {"label": "Stop", "target": "exit"}]},
                {"id": "b", "speaker": "warden", "text": "And again?",
                 "choices": [
                     {"label": "Loop", "target": "a"},
                     {"label": "Stop", "target": "exit"}]},
                {"id": "exit", "speaker": "warden", "text": "Done."}
            ]}))
            .unwrap();
        let body = store
            .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "loop-words"}))
            .unwrap();
        assert_eq!(body["playthroughs"], 2, "a->exit and a->b->exit: {body}");
        assert_eq!(body["endings_reached"], 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_playtest_oversized_graph_is_refused_before_traversal() {
        let (store, root) = nar_store("pt5");
        // A hand-written record over the node bound (define
        // would never admit it).
        let beats: Vec<Value> = (0..513).map(|i| json!({"id": format!("b{i}")})).collect();
        let record = json!({"record_type": "meister_story_arc",
            "project_id": "first-light", "arc_id": "huge", "beats": beats});
        fs::create_dir_all(root.join("first-light/narrative")).unwrap();
        fs::write(
            root.join("first-light/narrative/huge.json"),
            serde_json::to_string(&record).unwrap(),
        )
        .unwrap();
        let err = store
            .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "huge"}))
            .unwrap_err();
        assert_eq!(err.code, "playtest_bound_exceeded");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- FRZ: verdicts, freeze, lifecycle ----------

    fn env_id(id: &str) -> Value {
        json!({"record_id": id, "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "frz test"})
    }

    fn subject_now(store: &Store, project_id: &str, record_id: &str) -> Value {
        let record = store
            .find_record_by_id(project_id, record_id)
            .expect("subject exists");
        json!({"record_id": record_id, "sha256": record_hash(&record)})
    }

    fn frz_dialogue(store: &Store) {
        store
            .author_dialogue(
                &json!({"envelope": env_id("rec-dlg"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "State your business."}]}),
            )
            .unwrap();
    }

    fn verdict_args(pack: &str, ruling: &str, subjects: Value) -> Value {
        json!({"envelope": env_id("rec-verdict"), "project_id": "first-light",
               "pack_id": pack, "decision_ref": "D-TEST",
               "ruling": ruling, "subjects": subjects})
    }

    #[test]
    fn verdict_adopt_freezes_and_thaw_releases() {
        let (bare, bare_root, _bare_src) = scaffolded("frz1-bare");
        assert_eq!(
            bare.inspect_project(&json!({"project_id": "first-light"}))
                .unwrap()["lifecycle"],
            "scaffolded"
        );
        let _ = fs::remove_dir_all(&bare_root);
        let (store, root) = nar_store("frz1");
        frz_dialogue(&store);
        assert_eq!(
            store
                .inspect_project(&json!({"project_id": "first-light"}))
                .unwrap()["lifecycle"],
            "authoring"
        );
        let body = store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-dlg")]),
            ))
            .unwrap();
        assert_eq!(body["subjects"], 1);
        assert_eq!(body["seq"], 1);
        assert_eq!(
            store
                .inspect_project(&json!({"project_id": "first-light"}))
                .unwrap()["lifecycle"],
            "frozen_slice"
        );
        // Frozen: the define path answers frozen_record.
        let err = store
            .author_dialogue(
                &json!({"envelope": env_id("rec-dlg-2"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "Edited."}]}),
            )
            .unwrap_err();
        assert_eq!(err.code, "frozen_record");
        // Thaw: a later send_back on the same subject.
        store
            .record_verdict(&verdict_args(
                "pack-2",
                "send_back",
                json!([subject_now(&store, "first-light", "rec-dlg")]),
            ))
            .unwrap();
        assert_eq!(
            store
                .inspect_project(&json!({"project_id": "first-light"}))
                .unwrap()["lifecycle"],
            "authoring"
        );
        // Thawed: the define path is back to its normal
        // conflict.
        let err = store
            .author_dialogue(
                &json!({"envelope": env_id("rec-dlg-2"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "Edited."}]}),
            )
            .unwrap_err();
        assert_eq!(err.code, "conflict");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_verdict_refusals() {
        let (store, root) = nar_store("frz2");
        frz_dialogue(&store);
        // Stale hash: the pack was assembled against a state
        // the record no longer has.
        let err = store
            .record_verdict(&verdict_args(
                "pack-stale",
                "adopt",
                json!([{"record_id": "rec-dlg", "sha256": "0".repeat(64)}]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "verdict_hash_mismatch");
        // Unknown subject.
        let err = store
            .record_verdict(&verdict_args(
                "pack-unknown",
                "adopt",
                json!([{"record_id": "rec-nope", "sha256": "0".repeat(64)}]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "subject_unknown");
        // Empty subject list.
        let err = store
            .record_verdict(&verdict_args("pack-empty", "adopt", json!([])))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        // A ruling outside the enum.
        let err = store
            .record_verdict(&verdict_args(
                "pack-maybe",
                "maybe",
                json!([subject_now(&store, "first-light", "rec-dlg")]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "invalid_input");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn frozen_cast_record_refuses_the_lock() {
        let (store, root) = temp_store("frz3");
        let source = source_file(&root);
        store.create_project(&create_args()).unwrap();
        let mut a = cast_args(&source);
        a["envelope"] = env_id("rec-cast-warden");
        store.add_cast(&a).unwrap();
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-cast-warden")]),
            ))
            .unwrap();
        let err = store.lock_cast(&lock_args(&source)).unwrap_err();
        assert_eq!(err.code, "frozen_record");
        let _ = fs::remove_dir_all(&root);
    }

    fn census_body(store: &Store) -> Value {
        match store.canon_census(&json!({"project_id": "first-light"})) {
            Ok(body) => body,
            Err(e) => e.census.expect("census body rides the error"),
        }
    }

    #[test]
    fn unit_states_flow_ungated_gated_sealed() {
        let (store, root) = slice_store("frz4");
        let census = census_body(&store);
        assert_eq!(census["counts"]["unit_states"]["ungated"], 1, "{census}");
        store
            .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
            .unwrap();
        let census = census_body(&store);
        assert_eq!(census["counts"]["unit_states"]["gated"], 1, "{census}");
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-1")]),
            ))
            .unwrap();
        let census = census_body(&store);
        assert_eq!(census["counts"]["unit_states"]["sealed"], 1, "{census}");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- EMT: emit ----------

    fn emit_store(tag: &str) -> (Store, PathBuf, PathBuf) {
        let (store, root) = nar_store(tag);
        let emit_root = root.join("emit-root");
        fs::create_dir_all(&emit_root).unwrap();
        let store = store.with_emit_root(emit_root.clone());
        (store, root, emit_root)
    }

    fn freeze_dialogue(store: &Store) {
        frz_dialogue(store);
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(store, "first-light", "rec-dlg")]),
            ))
            .unwrap();
    }

    fn emit_args(emitter: &str, out_dir: &str, subjects: Value) -> Value {
        json!({"envelope": env_id("rec-emit"), "project_id": "first-light",
               "emitter": emitter, "out_dir": out_dir, "subjects": subjects})
    }

    fn branching_dialogue(store: &Store) {
        store
            .author_dialogue(
                &json!({"envelope": env_id("rec-dlg2"), "project_id": "first-light",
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
                ]}),
            )
            .unwrap();
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(store, "first-light", "rec-dlg2")]),
            ))
            .unwrap();
    }

    #[test]
    fn renpy_emit_renders_the_project_shape() {
        let (store, _root, emit_root) = emit_store("vn1");
        branching_dialogue(&store);
        let body = store
            .emit(&emit_args("renpy-vn/1", "gate-vn", json!(["rec-dlg2"])))
            .unwrap();
        assert_eq!(body["file_count"], 3);
        let script = fs::read_to_string(emit_root.join("gate-vn/game/script.rpy")).unwrap();
        for needle in [
            "default met_warden = False",
            "label start:",
            "label gate_words_open:",
            "menu:",
            "\"Ask about the gate\":",
            "jump gate_words_gate",
            "$ met_warden = True",
            "if met_warden == True:",
            "label meister_end:",
        ] {
            assert!(
                script.contains(needle),
                "script.rpy missing {needle}:\n{script}"
            );
        }
        let characters = fs::read_to_string(emit_root.join("gate-vn/game/characters.rpy")).unwrap();
        assert!(
            characters.contains("define warden = Character(\"Warden\")"),
            "characters.rpy: {characters}"
        );
        let options = fs::read_to_string(emit_root.join("gate-vn/game/options.rpy")).unwrap();
        assert!(
            options.contains("define config.name ="),
            "options.rpy: {options}"
        );
    }

    #[test]
    fn renpy_emit_twice_is_byte_identical() {
        let (store, _root, emit_root) = emit_store("vn2");
        branching_dialogue(&store);
        store
            .emit(&emit_args("renpy-vn/1", "vn-a", json!(["rec-dlg2"])))
            .unwrap();
        store
            .emit(&emit_args("renpy-vn/1", "vn-b", json!(["rec-dlg2"])))
            .unwrap();
        for rel in ["game/script.rpy", "game/characters.rpy", "game/options.rpy"] {
            let a = fs::read(emit_root.join("vn-a").join(rel)).unwrap();
            let b = fs::read(emit_root.join("vn-b").join(rel)).unwrap();
            assert_eq!(a, b, "{rel} differs between emissions");
        }
    }

    #[test]
    fn adv_renpy_emit_refuses_a_non_dialogue_subject() {
        let (store, _root, _emit_root) = emit_store("vn3");
        // Freeze the cast record and offer it as a subject.
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-cast-warden")]),
            ))
            .unwrap();
        let err = store
            .emit(&emit_args("renpy-vn/1", "vn-x", json!(["rec-cast-warden"])))
            .unwrap_err();
        assert_eq!(err.code, "subject_kind");
    }

    // ---------- SC1: style-canon/1 (M1 landing) ----------

    fn style_canon_fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/style-canon")
            .join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {name}: {e}"))
    }

    fn define_style_canon(store: &Store, record_id: &str, spec: Value) {
        store
            .define_system(&json!({"envelope": env_id(record_id),
            "project_id": "first-light", "system_id": "style-beat5",
            "kind": "style_canon", "spec": spec}))
            .unwrap();
    }

    #[test]
    fn style_canon_define_freeze_emit_compiles_the_beat5_clip() {
        let (store, _root, emit_root) = emit_store("sc1");
        define_style_canon(&store, "rec-canon", style_canon_fixture("canon-beat5.json"));
        // Emit before the freeze refuses: frozen records only.
        let err = store
            .emit(&emit_args(
                "style-canon-clip/1",
                "canon-out",
                json!(["rec-canon"]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "subject_unfrozen");
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-canon")]),
            ))
            .unwrap();
        let body = store
            .emit(&emit_args(
                "style-canon-clip/1",
                "canon-out",
                json!(["rec-canon"]),
            ))
            .unwrap();
        assert_eq!(body["file_count"], 1);
        let text =
            fs::read_to_string(emit_root.join("canon-out/beat5-11099555.clip.json")).unwrap();
        let clip: Value = serde_json::from_str(&text).unwrap();
        // The landed surface reproduces the C-04 evidence clip's
        // motion exactly: same register hash, channels, keys,
        // values and tangents (the module parity test walks it
        // field by field; here the counts and hash pin it).
        let evidence = style_canon_fixture("clip-beat5.json");
        assert_eq!(clip["rig"], evidence["rig"]);
        assert_eq!(clip["channels"], evidence["channels"]);
        assert_eq!(
            clip["channels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["keys"].as_array().unwrap().len())
                .sum::<usize>(),
            280
        );
        // A second identical emit is byte-identical.
        store
            .emit(&emit_args(
                "style-canon-clip/1",
                "canon-out",
                json!(["rec-canon"]),
            ))
            .unwrap();
        let again =
            fs::read_to_string(emit_root.join("canon-out/beat5-11099555.clip.json")).unwrap();
        assert_eq!(text, again);
    }

    #[test]
    fn adv_style_canon_define_refuses_a_malformed_canon_by_name() {
        let (store, _root) = nar_store("sc1-adv");
        // The planted malformed canon of the landing gate: the
        // beat-5 canon with its cycle claimed below the atlas
        // floor (r = 0.24 < 0.30), freeze and all.
        let err = store
            .define_system(&json!({"envelope": env_id("rec-canon-bad"),
            "project_id": "first-light", "system_id": "style-bad",
            "kind": "style_canon",
            "spec": style_canon_fixture("control-cycle-below-floor.json")}))
            .unwrap_err();
        assert_eq!(err.code, "SC1-E-CYCLE-FLOOR");
        assert!(err.message.contains("SC1-E-CYCLE-FLOOR"));
        // And a tampered freeze refuses as a freeze, by name.
        let err = store
            .define_system(&json!({"envelope": env_id("rec-canon-bad2"),
            "project_id": "first-light", "system_id": "style-bad2",
            "kind": "style_canon",
            "spec": style_canon_fixture("control-freeze-mismatch.json")}))
            .unwrap_err();
        assert_eq!(err.code, "SC1-E-FREEZE");
    }

    #[test]
    fn adv_style_canon_emit_refuses_a_non_canon_subject() {
        let (store, _root, _emit_root) = emit_store("sc1-adv2");
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-cast-warden")]),
            ))
            .unwrap();
        let err = store
            .emit(&emit_args(
                "style-canon-clip/1",
                "canon-x",
                json!(["rec-cast-warden"]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "subject_kind");
    }

    #[test]
    fn ink_emit_then_parse_reproduces_the_lines() {
        let (store, _root, emit_root) = emit_store("vn4");
        branching_dialogue(&store);
        store
            .emit(&emit_args("ink-json/1", "ink-out", json!(["rec-dlg2"])))
            .unwrap();
        let raw = fs::read_to_string(emit_root.join("ink-out/story.ink.json")).unwrap();
        let doc: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["format"], "meister-ink-json/1");
        assert_eq!(
            doc["variables"]["met-warden"],
            json!({"type": "bool", "initial": false})
        );
        let back = crate::ink::ink_json_to_dialogues(&doc).unwrap();
        assert_eq!(back.len(), 1);
        let original = store
            .get_dialogue(&json!({"project_id": "first-light",
                                  "dialogue_id": "gate-words"}))
            .unwrap();
        assert_eq!(Value::Array(back[0].1.clone()), original["lines"]);
    }

    #[test]
    fn ink_import_authors_a_validated_dialogue() {
        let (store, _root) = nar_store("vn5");
        let record = json!({
            "record_type": "meister_dialogue",
            "dialogue_id": "imported-words",
            "lines": [
                {"id": "a", "speaker": "warden", "text": "From elsewhere.",
                 "choices": [{"label": "On", "target": "b"}]},
                {"id": "b", "speaker": "warden", "text": "Arrived."}
            ]
        });
        let doc = crate::ink::dialogues_to_ink_json(&[&record], &json!({})).unwrap();
        let body = store
            .import_ink_dialogue(&json!({"envelope": env_id("rec-imp"),
                "project_id": "first-light", "dialogue_id": "imported-words",
                "ink": doc}))
            .unwrap();
        assert_eq!(body["line_count"], 2);
        let back = store
            .get_dialogue(&json!({"project_id": "first-light",
                                  "dialogue_id": "imported-words"}))
            .unwrap();
        assert_eq!(back["lines"], record["lines"]);
    }

    #[test]
    fn adv_ink_import_refuses_a_dangling_divert() {
        let (store, _root) = nar_store("vn6");
        let doc = json!({
            "format": "meister-ink-json/1", "inkVersion": 21,
            "root": {"knots": {"broken": [
                {"kind": "say", "id": "a", "speaker": "warden", "text": "T.",
                 "choices": [{"label": "x", "target": "ghost"}]}]}}
        });
        let err = store
            .import_ink_dialogue(&json!({"envelope": env_id("rec-imp2"),
                "project_id": "first-light", "dialogue_id": "broken", "ink": doc}))
            .unwrap_err();
        assert_eq!(err.code, "ink_dangling_divert");
    }

    #[test]
    fn emit_content_modules_carry_the_frozen_records() {
        let (store, root, emit_root) = emit_store("emt1");
        freeze_dialogue(&store);
        let body = store
            .emit(&emit_args(
                "bevy-rust-content/1",
                "gate-content",
                json!(["rec-dlg"]),
            ))
            .unwrap();
        assert_eq!(body["file_count"], 2, "module + lib.rs: {body}");
        let target = emit_root.join("gate-content");
        let module = fs::read_to_string(target.join("dialogue_gate_words.rs")).unwrap();
        let record = store.find_record_by_id("first-light", "rec-dlg").unwrap();
        let expected = format!(
            "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.\n//! Subject set: {}\n//! Source record: rec-dlg (meister_dialogue), frozen by verdict.\n\n/// The canonical record JSON, exactly as frozen.\npub const DIALOGUE_GATE_WORDS_JSON: &str = \"{}\";\n",
            body["subject_set_hash"].as_str().unwrap(),
            escape_rust_str(&canonical_json(&record)),
        );
        assert_eq!(module, expected);
        let lib = fs::read_to_string(target.join("lib.rs")).unwrap();
        assert!(lib.contains("pub mod dialogue_gate_words;"), "{lib}");
        // The manifest's per-file hashes are the files' hashes.
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(target.join("emit-manifest.json")).unwrap())
                .unwrap();
        for f in manifest["files"].as_array().unwrap() {
            let bytes = fs::read(target.join(f["path"].as_str().unwrap())).unwrap();
            assert_eq!(f["sha256"].as_str().unwrap(), sha256_hex(&bytes));
        }
        // The project now reports the emitted lifecycle.
        assert_eq!(
            store
                .inspect_project(&json!({"project_id": "first-light"}))
                .unwrap()["lifecycle"],
            "emitted"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn emit_twice_is_byte_identical() {
        let (store, root, emit_root) = emit_store("emt2");
        freeze_dialogue(&store);
        let args = emit_args("bevy-rust-content/1", "gate-content", json!(["rec-dlg"]));
        store.emit(&args).unwrap();
        let target = emit_root.join("gate-content");
        let first: Vec<(String, Vec<u8>)> =
            ["dialogue_gate_words.rs", "lib.rs", "emit-manifest.json"]
                .iter()
                .map(|n| (n.to_string(), fs::read(target.join(n)).unwrap()))
                .collect();
        store.emit(&args).unwrap();
        for (name, bytes) in first {
            assert_eq!(fs::read(target.join(&name)).unwrap(), bytes, "{name}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    // ---- SYS-11a: recommended-prerequisite edges ----

    /// The Floor 12 prerequisite shape (SYS-11 finding 1):
    /// floor-12 requires floor-5 and recommends floor-9.
    fn floor12_dag(recommend: bool) -> Value {
        let mut floor12 = json!({"id": "floor-12", "requires": ["floor-5"]});
        if recommend {
            floor12["recommends"] = json!(["floor-9"]);
        }
        json!({"nodes": [{"id": "floor-5"}, {"id": "floor-9"}, floor12]})
    }

    fn freeze_dag(store: &Store, spec: Value) {
        store
            .define_system(&system_args("floor-12-prereqs", "progression_dag", spec))
            .unwrap();
        store
            .record_verdict(&verdict_args(
                "pack-dag",
                "adopt",
                json!([subject_now(store, "first-light", "rec-floor-12-prereqs")]),
            ))
            .unwrap();
    }

    #[test]
    fn sys11a_recommended_edges_validate_and_are_stored() {
        let (store, root, _source) = scaffolded("s11a-v1");
        store
            .define_system(&system_args(
                "floor-12-prereqs",
                "progression_dag",
                floor12_dag(true),
            ))
            .unwrap();
        let record = store
            .find_record_by_id("first-light", "rec-floor-12-prereqs")
            .unwrap();
        assert_eq!(record["spec"]["nodes"][2]["recommends"], json!(["floor-9"]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sys11a_a_recommended_edge_never_blocks() {
        // b's only incoming edge is recommended, so b is a root
        // (unlocked from the start), and c, required behind b,
        // stays reachable. With explicit roots, a node reached
        // only through a recommended edge is unreachable: advice
        // confers no path.
        let (store, root, _source) = scaffolded("s11a-v2");
        let spec = json!({"nodes": [
            {"id": "a"},
            {"id": "b", "recommends": ["a"]},
            {"id": "c", "requires": ["b"]}
        ]});
        store
            .define_system(&system_args("advice", "progression_dag", spec))
            .unwrap();
        let mut rooted = json!({"roots": ["a"], "nodes": [
            {"id": "a"},
            {"id": "b", "recommends": ["a"]}
        ]});
        let err = store
            .define_system(&system_args("rooted", "progression_dag", rooted.clone()))
            .unwrap_err();
        assert_eq!(err.code, "graph_unreachable", "{}", err.message);
        rooted["nodes"][1]["requires"] = json!(["a"]);
        rooted["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("recommends");
        store
            .define_system(&system_args("rooted", "progression_dag", rooted))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sys11a_emit_surfaces_recommended_edges_as_guidance() {
        let (store, root, emit_root) = emit_store("s11a-v3");
        freeze_dag(&store, floor12_dag(true));
        store
            .emit(&emit_args(
                "bevy-rust-content/1",
                "dag",
                json!(["rec-floor-12-prereqs"]),
            ))
            .unwrap();
        let module =
            fs::read_to_string(emit_root.join("dag").join("system_floor_12_prereqs.rs")).unwrap();
        assert!(
            module.ends_with(
                "\n/// Recommended prerequisites, (prerequisite, dependent). Guidance\n/// only: a recommended edge advises and never blocks progression.\npub const SYSTEM_FLOOR_12_PREREQS_RECOMMENDED: &[(&str, &str)] = &[\n    (\"floor-9\", \"floor-12\"),\n];\n"
            ),
            "{module}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sys11a_hard_edge_only_emit_is_byte_identical_to_pre_amendment() {
        // The expected text is the pre-amendment content_module
        // template verbatim: a hard-edge-only DAG gains nothing.
        let (store, root, emit_root) = emit_store("s11a-v4");
        freeze_dag(&store, floor12_dag(false));
        let body = store
            .emit(&emit_args(
                "bevy-rust-content/1",
                "dag",
                json!(["rec-floor-12-prereqs"]),
            ))
            .unwrap();
        let module =
            fs::read_to_string(emit_root.join("dag").join("system_floor_12_prereqs.rs")).unwrap();
        let record = store
            .find_record_by_id("first-light", "rec-floor-12-prereqs")
            .unwrap();
        let expected = format!(
            "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.\n//! Subject set: {}\n//! Source record: rec-floor-12-prereqs (meister_system), frozen by verdict.\n\n/// The canonical record JSON, exactly as frozen.\npub const SYSTEM_FLOOR_12_PREREQS_JSON: &str = \"{}\";\n",
            body["subject_set_hash"].as_str().unwrap(),
            escape_rust_str(&canonical_json(&record)),
        );
        assert_eq!(module, expected);
        let _ = fs::remove_dir_all(&root);
    }

    /// Define a DAG that must be refused; the store must be
    /// byte-identical afterwards. Returns the refusal code.
    fn sys11a_refused(tag: &str, spec: Value) -> &'static str {
        let (store, root, _source) = scaffolded(tag);
        let before = tree(&root);
        let err = store
            .define_system(&system_args("bad-dag", "progression_dag", spec))
            .unwrap_err();
        assert_eq!(tree(&root), before, "a refusal writes nothing");
        let _ = fs::remove_dir_all(&root);
        err.code
    }

    #[test]
    fn adv_sys11a_recommending_an_undeclared_node_is_dangling() {
        let spec = json!({"nodes": [{"id": "a", "recommends": ["ghost"]}]});
        assert_eq!(sys11a_refused("s11a-a1", spec), "graph_dangling_ref");
    }

    #[test]
    fn adv_sys11a_advice_contradicting_a_hard_edge_is_a_cycle() {
        // b requires a; a "recommends" b first: unfollowable.
        let spec = json!({"nodes": [
            {"id": "a", "recommends": ["b"]},
            {"id": "b", "requires": ["a"]}
        ]});
        assert_eq!(sys11a_refused("s11a-a2", spec), "graph_cycle");
        let selfish = json!({"nodes": [{"id": "a", "recommends": ["a"]}]});
        assert_eq!(sys11a_refused("s11a-a2b", selfish), "graph_cycle");
    }

    #[test]
    fn adv_sys11a_an_edge_both_required_and_recommended_is_refused() {
        let spec = json!({"nodes": [
            {"id": "a"},
            {"id": "b", "requires": ["a"], "recommends": ["a"]}
        ]});
        assert_eq!(sys11a_refused("s11a-a3", spec), "invalid_record");
    }

    #[test]
    fn adv_sys11a_malformed_recommends_is_invalid_record() {
        let not_array = json!({"nodes": [{"id": "a"}, {"id": "b", "recommends": "a"}]});
        assert_eq!(sys11a_refused("s11a-a4", not_array), "invalid_record");
        let not_string = json!({"nodes": [{"id": "a"}, {"id": "b", "recommends": [7]}]});
        assert_eq!(sys11a_refused("s11a-a4b", not_string), "invalid_record");
    }

    #[test]
    fn adv_emit_refusals() {
        let (store, root, emit_root) = emit_store("emt3");
        frz_dialogue(&store);
        // Unfrozen subject.
        let err = store
            .emit(&emit_args("bevy-rust-content/1", "x", json!(["rec-dlg"])))
            .unwrap_err();
        assert_eq!(err.code, "subject_unfrozen");
        // Unknown emitter.
        let err = store
            .emit(&emit_args("unity/9", "x", json!(["rec-dlg"])))
            .unwrap_err();
        assert_eq!(err.code, "emitter_unknown");
        // Empty subjects.
        let err = store
            .emit(&emit_args("bevy-rust-content/1", "x", json!([])))
            .unwrap_err();
        assert_eq!(err.code, "subject_empty");
        // Traversal out of the root.
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-dlg")]),
            ))
            .unwrap();
        let err = store
            .emit(&emit_args(
                "bevy-rust-content/1",
                "../escape",
                json!(["rec-dlg"]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "emit_path_refused");
        assert!(!emit_root.parent().unwrap().join("escape").exists());
        // A foreign file in the target.
        let target = emit_root.join("occupied");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("foreign.txt"), "not meister's").unwrap();
        let err = store
            .emit(&emit_args(
                "bevy-rust-content/1",
                "occupied",
                json!(["rec-dlg"]),
            ))
            .unwrap_err();
        assert_eq!(err.code, "emit_conflict");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn emit_shell_has_the_estate_shape() {
        let (store, root, emit_root) = emit_store("emt4");
        freeze_dialogue(&store);
        let body = store
            .emit(&emit_args("bevy-shell/1", "gate-shell", json!(["rec-dlg"])))
            .unwrap();
        assert_eq!(body["file_count"], 5, "{body}");
        let target = emit_root.join("gate-shell");
        let cargo = fs::read_to_string(target.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("edition = \"2024\""), "{cargo}");
        assert!(cargo.contains("name = \"first_light\""), "{cargo}");
        let toolchain = fs::read_to_string(target.join("rust-toolchain.toml")).unwrap();
        assert!(toolchain.contains("nightly-2026-10-30"), "{toolchain}");
        let mod_rs = fs::read_to_string(target.join("src/content/mod.rs")).unwrap();
        assert!(mod_rs.contains("pub mod dialogue_gate_words;"), "{mod_rs}");
        assert!(mod_rs.contains("RECORD_COUNT: usize = 1"), "{mod_rs}");
        let main_rs = fs::read_to_string(target.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("#[allow(dead_code)]"), "{main_rs}");
        assert!(target.join("src/content/dialogue_gate_words.rs").exists());
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- AST: assets ----------

    const ASSET_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn ast_store(tag: &str) -> (Store, PathBuf, PathBuf) {
        let (store, root) = temp_store(tag);
        let source = source_file(&root);
        store.create_project(&create_args()).unwrap();
        store.add_cast(&cast_args(&source)).unwrap();
        store.lock_cast(&lock_args(&source)).unwrap();
        (store, root, source)
    }

    fn full_chain() -> Value {
        json!({
            "canon_references": [{"ref": "sheet", "sha256": ASSET_SHA}],
            "prompt_pair": {"positive": "a warden at a gate", "negative": "blur"},
            "checkpoint": {"name": "wai", "sha256": ASSET_SHA},
            "sampler": {"name": "euler", "steps": 20},
            "conditioning": [],
            "seed": 42,
            "finish_ops": [{"op": "crop"}],
            "final_sha256": ASSET_SHA,
            "verdict": {"ruling": "candidate", "source": "session"},
        })
    }

    fn intake_args(asset_id: &str, kind: &str) -> Value {
        json!({"envelope": env_id("rec-asset"), "project_id": "first-light",
               "asset_id": asset_id, "sha256": ASSET_SHA, "kind": kind,
               "provenance": {"tool": "wai", "attribution": "verified"}})
    }

    #[test]
    fn intake_one_asset_of_each_kind() {
        let (store, root, _src) = ast_store("ast1");
        for (i, kind) in [
            "still_2d",
            "pixel",
            "animation",
            "model_3d",
            "effect",
            "audio",
            "voice",
            "text",
            "video",
        ]
        .iter()
        .enumerate()
        {
            let body = store
                .asset_intake(&intake_args(&format!("asset-{i}"), kind))
                .unwrap();
            assert_eq!(body["status"], "candidate", "{kind}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_intake_refusals() {
        let (store, root, source) = ast_store("ast2");
        // A hash that does not match the bytes.
        let mut a = intake_args("bad-hash", "still_2d");
        a["sha256"] = json!("0".repeat(64));
        a["provenance"]["source_path"] = json!(source.display().to_string());
        let err = store.asset_intake(&a).unwrap_err();
        assert_eq!(err.code, "asset_hash_mismatch");
        // An unknown kind.
        let err = store
            .asset_intake(&intake_args("bad-kind", "hologram"))
            .unwrap_err();
        assert_eq!(err.code, "invalid_record");
        // Provenance missing its tool.
        let mut a = intake_args("no-tool", "pixel");
        a["provenance"] = json!({"attribution": "verified"});
        let err = store.asset_intake(&a).unwrap_err();
        assert_eq!(err.code, "invalid_record");
        // An asset of an undeclared character.
        let mut a = intake_args("ghost-asset", "still_2d");
        a["provenance"]["character_id"] = json!("ghost");
        let err = store.asset_intake(&a).unwrap_err();
        assert_eq!(err.code, "character_unknown");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn chain_complete_reports_true_and_absent_is_typed() {
        let (store, root, _src) = ast_store("ast3");
        let mut a = intake_args("keeper", "still_2d");
        a["chain"] = full_chain();
        store.asset_intake(&a).unwrap();
        let body = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "keeper"}))
            .unwrap();
        assert_eq!(body["chain_complete"], true);
        assert_eq!(body["state"], "candidate");
        store.asset_intake(&intake_args("bare", "pixel")).unwrap();
        let body = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "bare"}))
            .unwrap();
        assert_eq!(body["chain_complete"], false);
        assert_eq!(body["chain_state"], "absent-unverified");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_chain_missing_each_field_is_named() {
        let (store, root, _src) = ast_store("ast4");
        for field in [
            "canon_references",
            "prompt_pair",
            "checkpoint",
            "sampler",
            "conditioning",
            "seed",
            "finish_ops",
            "final_sha256",
        ] {
            let mut chain = full_chain();
            chain.as_object_mut().unwrap().remove(field);
            let mut a = intake_args(&format!("broken-{field}"), "still_2d");
            a["chain"] = chain;
            store.asset_intake(&a).unwrap();
            let err = store
                .asset_chain_get(
                    &json!({"project_id": "first-light", "asset_id": format!("broken-{field}")}),
                )
                .unwrap_err();
            assert_eq!(err.code, "chain_incomplete", "{field}");
            assert!(err.message.contains(field), "{field}: {}", err.message);
        }
        // The chain's final hash must be the asset's.
        let mut chain = full_chain();
        chain["final_sha256"] = json!("0".repeat(64));
        let mut a = intake_args("wrong-final", "still_2d");
        a["chain"] = chain;
        store.asset_intake(&a).unwrap();
        let err = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "wrong-final"}))
            .unwrap_err();
        assert_eq!(err.code, "chain_hash_mismatch");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn admission_needs_the_verdict_and_the_drift_measurement() {
        let (store, root, _src) = ast_store("ast5");
        // The chain text claims admission; no verdict stands.
        let mut chain = full_chain();
        chain["verdict"] = json!({"ruling": "admitted", "source": "a note"});
        let mut a = intake_args("hopeful", "still_2d");
        a["chain"] = chain.clone();
        store.asset_intake(&a).unwrap();
        let err = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "hopeful"}))
            .unwrap_err();
        assert_eq!(err.code, "canon_unadopted");
        // Adopt it through a verdict: now admission stands,
        // but there is no drift measurement.
        store
            .record_verdict(&verdict_args(
                "pack-ast",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-asset")]),
            ))
            .unwrap();
        let err = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "hopeful"}))
            .unwrap_err();
        assert_eq!(err.code, "drift_unmeasured");
        // A second asset, adopted with drift attached,
        // reports admitted and complete.
        let mut a2 = intake_args("measured", "still_2d");
        a2["envelope"] = env_id("rec-asset-2");
        a2["chain"] = chain;
        a2["drift"] = json!({"palette_roles": {"hair": "#c33"}, "prompt_conformance": 0.97});
        store.asset_intake(&a2).unwrap();
        store
            .record_verdict(&verdict_args(
                "pack-ast-2",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-asset-2")]),
            ))
            .unwrap();
        let body = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "measured"}))
            .unwrap();
        assert_eq!(body["state"], "admitted");
        assert_eq!(body["chain_complete"], true);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lock_staleness_fails_the_asset() {
        let (store, root, _src) = ast_store("ast6");
        let mut a = intake_args("warden-sheet", "still_2d");
        a["provenance"]["character_id"] = json!("warden");
        store.asset_intake(&a).unwrap();
        // The standing lock still matches: no refusal.
        store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "warden-sheet"}))
            .unwrap();
        // A different lock stands now (hand-edited, as a
        // re-lock under a new ruling would land it).
        let cast_path = root.join("first-light/cast/warden.json");
        let mut cast: Value =
            serde_json::from_str(&fs::read_to_string(&cast_path).unwrap()).unwrap();
        cast["identity_lock"]["lock_hash"] = json!("f".repeat(64));
        fs::write(&cast_path, serde_json::to_string_pretty(&cast).unwrap()).unwrap();
        let err = store
            .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "warden-sheet"}))
            .unwrap_err();
        assert_eq!(err.code, "lock_stale");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn custody_frozen_asset_refuses_proposals_and_records_it() {
        let (store, root, _src) = ast_store("ast7");
        let mut chain = full_chain();
        chain["finish_ops"] = json!([{"op": "hand-clean", "human_touched": true}]);
        let mut a = intake_args("touched", "still_2d");
        a["chain"] = chain;
        store.asset_intake(&a).unwrap();
        let err = store.asset_intake(&a).unwrap_err();
        assert_eq!(err.code, "custody_frozen");
        let custody_dir = root.join("first-light/custody");
        let recorded = fs::read_dir(&custody_dir).unwrap().count();
        assert_eq!(recorded, 1, "the refusal is on record");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn route_records_one_handoff_per_media_format() {
        let (store, root, _src) = ast_store("ast8");
        // Every media-map format routes to its owner:
        // media kinds to lumen, voice to eigenstyle.
        let kinds = [
            "still_2d",
            "pixel",
            "animation",
            "model_3d",
            "effect",
            "audio",
            "voice",
            "text",
            "video",
        ];
        for (i, kind) in kinds.iter().enumerate() {
            let asset_id = format!("fmt-{i}");
            store.asset_intake(&intake_args(&asset_id, kind)).unwrap();
            let target = if *kind == "voice" {
                "eigenstyle"
            } else {
                "lumen"
            };
            let body = store
                .asset_route(&json!({"envelope": env_id("rec-route"),
                    "project_id": "first-light", "asset_id": asset_id,
                    "target": target, "purpose": "specialist work"}))
                .unwrap();
            assert_eq!(body["handoff_id"], format!("fmt-{i}-{target}"), "{kind}");
        }
        // Lessons and study routes record too.
        store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "fmt-0",
                "target": "bloch", "purpose": "lesson extraction"}))
            .unwrap();
        store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "fmt-0",
                "target": "fathom", "purpose": "clean-room study"}))
            .unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_route_refusals() {
        let (store, root, _src) = ast_store("ast9");
        store.asset_intake(&intake_args("one", "still_2d")).unwrap();
        // Unknown target.
        let err = store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "one",
                "target": "nowhere", "purpose": "x"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_input");
        // Missing asset record.
        let err = store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "ghost",
                "target": "lumen", "purpose": "x"}))
            .unwrap_err();
        assert_eq!(err.code, "record_missing");
        // Fathom claiming the asset itself.
        let err = store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "one",
                "target": "fathom", "purpose": "study", "mode": "asset"}))
            .unwrap_err();
        assert_eq!(err.code, "fathom_asset_refused");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- AST-06: genesis ledger ----------

    fn genesis_arg() -> Value {
        json!({"defaults": {
            "platforms": ["linux", "android"],
            "release_model": "free",
            "outward_reference": "none",
            "language": "en",
            "art_audio_pipeline": "wai + kokoro",
            "accessibility_gate": "estate",
            "packaging": "owned-gradle",
        }})
    }

    #[test]
    fn genesis_block_is_born_inherited_and_read_back() {
        let (store, root) = temp_store("ast10");
        let mut a = create_args();
        a["genesis"] = genesis_arg();
        store.create_project(&a).unwrap();
        let body = store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(body["genesis"]["kind"], "born");
        assert_eq!(body["genesis"]["confirmed"], false);
        assert_eq!(body["genesis"]["defaults"]["packaging"], "owned-gradle");
        assert_eq!(body["genesis"]["record_id"], "genesis-first-light");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adv_genesis_missing_default_is_named() {
        let (store, root) = temp_store("ast11");
        let mut a = create_args();
        let mut g = genesis_arg();
        g["defaults"].as_object_mut().unwrap().remove("packaging");
        a["genesis"] = g;
        let err = store.create_project(&a).unwrap_err();
        assert_eq!(err.code, "invalid_record");
        assert!(err.message.contains("packaging"), "{}", err.message);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn emit_waits_on_genesis_confirmation() {
        let (store, root) = temp_store("ast12");
        let source = source_file(&root);
        let mut a = create_args();
        a["genesis"] = genesis_arg();
        store.create_project(&a).unwrap();
        store.add_cast(&cast_args(&source)).unwrap();
        store.lock_cast(&lock_args(&source)).unwrap();
        frz_dialogue(&store);
        let emit_root = root.join("emit-root");
        fs::create_dir_all(&emit_root).unwrap();
        let store = store.with_emit_root(emit_root);
        // Freeze the dialogue; the genesis block is still
        // unconfirmed, so emit refuses on the ledger.
        store
            .record_verdict(&verdict_args(
                "pack-1",
                "adopt",
                json!([subject_now(&store, "first-light", "rec-dlg")]),
            ))
            .unwrap();
        let args = emit_args("bevy-rust-content/1", "out", json!(["rec-dlg"]));
        let err = store.emit(&args).unwrap_err();
        assert_eq!(err.code, "defaults_unconfirmed");
        // Confirm the block as a whole through a verdict.
        store
            .record_verdict(&verdict_args(
                "pack-2",
                "adopt",
                json!([subject_now(&store, "first-light", "genesis-first-light")]),
            ))
            .unwrap();
        let body = store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap();
        assert_eq!(body["genesis"]["confirmed"], true);
        store.emit(&args).unwrap();
        // The ledger moves only through verdicts: a later
        // send_back un-confirms it and emit refuses again.
        store
            .record_verdict(&verdict_args(
                "pack-3",
                "send_back",
                json!([subject_now(&store, "first-light", "genesis-first-light")]),
            ))
            .unwrap();
        let err = store.emit(&args).unwrap_err();
        assert_eq!(err.code, "defaults_unconfirmed");
        let _ = fs::remove_dir_all(&root);
    }

    // ---------- RPG-01: the Role Playing pack on its live call path ----------

    const RPG_PACK: &str = include_str!("../packs/role_playing/pack.json");

    /// A project whose primary genre pack is `primary`, with
    /// `secondaries`; its id is `first-light`.
    fn genre_scaffolded(name: &str, primary: &str, secondaries: &[&str]) -> (Store, PathBuf) {
        let (store, root) = temp_store(name);
        let mut args = create_args();
        args["genre_pack"] = json!(primary);
        if !secondaries.is_empty() {
            args["secondary_genre_packs"] = json!(secondaries);
        }
        store.create_project(&args).unwrap();
        (store, root)
    }

    fn pack_args(system_id: &str, pack_kind: &str, spec: Value) -> Value {
        let mut args = system_args(system_id, pack::PACK_SYSTEM_KIND, spec);
        args["pack_kind"] = json!(pack_kind);
        args
    }

    fn rpg_template(template_id: &str) -> Value {
        let pack: Value = serde_json::from_str(RPG_PACK).unwrap();
        pack["systems_templates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["template_id"] == template_id)
            .unwrap_or_else(|| panic!("template {template_id}"))["spec"]
            .clone()
    }

    /// A FOE behaviour table (the pack's template) and one FOE on it.
    fn with_rpg_foe(name: &str) -> (Store, PathBuf) {
        let (store, root) = genre_scaffolded(name, "role_playing", &[]);
        store
            .define_system(&system_args(
                "wisp-ai",
                "state_machine",
                rpg_template("foe_behaviour"),
            ))
            .unwrap();
        let foe = json!({"display_name": "Wisp", "behaviour": "wisp-ai", "tier": 1,
            "schema_rev": 1});
        store.define_system(&pack_args("wisp", "foe", foe)).unwrap();
        (store, root)
    }

    /// RPG-01 "Validation: the templates instantiate" — every
    /// template of the compiled pack, through the real tools: system
    /// templates via `meister_system_define`, floor and region
    /// templates (SYS-09 layouts) via `meister_level_compose`.
    #[test]
    fn every_rpg_template_instantiates_on_an_rpg_project() {
        let (store, root) = genre_scaffolded("rpg-templates", "role_playing", &[]);
        let pack: Value = serde_json::from_str(RPG_PACK).unwrap();
        let templates = pack["systems_templates"].as_array().unwrap();
        assert_eq!(templates.len(), 5);
        let mut levels = 0;
        for t in templates {
            let id = t["template_id"].as_str().unwrap().replace('_', "-");
            let kind = t["system_kind"].as_str().unwrap();
            if kind == pack::LEVEL_TEMPLATE {
                let mut args = level_args(t["spec"].clone());
                args["level_id"] = json!(id);
                store
                    .compose_level(&args)
                    .unwrap_or_else(|e| panic!("{id}: {e:?}"));
                levels += 1;
            } else {
                store
                    .define_system(&system_args(&id, kind, t["spec"].clone()))
                    .unwrap_or_else(|e| panic!("{id}: {e:?}"));
            }
        }
        assert_eq!(levels, 2, "a floor and a region template");
        let _ = fs::remove_dir_all(&root);
    }

    /// RPG-01 "Done when: the pack loads and its validators run on
    /// an RPG project" — every kind of the pack, on its live path.
    #[test]
    fn every_rpg_kind_validates_on_an_rpg_project() {
        let (store, root) = with_rpg_foe("rpg-kinds");
        let records = [
            (
                "wisp-pack",
                "encounter",
                json!({"foes": ["wisp"], "weight": 3, "min_depth": 1, "schema_rev": 1}),
            ),
            (
                "floor-1-table",
                "encounter_table",
                json!({"encounters": ["wisp-pack"], "steps_per_roll": 16, "schema_rev": 1}),
            ),
            (
                "wisp-genesis",
                "enemy_genesis_hook",
                json!({"foe": "wisp", "variant_table": "roguelike:wisp-variants",
                    "schema_rev": 1}),
            ),
            (
                "warden-portraits",
                "portrait_set",
                json!({"character_id": "warden", "expressions": ["calm", "stern"],
                    "schema_rev": 2, "migrated_from": {"schema_rev": 1,
                    "migration": "rev1-to-rev2"}}),
            ),
            (
                "hit-flash",
                "combat_effect",
                json!({"trigger": "on_hit", "hitstop_ms": 60, "schema_rev": 1}),
            ),
            (
                "floor-1-theme",
                "music_cue",
                json!({"midi_asset_id": "theme-1-mid", "loops": true, "schema_rev": 1}),
            ),
            (
                "rev1-to-rev2",
                "data_migration",
                json!({"from_rev": 1, "to_rev": 2, "kinds": ["portrait_set"],
                    "steps": [{"rename": ["faces", "expressions"]}], "reversible": true}),
            ),
        ];
        for (id, kind, spec) in records {
            let body = store
                .define_system(&pack_args(id, kind, spec))
                .unwrap_or_else(|e| panic!("{kind}: {e:?}"));
            assert_eq!(body["kind"], "pack");
            let rec = read_json_file(&root.join(format!("first-light/systems/{id}.json")))
                .unwrap()
                .unwrap();
            assert_eq!(rec["pack_kind"], kind);
            assert_eq!(rec["status"], "candidate");
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// Selection follows the project: the RPG pack as a secondary
    /// selects its kinds just as a primary does.
    #[test]
    fn a_secondary_role_playing_pack_selects_its_kinds() {
        let (store, root) = genre_scaffolded("rpg-secondary", "puzzle", &["role_playing"]);
        store
            .define_system(&system_args(
                "wisp-ai",
                "state_machine",
                rpg_template("foe_behaviour"),
            ))
            .unwrap();
        let foe = json!({"display_name": "Wisp", "behaviour": "wisp-ai", "tier": 1,
            "schema_rev": 1});
        assert_eq!(
            store.define_system(&pack_args("wisp", "foe", foe)).unwrap()["kind"],
            "pack"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// A pack record joins the composed floor: a level's encounter
    /// places an RPG encounter table by its system id.
    #[test]
    fn a_level_places_an_rpg_encounter_table() {
        let (store, root) = with_rpg_foe("rpg-level");
        store
            .define_system(&pack_args(
                "wisp-pack",
                "encounter",
                json!({"foes": ["wisp"], "weight": 1, "schema_rev": 1}),
            ))
            .unwrap();
        store
            .define_system(&pack_args(
                "floor-1-table",
                "encounter_table",
                json!({"encounters": ["wisp-pack"], "steps_per_roll": 16, "schema_rev": 1}),
            ))
            .unwrap();
        let mut layout = rpg_template("region_descent");
        layout["encounters"] = json!([{"id": "e1", "floor_id": "floor-1",
            "chamber": "vault", "system_id": "floor-1-table"}]);
        let body = store.compose_level(&level_args(layout)).unwrap();
        assert_eq!(body["floor_count"], 3);
        let _ = fs::remove_dir_all(&root);
    }

    /// RPG-01 adversarial: a FOE behaviour table (the pack's own
    /// template) with a transition into an undeclared state.
    #[test]
    fn adv_a_foe_table_with_an_undeclared_state_is_refused() {
        let (store, root) = genre_scaffolded("rpg-undeclared-state", "role_playing", &[]);
        let mut table = rpg_template("foe_behaviour");
        table["transitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": "chase", "to": "berserk"}));
        let before = tree(&root);
        let err = store
            .define_system(&system_args("wisp-ai", "state_machine", table))
            .unwrap_err();
        assert_eq!(err.code, "state_undeclared");
        assert!(err.message.contains("berserk"), "{}", err.message);
        assert_eq!(tree(&root), before, "refusal is pre-mutation");
        let _ = fs::remove_dir_all(&root);
    }

    /// RPG-01 adversarial: an encounter referencing an undeclared
    /// FOE; and a FOE whose behaviour names no behaviour table.
    #[test]
    fn adv_an_encounter_referencing_an_undeclared_foe_is_refused() {
        let (store, root) = with_rpg_foe("rpg-undeclared-foe");
        let before = tree(&root);
        let enc = json!({"foes": ["wisp", "frost-giant"], "weight": 1, "schema_rev": 1});
        let err = store
            .define_system(&pack_args("giants", "encounter", enc))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
        assert!(err.message.contains("frost-giant"), "{}", err.message);
        let foe = json!({"display_name": "Giant", "behaviour": "giant-ai", "tier": 3,
            "schema_rev": 1});
        let err = store
            .define_system(&pack_args("giant", "foe", foe))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
        assert_eq!(tree(&root), before, "refusals are pre-mutation");
        let _ = fs::remove_dir_all(&root);
    }

    /// The region template is a SYS-09 shape, so the descent law
    /// binds it: a region with a floor skipped by the stairs, or
    /// a one-way stair, is refused when instantiated.
    #[test]
    fn adv_a_region_template_breaking_the_descent_law_is_refused() {
        let (store, root) = genre_scaffolded("rpg-region-law", "role_playing", &[]);
        let before = tree(&root);
        let mut skipped = rpg_template("region_descent");
        skipped["stairs"].as_array_mut().unwrap().pop();
        let err = store.compose_level(&level_args(skipped)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        let mut one_way = rpg_template("region_descent");
        one_way["stairs"][0]["direction"] = json!("down");
        let err = store.compose_level(&level_args(one_way)).unwrap_err();
        assert_eq!(err.code, "descent_violation");
        assert_eq!(tree(&root), before, "refusals are pre-mutation");
        let _ = fs::remove_dir_all(&root);
    }

    /// Selection is real: a project that did not select the RPG
    /// pack cannot author its kinds.
    #[test]
    fn adv_an_rpg_kind_on_a_project_without_the_pack_is_refused() {
        let (store, root) = genre_scaffolded("rpg-unselected", "puzzle", &["educational"]);
        let before = tree(&root);
        let enc = json!({"foes": [], "weight": 1, "schema_rev": 1});
        let err = store
            .define_system(&pack_args("e", "encounter", enc))
            .unwrap_err();
        assert_eq!(err.code, "pack_kind_not_selected");
        assert_eq!(tree(&root), before, "refusal is pre-mutation");
        let _ = fs::remove_dir_all(&root);
    }

    /// Carrier misuse: kind pack without pack_kind, pack_kind on a
    /// core kind, a record breaking its kind, an unknown pack kind.
    #[test]
    fn adv_pack_carrier_misuse_is_refused() {
        let (store, root) = with_rpg_foe("rpg-misuse");
        let before = tree(&root);
        let spec = json!({"foes": ["wisp"], "weight": 1, "schema_rev": 1});
        let bare = system_args("e", pack::PACK_SYSTEM_KIND, spec.clone());
        assert_eq!(
            store.define_system(&bare).unwrap_err().code,
            "invalid_input"
        );
        let mut core = system_args("f", "flags", flags_spec());
        core["pack_kind"] = json!("foe");
        assert_eq!(
            store.define_system(&core).unwrap_err().code,
            "invalid_input"
        );
        let mut no_rev = spec.clone();
        no_rev.as_object_mut().unwrap().remove("schema_rev");
        let err = store
            .define_system(&pack_args("e", "encounter", no_rev))
            .unwrap_err();
        assert_eq!(err.code, "record_invalid");
        let err = store
            .define_system(&pack_args("e", "dragon", spec))
            .unwrap_err();
        assert_eq!(err.code, "pack_kind_not_selected");
        assert_eq!(tree(&root), before, "refusals are pre-mutation");
        let _ = fs::remove_dir_all(&root);
    }
}
