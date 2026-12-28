//! Playtest-graph nodes and the Ren'Py / content-module emitters. (Split from `store.rs`, 2026-12-25.)

use super::census::dag_recommended_edges;
use super::support::canonical_json;
use super::*;

/// One node of a playtest graph, normalized from a dialogue
/// line or a story beat.
pub(super) struct PlayNode {
    pub(super) id: String,
    pub(super) edges: Vec<String>,
    pub(super) ending: bool,
}

/// Normalize a dialogue record into playtest nodes: a line's
/// edges are its choices when it has them, else the next line
/// in authored order; a line with no way onward is an ending.
pub(super) fn dialogue_nodes(record: &Value) -> Vec<PlayNode> {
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
pub(super) fn story_nodes(record: &Value) -> Vec<PlayNode> {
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
pub(super) fn record_hash(record: &Value) -> String {
    sha256_hex(canonical_json(record).as_bytes())
}

/// The emitters this build carries (EMT-01..03, M2, M1,
/// G-L3, and the web kit fold of 2026-12-27).
pub(crate) const EMITTERS: [&str; 9] = [
    "bevy-rust-content/1",
    "bevy-shell/1",
    "faceparams-clip/1",
    "ink-json/1",
    "lumen-lvn/1",
    "param-inject/1",
    "renpy-vn/1",
    "style-canon-clip/1",
    "web-bundle/1",
];

/// The fixed VN presenter `web-bundle/1` emits as
/// `game.js`: the kit runtime's stage form (hero on a
/// stage, lines in the HUD) with the story placeholder
/// replaced by the canon as data at emission time.
pub(super) const WEB_VN_PRESENTER: &str = r##"// Meister web-bundle/1 presenter — emitted by meister_emit
// (emitter web-bundle/1, kit fold 2026-12-27) as the game.js
// of a web-bundle project. Do not edit by hand: the canon
// below is data emitted from the project's frozen dialogue
// records, and the packager (package-game.mjs) ships this
// file beside the composed game.glb + level.json.
// Subject set: /*__SET_HASH__*/
//
// The presenter is deliberately small: the hero stands on
// the stage and slowly turns; the canon plays line by line
// in the HUD. A line's conditions gate its presentation
// (a line whose conditions fail is skipped, effects and
// all); a presented line's effects apply as it appears.
// Lines with choices wait for a pick (number keys, or
// __webvn.choose(i)); any other line advances on Space /
// Enter / click, or __webvn.advance(). Play runs through
// the dialogues in emitted order and ends done.
import { createRuntime, loadGLB } from './runtime.js';
import * as m4 from './mat4.js';

const STORY = /*__STORY__*/;

const hud = document.getElementById('hud');
const canvas = document.getElementById('game');
window.__webvn = { ready: false };

// Presentation switch, carried from the kit's proof games:
// ?present=off runs everything except the canvas present,
// which headless SwiftShader surfaces do not survive.
const PRESENT = new URLSearchParams(location.search).get('present') !== 'off';

try {
  const level = await (await fetch('./level.json')).json();
  const rt = await createRuntime({ canvas });
  const scene = await loadGLB(rt, './game.glb');
  const heroNode = scene.nodes.find((n) => n.name === level.heroNode);
  if (!heroNode) throw new Error(`hero node "${level.heroNode}" not in scene`);
  const heroBase0 = heroNode.base;

  const size = level.ground.size;
  const center = [0, level.groundY + 0.5, 0];
  const eye = [0, level.groundY + size * 0.55, size * 0.66];
  const camera = {
    eye, center, fovY: 0.75, near: 0.1, far: 100,
    view: m4.lookAt(eye, center, [0, 1, 0]),
  };

  const flags = { ...STORY.flags };
  const holds = (line) => (line.conditions || []).every((c) =>
    c.equals === undefined ? !!flags[c.flag] : flags[c.flag] === c.equals);
  const applyEffects = (line) => {
    for (const e of line.effects || []) flags[e.flag] = e.set;
  };

  // Play position: dialogue index + line index into STORY.
  let di = 0;
  let li = 0;
  let done = false;
  // Move to the next presentable line at or after (di, li),
  // applying each presented line's effects as it lands.
  function settle() {
    while (di < STORY.dialogues.length) {
      const lines = STORY.dialogues[di].lines;
      if (li >= lines.length) { di += 1; li = 0; continue; }
      const line = lines[li];
      if (!holds(line)) { li += 1; continue; }
      applyEffects(line);
      done = false;
      return;
    }
    done = true;
  }
  settle();

  const currentLine = () => (done ? null : STORY.dialogues[di].lines[li]);

  function hudText() {
    const line = currentLine();
    if (!line) return `${STORY.title} — End`;
    let text = line.speaker ? `${line.speaker} — ${line.text}` : line.text;
    if (line.choices && line.choices.length) {
      text += '  ' + line.choices.map((c, i) => `[${i + 1}] ${c.label}`).join('  ');
    } else {
      text += '  (Space to continue)';
    }
    return text;
  }

  function advance() {
    const line = currentLine();
    if (!line || (line.choices && line.choices.length)) return;
    li += 1;
    settle();
    hud.textContent = hudText();
  }

  function choose(i) {
    const line = currentLine();
    if (!line || !line.choices || !line.choices[i]) return;
    const target = line.choices[i].target;
    const lines = STORY.dialogues[di].lines;
    const at = lines.findIndex((l) => l.id === target);
    if (at < 0) return;
    li = at;
    settle();
    hud.textContent = hudText();
  }

  window.addEventListener('keydown', (e) => {
    const line = currentLine();
    if (line && line.choices && line.choices.length && /^[1-9]$/.test(e.key)) {
      choose(Number(e.key) - 1);
    } else if (e.code === 'Space' || e.code === 'Enter') {
      e.preventDefault();
      advance();
    }
  });
  canvas.addEventListener('click', advance);

  const yawQuat = (a) => [0, Math.sin(a / 2), 0, Math.cos(a / 2)];
  const frame = (now) => {
    heroNode.base = m4.multiply(m4.fromTRS([0, 0, 0], yawQuat(now / 1000 * 0.3), [1, 1, 1]), heroBase0);
    scene.update();
    if (PRESENT) rt.render(scene, camera);
    requestAnimationFrame(frame);
  };
  hud.textContent = hudText();
  requestAnimationFrame(frame);

  window.__webvn = {
    ready: true,
    current() {
      const line = currentLine();
      if (!line) return null;
      return {
        dialogue: STORY.dialogues[di].id,
        id: line.id,
        speaker: line.speaker,
        text: line.text,
        choices: (line.choices || []).map((c) => c.label),
      };
    },
    advance,
    choose,
    flags: () => ({ ...flags }),
    get done() { return done; },
  };
} catch (e) {
  window.__webvn = { ready: false, error: `${e && e.code ? e.code + ': ' : ''}${e && e.message ? e.message : String(e)}` };
  hud.textContent = 'ERROR ' + window.__webvn.error;
}
"##;

/// Escape a string into a Rust string literal body.
pub(super) fn escape_rust_str(text: &str) -> String {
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
pub(super) fn subject_module(record: &Value) -> (String, String) {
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
pub(super) fn rpy_ident(id: &str) -> String {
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
pub(super) fn rpy_literal(value: &Value) -> String {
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
pub(super) fn rpy_escape_string(text: &str) -> String {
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
pub(super) fn rpy_escape_text(text: &str) -> String {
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
pub(super) fn render_renpy_line(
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

/// An LVN literal for a JSON scalar (flag initials, condition
/// comparisons, effect assignments). LVN has no null, object,
/// or array literal: a non-scalar value refuses by name.
pub(super) fn lvn_literal(value: &Value) -> StoreResult<String> {
    match value {
        Value::Bool(b) => Ok(b.to_string()),
        Value::Number(n) => Ok(n.to_string()),
        Value::String(s) => Ok(format!("\"{}\"", lvn_escape_string(s))),
        _ => Err(StoreError::new(
            "flag_value_unsupported",
            format!("LVN literals are scalars; {value} has no LVN form"),
        )),
    }
}

/// Escape a string for an LVN double-quoted string literal.
/// The LVN parser's whole escape set is `\"`, `\\`, `\n`,
/// `\t`, `\{`; a carriage return folds to `\n`.
pub(super) fn lvn_escape_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// Escape dialogue text for an LVN say statement: string
/// escapes plus `{` -> `\{`, so meister text is never read as
/// an LVN pace mark, interpolation, or variation construct.
pub(super) fn lvn_escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '{' => out.push_str("\\{"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// An LVN `menu:` block at the given indent (in 4-space
/// units): every branch jumps to its target block, so the
/// menu is a valid block ending.
fn render_lvn_menu(choices: &[(String, String)], indent: usize) -> String {
    let pad = "    ".repeat(indent);
    let mut out = format!("{pad}menu:\n");
    for (label, target) in choices {
        out.push_str(&format!("{pad}    \"{}\":\n", lvn_escape_text(label)));
        out.push_str(&format!("{pad}        jump {target}\n"));
    }
    out
}

/// Render one dialogue line as the body of its LVN block (the
/// block line itself is the caller's). Conditions guard the
/// say (and its menu); effects assign after the say; a line
/// without choices ends in an explicit jump to `next`.
/// Guard shapes, each verified against the LVN compiler:
/// no conditions — content, then menu or jump; conditions
/// without choices — an `if` over the content (if-bodies
/// rejoin structurally), then the jump; conditions with
/// choices — an `if not (…)` guard jump, then the content
/// and its menu at block level.
pub(super) fn render_lvn_line(
    line: &Value,
    next: &str,
    dialogue: &Value,
    label_of: &dyn Fn(&Value, &Value) -> String,
    speaker_lvn: &BTreeMap<String, String>,
    flag_lvn: &BTreeMap<String, String>,
) -> StoreResult<String> {
    let speaker = line["speaker"].as_str().unwrap_or("");
    let text = lvn_escape_text(line["text"].as_str().unwrap_or(""));
    let say = match speaker_lvn.get(speaker) {
        Some(actor) => format!("{actor} \"{text}\""),
        None => format!("\"{text}\""),
    };
    let mut conditions: Vec<String> = Vec::new();
    if let Some(list) = line["conditions"].as_array() {
        for entry in list {
            let Some(flag) = entry["flag"].as_str() else {
                continue;
            };
            let Some(name) = flag_lvn.get(flag) else {
                continue;
            };
            let equals = entry.get("equals").cloned().unwrap_or(json!(true));
            conditions.push(format!("f.{name} == {}", lvn_literal(&equals)?));
        }
    }
    let mut effects: Vec<String> = Vec::new();
    if let Some(list) = line["effects"].as_array() {
        for entry in list {
            let Some(flag) = entry["flag"].as_str() else {
                continue;
            };
            let Some(name) = flag_lvn.get(flag) else {
                continue;
            };
            let set = entry.get("set").cloned().unwrap_or(json!(true));
            effects.push(format!("set f.{name} = {}", lvn_literal(&set)?));
        }
    }
    let mut choices: Vec<(String, String)> = Vec::new();
    if let Some(list) = line["choices"].as_array() {
        for choice in list {
            let (Some(label), Some(target_id)) =
                (choice["label"].as_str(), choice["target"].as_str())
            else {
                continue;
            };
            let target_line = json!({"id": target_id});
            choices.push((label.to_string(), label_of(dialogue, &target_line)));
        }
    }

    let mut content: Vec<String> = vec![say];
    content.extend(effects);
    let mut out = String::new();
    if conditions.is_empty() {
        for stmt in &content {
            out.push_str(&format!("    {stmt}\n"));
        }
        if choices.is_empty() {
            out.push_str(&format!("    jump {next}\n"));
        } else {
            out.push_str(&render_lvn_menu(&choices, 1));
        }
    } else if choices.is_empty() {
        out.push_str(&format!("    if {}:\n", conditions.join(" and ")));
        for stmt in &content {
            out.push_str(&format!("        {stmt}\n"));
        }
        out.push_str(&format!("    jump {next}\n"));
    } else {
        out.push_str(&format!("    if not ({}):\n", conditions.join(" and ")));
        out.push_str(&format!("        jump {next}\n"));
        for stmt in &content {
            out.push_str(&format!("    {stmt}\n"));
        }
        out.push_str(&render_lvn_menu(&choices, 1));
    }
    Ok(out)
}
/// One generated content module: the frozen record's
/// canonical JSON as a const, under a header naming the
/// emitter, the subject set, and the source record.
pub(super) fn content_module(
    emitter: &str,
    set_hash: &str,
    record: &Value,
) -> (String, String, String) {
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
pub(super) fn recommended_guidance(module: &str, record: &Value) -> String {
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
pub(super) const CHAIN_FIELDS: [&str; 8] = [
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
pub(super) fn chain_field_present(chain: &Value, field: &str) -> bool {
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
pub(super) fn chain_has_custody_node(chain: &Value) -> bool {
    chain["finish_ops"]
        .as_array()
        .is_some_and(|ops| ops.iter().any(|op| op["human_touched"] == json!(true)))
}

/// The seven genesis defaults (AST-06): every project
/// born with a genesis block names all seven; each starts
/// `inherited` and the block is confirmed as a whole
/// through `meister_verdict_record`.
pub(super) const GENESIS_KEYS: [&str; 7] = [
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
pub(super) fn genesis_block(args: &Value, project_id: &str) -> StoreResult<Value> {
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

// ---------- param-inject/1 (VTuber grill item 1, 2026-12-28) ----------
//
// Meister does not drive a model live; it authors the drive
// profile a produced game ships. A `param_inject` system record
// carries one plugin's spec {capabilities?, custom_parameters?,
// injections?}; the `param-inject/1` emitter validates the
// combined profile against the estate param-inject/1 spec and
// emits it as one `param-inject.json`. Refusals carry the
// spec's own errorIDs as store codes.

/// The `estate-faceparams/1` built-ins, fixed: (id, min, max, default).
pub(super) const BUILTIN_PARAMETERS: [(&str, f64, f64, f64); 11] = [
    ("ParamAngleX", -30.0, 30.0, 0.0),
    ("ParamAngleY", -30.0, 30.0, 0.0),
    ("ParamAngleZ", -30.0, 30.0, 0.0),
    ("ParamEyeLOpen", 0.0, 1.0, 1.0),
    ("ParamEyeROpen", 0.0, 1.0, 1.0),
    ("ParamEyeBallX", -1.0, 1.0, 0.0),
    ("ParamEyeBallY", -1.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
];

pub(super) const PARAM_INJECT_WATCHDOG_MS: u64 = 1000;
pub(super) const PARAM_INJECT_GLOBAL_CAP: usize = 300;
pub(super) const PARAM_INJECT_PER_PLUGIN_CAP: usize = 100;
pub(super) const PARAM_INJECT_CAPABILITIES: [&str; 3] =
    ["create_parameters", "inject_parameters", "subscribe_events"];

fn pi_invalid(message: impl Into<String>) -> StoreError {
    StoreError::new("parameter_invalid", message)
}

fn pi_number(value: Option<&Value>, what: &str) -> StoreResult<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .ok_or_else(|| pi_invalid(format!("{what} must be a finite number")))
}

/// One spec's custom parameters, validated and returned as authored.
pub(super) fn pi_custom_parameters(spec: &Value) -> StoreResult<Vec<Value>> {
    let Some(list) = spec.get("custom_parameters") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| pi_invalid("custom_parameters must be an array"))?;
    if list.len() > PARAM_INJECT_PER_PLUGIN_CAP {
        return Err(StoreError::new(
            "parameter_cap_exceeded",
            format!(
                "{} custom parameters exceeds the per-plugin cap of {PARAM_INJECT_PER_PLUGIN_CAP}",
                list.len()
            ),
        ));
    }
    let mut seen: BTreeSet<String> = BUILTIN_PARAMETERS.iter().map(|p| p.0.to_string()).collect();
    for entry in list {
        let name = entry["parameterName"]
            .as_str()
            .ok_or_else(|| pi_invalid("a custom parameter needs a parameterName string"))?;
        let valid_name = !name.is_empty()
            && name.len() <= 64
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_name {
            return Err(pi_invalid(format!(
                "parameter name {name:?} must match [A-Za-z0-9_]{{1,64}}"
            )));
        }
        if !entry["explanation"].is_string() {
            return Err(pi_invalid(format!(
                "parameter {name} needs an explanation string"
            )));
        }
        if !seen.insert(name.to_string()) {
            return Err(StoreError::new(
                "parameter_exists",
                format!(
                    "parameter {name} collides with a built-in or an existing custom parameter"
                ),
            ));
        }
        let min = pi_number(entry.get("min"), &format!("parameter {name} min"))?;
        let max = pi_number(entry.get("max"), &format!("parameter {name} max"))?;
        let default = pi_number(
            entry.get("defaultValue"),
            &format!("parameter {name} defaultValue"),
        )?;
        if min >= max || default < min || default > max {
            return Err(pi_invalid(format!(
                "parameter {name} needs min < max with defaultValue inside the range"
            )));
        }
    }
    Ok(list.clone())
}

/// One spec's capability set (default: inject only), sorted.
pub(super) fn pi_capabilities(spec: &Value) -> StoreResult<Vec<String>> {
    let Some(list) = spec.get("capabilities") else {
        return Ok(vec!["inject_parameters".to_string()]);
    };
    let list = list
        .as_array()
        .ok_or_else(|| pi_invalid("capabilities must be an array"))?;
    let mut out: BTreeSet<String> = BTreeSet::new();
    for entry in list {
        let cap = entry
            .as_str()
            .ok_or_else(|| pi_invalid("capabilities must be strings"))?;
        if !PARAM_INJECT_CAPABILITIES.contains(&cap) {
            return Err(pi_invalid(format!("unknown capability {cap}")));
        }
        out.insert(cap.to_string());
    }
    Ok(out.into_iter().collect())
}

/// One spec's seed injections, normalized (weight defaulted to
/// 1.0), validated against the known parameter ids.
pub(super) fn pi_injections(spec: &Value, known: &BTreeSet<String>) -> StoreResult<Vec<Value>> {
    let Some(list) = spec.get("injections") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| pi_invalid("injections must be an array"))?;
    let mut out = Vec::new();
    for entry in list {
        let mode = entry["mode"].as_str().unwrap_or("set");
        if !["set", "add"].contains(&mode) {
            return Err(pi_invalid(format!(
                "injection mode {mode:?} must be set or add"
            )));
        }
        let face_found = entry.get("faceFound").cloned().unwrap_or(json!(false));
        if !face_found.is_boolean() {
            return Err(pi_invalid("injection faceFound must be a boolean"));
        }
        let values = entry["values"]
            .as_array()
            .ok_or_else(|| pi_invalid("an injection needs a values array"))?;
        let mut norm_values = Vec::new();
        for value in values {
            let id = value["id"]
                .as_str()
                .ok_or_else(|| pi_invalid("an injection value needs an id string"))?;
            if !known.contains(id) {
                return Err(StoreError::new(
                    "parameter_unknown",
                    format!("injection names unknown parameter {id}"),
                ));
            }
            pi_number(value.get("value"), &format!("injection value for {id}"))?;
            let weight = match value.get("weight") {
                None => 1.0,
                Some(w) => {
                    let w = pi_number(Some(w), &format!("injection weight for {id}"))?;
                    if !(0.0..=1.0).contains(&w) {
                        return Err(StoreError::new(
                            "weight_out_of_range",
                            format!("injection weight {w} for {id} is outside 0..=1"),
                        ));
                    }
                    w
                }
            };
            norm_values.push(json!({"id": id, "value": value["value"], "weight": weight}));
        }
        out.push(json!({"faceFound": face_found, "mode": mode, "values": norm_values}));
    }
    Ok(out)
}

/// Validate one `param_inject` system spec on its own (define time).
pub(super) fn validate_param_inject_spec(spec: &Value) -> StoreResult<()> {
    let customs = pi_custom_parameters(spec)?;
    pi_capabilities(spec)?;
    let mut known: BTreeSet<String> = BUILTIN_PARAMETERS.iter().map(|p| p.0.to_string()).collect();
    for entry in &customs {
        known.insert(
            entry["parameterName"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
    }
    pi_injections(spec, &known)?;
    Ok(())
}

/// Build the emitted drive profile from frozen `param_inject`
/// system records: combined registry, cross-record collisions,
/// the global cap, and injections against the combined registry.
pub(super) fn param_inject_profile(
    records: &[(String, Value)],
    set_hash: &str,
) -> StoreResult<Value> {
    let mut subjects: Vec<&Value> = Vec::new();
    for (_, record) in records {
        if record["record_type"].as_str() != Some("meister_system")
            || record["kind"].as_str() != Some("param_inject")
        {
            return Err(StoreError::new(
                "subject_kind",
                format!(
                    "emitter param-inject/1 takes param_inject system records only; subject {} is {}",
                    record["envelope"]["record_id"].as_str().unwrap_or("?"),
                    record["kind"].as_str().unwrap_or("?"),
                ),
            ));
        }
        subjects.push(record);
    }
    subjects.sort_by(|a, b| {
        a["system_id"]
            .as_str()
            .unwrap_or("")
            .cmp(b["system_id"].as_str().unwrap_or(""))
    });

    let mut parameters: Vec<Value> = BUILTIN_PARAMETERS
        .iter()
        .map(|(id, min, max, default)| {
            json!({"id": id, "min": min, "max": max, "defaultValue": default, "builtin": true})
        })
        .collect();
    let mut known: BTreeSet<String> = BUILTIN_PARAMETERS.iter().map(|p| p.0.to_string()).collect();
    let mut capabilities: BTreeSet<String> = BTreeSet::new();
    let mut specs: Vec<&Value> = Vec::new();
    let mut custom_total = 0usize;
    for record in &subjects {
        let spec = &record["spec"];
        let customs = pi_custom_parameters(spec)?;
        custom_total += customs.len();
        if custom_total > PARAM_INJECT_GLOBAL_CAP {
            return Err(StoreError::new(
                "parameter_cap_exceeded",
                format!(
                    "{custom_total} custom parameters exceeds the global cap of {PARAM_INJECT_GLOBAL_CAP}"
                ),
            ));
        }
        for entry in &customs {
            let name = entry["parameterName"].as_str().unwrap_or_default();
            if !known.insert(name.to_string()) {
                return Err(StoreError::new(
                    "parameter_exists",
                    format!("parameter {name} is defined by more than one subject"),
                ));
            }
            parameters.push(json!({
                "id": name,
                "explanation": entry["explanation"],
                "min": entry["min"],
                "max": entry["max"],
                "defaultValue": entry["defaultValue"],
                "builtin": false,
                "plugin": record["system_id"].as_str().unwrap_or(""),
            }));
        }
        capabilities.extend(pi_capabilities(spec)?);
        specs.push(spec);
    }
    let mut injections = Vec::new();
    for spec in &specs {
        injections.extend(pi_injections(spec, &known)?);
    }

    Ok(json!({
        "format": "param-inject/1",
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "subject_set_hash": set_hash,
        "transport": {"protocol": "websocket-json", "host": "localhost", "default_port": 8001},
        "auth": {"token": "consent-token", "token_min_bits": 128,
                 "refusals": ["not_authenticated", "auth_token_invalid", "permission_denied"]},
        "message_types": ["AuthenticationTokenRequest", "AuthenticationRequest",
            "RevokeAuthenticationRequest", "CreateParameterRequest", "DeleteParameterRequest",
            "ParameterListRequest", "InjectParameterDataRequest", "SubscribeEventsRequest"],
        "capabilities": capabilities.into_iter().collect::<Vec<_>>(),
        "parameters": parameters,
        "custom_parameter_caps": {"global": PARAM_INJECT_GLOBAL_CAP, "per_plugin": PARAM_INJECT_PER_PLUGIN_CAP},
        "injection": {"modes": ["set", "add"], "watchdog_ms": PARAM_INJECT_WATCHDOG_MS,
            "weight_min": 0, "weight_max": 1, "weight_default": 1,
            "value_clamping": "parameter_range", "unknown_parameter_refusal": "parameter_unknown",
            "set_beats_add": true, "resolved_format": "estate-faceparams/1"},
        "injections": injections,
    }))
}
