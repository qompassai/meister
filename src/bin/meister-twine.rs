//! meister-twine — the estate Twine/Twee pipeline CLI.
//!
//! This is a pipeline CLI, not an MCP tool: meister's plan of record
//! keeps genre packs as data plus emitters and adds zero MCP tools
//! for them. The CLI owns four bounded jobs:
//!
//! * `validate` — parse Twee 3 source and refuse broken stories
//!   before any compiler runs (duplicate passages, dangling links,
//!   malformed StoryData, unbalanced SugarCube block macros,
//!   unreachable story passages, and pin mismatches all fail).
//! * `bridge` — emit the loss-aware story-data projection that the
//!   VN-2 ink-JSON interchange will consume. The projection is NOT
//!   runnable ink JSON; its `status` field says so, and its `losses`
//!   list names everything the projection does not translate.
//! * `build` — validate, verify the pinned Tweego/SugarCube
//!   toolchain by hash, compile, and wrap the compiled story in the
//!   standard estate host shell with a deterministic manifest.
//! * `toolchain` — verify the pinned toolchain alone.
//! * `prove` — re-verify an existing build output on demand,
//!   through the schisma embedding in `twine_prove` (DESIGN §6
//!   maker checks). `build` also proves its fresh output in-band,
//!   observe-mode: the verdict rides in the build's JSON and never
//!   changes the build's exit status. `MEISTER_TWINE_PROVE=0`
//!   skips the in-build proving (overhead measurement); the `prove`
//!   verb is unaffected and gates: exit 0 on PASS, 2 on FAIL.
//!
//! Lane law: every command that touches story content requires an
//! explicit `--origin-lane qompass` and `--content-label sfw`.
//! Anything else is refused before the source is read. Meister is
//! the SFW lane; this pipeline never processes unclassified or
//! NSFW-labelled input.

#[path = "../hash.rs"]
mod hash;
#[path = "../twine_prove.rs"]
mod prove;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::{Value, json};

const TWEEGO_VERSION: &str = "2.1.1";
const TWEEGO_BINARY_SHA256: &str =
    "7270b8827c6f079d4429d328af347714bb226dc42a4b7a1f4a3afaf41d833066";
const TWEEGO_ARCHIVE_SHA256: &str =
    "2ed11c3aa66c88ec5382b51061c7782152632b88916777428ab57a66feb7e5aa";
const FORMAT_NAME: &str = "SugarCube";
const FORMAT_VERSION: &str = "2.37.3";
const FORMAT_SHA256: &str = "64ccdac806a162d250273aba3c39aee85765fedab4cf70e6176154a8c34b8820";
// The format is its own pinned artifact since the 2026-11-30 re-pin:
// sugarcube-2.37.3-for-twine-2.1-local.zip from the SugarCube-2
// project's v2.37.3 release. The compiler pin above is unchanged.
const FORMAT_ARCHIVE_SHA256: &str =
    "da00a8c15ec4e88a9e231a3ff6c516c57055f84231bb999f869ed34ade353dab";

const MAX_SOURCE_BYTES: usize = 1_048_576;
const MAX_PASSAGES: usize = 512;
const MAX_LINKS: usize = 4_096;

const HOST_SHELL: &str = include_str!("../../assets/twine-host-shell.html");

/// Passages Tweego/SugarCube treat as machinery, not story nodes.
const SPECIAL_PASSAGES: &[&str] = &[
    "StoryData",
    "StoryTitle",
    "StoryInit",
    "Story JavaScript",
    "Story Stylesheet",
    "StoryCaption",
    "StoryMenu",
    "StoryShare",
    "PassageHeader",
    "PassageFooter",
    "PassageDone",
    "PassageReady",
    "MenuOptions",
    "MenuLanguage",
    "MenuShare",
    "MenuStory",
];

/// SugarCube macros that open a block closed by `<</name>>`.
const PAIRED_MACROS: &[&str] = &[
    "button", "capture", "for", "if", "link", "script", "silent", "silently", "style", "switch",
    "timed", "type", "widget",
];

#[derive(Debug, Clone)]
struct Passage {
    name: String,
    tags: Vec<String>,
    metadata: Option<Value>,
    body: String,
    line: usize,
}

#[derive(Debug, Clone)]
struct LinkRef {
    from: String,
    kind: String,
    text: Option<String>,
    target: String,
}

#[derive(Debug, Default)]
struct VariableInfo {
    initialized_in: BTreeSet<String>,
    initial_expression: Option<String>,
    assigned_in: BTreeSet<String>,
    referenced_in: BTreeSet<String>,
}

#[derive(Debug)]
struct Issue {
    code: &'static str,
    message: String,
    passage: Option<String>,
    line: Option<usize>,
}

impl Issue {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Issue {
            code,
            message: message.into(),
            passage: None,
            line: None,
        }
    }
    fn at(mut self, passage: &str, line: usize) -> Self {
        self.passage = Some(passage.to_string());
        self.line = Some(line);
        self
    }
    fn json(&self) -> Value {
        json!({
            "code": self.code,
            "message": self.message,
            "passage": self.passage,
            "line": self.line,
        })
    }
}

#[derive(Debug)]
struct Analysis {
    title: String,
    ifid: String,
    start: String,
    story_data: Value,
    passages: Vec<Passage>,
    links: Vec<LinkRef>,
    variables: BTreeMap<String, VariableInfo>,
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
}

impl Analysis {
    fn story_passages(&self) -> Vec<&Passage> {
        self.passages.iter().filter(|p| !is_special(p)).collect()
    }
    fn report(&self, source_sha256: &str, source_bytes: usize) -> Value {
        json!({
            "format": "meister-twine-validation/1",
            "ok": self.errors.is_empty(),
            "story": {
                "title": self.title,
                "ifid": self.ifid,
                "start": self.start,
                "format": FORMAT_NAME,
                "formatVersion": FORMAT_VERSION,
            },
            "counts": {
                "passages": self.passages.len(),
                "storyPassages": self.story_passages().len(),
                "links": self.links.len(),
                "variables": self.variables.len(),
            },
            "source": {"sha256": source_sha256, "bytes": source_bytes},
            "errors": self.errors.iter().map(|e| e.json()).collect::<Vec<_>>(),
            "warnings": self.warnings.iter().map(|e| e.json()).collect::<Vec<_>>(),
        })
    }
}

fn is_special(p: &Passage) -> bool {
    SPECIAL_PASSAGES.contains(&p.name.as_str())
        || p.tags
            .iter()
            .any(|t| t == "script" || t == "stylesheet" || t == "widget")
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Parse one Twee 3 header line (without the leading `::`).
/// Returns (name, tags, metadata). Escaped names are refused: the
/// pipeline's subset keeps passage names literal so link targets
/// compare byte-for-byte.
fn parse_header(
    rest: &str,
    line: usize,
    errors: &mut Vec<Issue>,
) -> Option<(String, Vec<String>, Option<Value>)> {
    let mut rest = rest.trim().to_string();
    let mut metadata = None;
    if rest.ends_with('}')
        && let Some(idx) = rest.rfind(" {")
    {
        let json_text = &rest[idx + 1..];
        match serde_json::from_str::<Value>(json_text) {
            Ok(v) => metadata = Some(v),
            Err(e) => errors.push(
                Issue::new(
                    "bad_passage_metadata",
                    format!("passage metadata is not valid JSON: {e}"),
                )
                .at(&rest, line),
            ),
        }
        rest = rest[..idx].trim().to_string();
    }
    let mut tags = Vec::new();
    if rest.ends_with(']')
        && let Some(idx) = rest.rfind('[')
    {
        let inside = &rest[idx + 1..rest.len() - 1];
        tags = inside.split_whitespace().map(|s| s.to_string()).collect();
        rest = rest[..idx].trim().to_string();
    }
    if rest.contains('\\') {
        errors.push(
            Issue::new(
                "unsupported_passage_name_escape",
                "escaped passage names are outside the pipeline subset; rename the passage literally",
            )
            .at(&rest, line),
        );
        return None;
    }
    if rest.is_empty() {
        errors.push(Issue::new("empty_passage_name", "a passage header has no name").at("", line));
        return None;
    }
    Some((rest, tags, metadata))
}

/// A passage under construction: (name, tags, metadata, first line, body lines).
type PartialPassage = (String, Vec<String>, Option<Value>, usize, Vec<String>);

fn parse_passages(source: &str, errors: &mut Vec<Issue>) -> Vec<Passage> {
    let mut passages: Vec<Passage> = Vec::new();
    let mut current: Option<PartialPassage> = None;
    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        if let Some(rest) = raw_line.strip_prefix("::") {
            if raw_line.starts_with(":::") {
                // `:::` is body text (an escaped header), not a header.
                if let Some(cur) = &mut current {
                    cur.4.push(raw_line.to_string());
                }
                continue;
            }
            if let Some((name, tags, meta, start_line, body_lines)) = current.take() {
                passages.push(Passage {
                    name,
                    tags,
                    metadata: meta,
                    body: body_lines.join("\n"),
                    line: start_line,
                });
            }
            match parse_header(rest, line_no, errors) {
                Some((name, tags, meta)) => current = Some((name, tags, meta, line_no, Vec::new())),
                None => {
                    current = Some((
                        "�unnamed".to_string(),
                        Vec::new(),
                        None,
                        line_no,
                        Vec::new(),
                    ))
                }
            }
        } else if let Some(cur) = &mut current {
            cur.4.push(raw_line.to_string());
        }
    }
    if let Some((name, tags, meta, start_line, body_lines)) = current.take() {
        passages.push(Passage {
            name,
            tags,
            metadata: meta,
            body: body_lines.join("\n"),
            line: start_line,
        });
    }
    passages
}

/// Quoted strings inside a macro's argument text, in order.
fn quoted_strings(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '"' && c != '\'' {
            continue;
        }
        let quote = c;
        let mut s = String::new();
        let mut closed = false;
        while i < chars.len() {
            let c2 = chars[i];
            i += 1;
            if c2 == '\\' {
                if i < chars.len() {
                    s.push(chars[i]);
                    i += 1;
                }
            } else if c2 == quote {
                closed = true;
                break;
            } else {
                s.push(c2);
            }
        }
        if closed {
            out.push(s);
        }
    }
    out
}

/// All macro tokens in a passage body: (name, is_closing, args_text).
fn macro_tokens(body: &str) -> Vec<(String, bool, String)> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("<<") {
        let after = &rest[start + 2..];
        let Some(end) = after.find(">>") else {
            break;
        };
        let inner = after[..end].trim();
        let (closing, inner) = match inner.strip_prefix('/') {
            Some(stripped) => (true, stripped.trim()),
            None => (false, inner),
        };
        let name_end = inner
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_string();
        out.push((name, closing, inner[name_end..].trim().to_string()));
        rest = &after[end + 2..];
    }
    out
}

/// Extract link/goto/include targets from a passage body.
fn extract_links(passage: &Passage) -> Vec<LinkRef> {
    let mut links = Vec::new();
    // Wiki links: [[...]]
    let mut rest = passage.body.as_str();
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let raw = &after[..end];
        // A setter suffix `][$...]` rides inside the brackets.
        let content = raw.split("][").next().unwrap_or(raw);
        let (text, target) = if let Some((t, target)) = content.split_once("->") {
            (Some(t.trim().to_string()), target.trim().to_string())
        } else if let Some((target, t)) = content.split_once("<-") {
            (Some(t.trim().to_string()), target.trim().to_string())
        } else if let Some((t, target)) = content.split_once('|') {
            (Some(t.trim().to_string()), target.trim().to_string())
        } else {
            (None, content.trim().to_string())
        };
        if !target.is_empty() {
            links.push(LinkRef {
                from: passage.name.clone(),
                kind: "link".to_string(),
                text,
                target,
            });
        }
        rest = &after[end + 2..];
    }
    // Macro links and jumps.
    for (name, closing, args) in macro_tokens(&passage.body) {
        if closing {
            continue;
        }
        let strings = quoted_strings(&args);
        match name.as_str() {
            "goto" | "include" => {
                if let Some(target) = strings.first() {
                    links.push(LinkRef {
                        from: passage.name.clone(),
                        kind: name.clone(),
                        text: None,
                        target: target.clone(),
                    });
                }
            }
            "link" | "button" if strings.len() >= 2 => {
                links.push(LinkRef {
                    from: passage.name.clone(),
                    kind: "link".to_string(),
                    text: Some(strings[0].clone()),
                    target: strings[1].clone(),
                });
            }
            _ => {}
        }
    }
    links
}

/// Check SugarCube block-macro balance for the paired set.
fn check_macro_balance(passage: &Passage, errors: &mut Vec<Issue>) {
    if passage.body.matches("<<").count() != passage.body.matches(">>").count() {
        // A crude count first: a `<<` with no `>>` anywhere after it
        // is the common broken-Twee shape.
        let mut rest = passage.body.as_str();
        let mut malformed = false;
        while let Some(start) = rest.find("<<") {
            let after = &rest[start + 2..];
            match after.find(">>") {
                Some(_) => rest = &after[after.find(">>").unwrap() + 2..],
                None => {
                    malformed = true;
                    break;
                }
            }
        }
        if malformed {
            errors.push(
                Issue::new("unterminated_macro", "a `<<` macro is never closed by `>>`")
                    .at(&passage.name, passage.line),
            );
            return;
        }
    }
    let mut stack: Vec<String> = Vec::new();
    for (name, closing, _args) in macro_tokens(&passage.body) {
        if closing {
            match stack.iter().rposition(|n| n == &name) {
                Some(pos) if pos == stack.len() - 1 => {
                    stack.pop();
                }
                Some(_) => {
                    errors.push(
                        Issue::new(
                            "misnested_macro",
                            format!("<</{name}>> closes while another block macro is still open"),
                        )
                        .at(&passage.name, passage.line),
                    );
                }
                None => {
                    errors.push(
                        Issue::new(
                            "stray_macro_close",
                            format!("<</{name}>> has no matching open"),
                        )
                        .at(&passage.name, passage.line),
                    );
                }
            }
        } else if PAIRED_MACROS.contains(&name.as_str()) {
            stack.push(name);
        } else if (name == "else" || name == "elseif" || name == "case" || name == "default")
            && !stack.iter().any(|n| n == "if" || n == "switch")
        {
            errors.push(
                Issue::new(
                    "stray_macro_branch",
                    format!("<<{name}>> appears outside an <<if>> or <<switch>> block"),
                )
                .at(&passage.name, passage.line),
            );
        }
    }
    for name in stack {
        errors.push(
            Issue::new("unclosed_macro", format!("<<{name}>> is never closed"))
                .at(&passage.name, passage.line),
        );
    }
}

fn valid_ifid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let lens = [8usize, 4, 4, 4, 12];
    parts.len() == 5
        && parts
            .iter()
            .zip(lens.iter())
            .all(|(p, l)| p.len() == *l && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn variable_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$'
            && i + 1 < bytes.len()
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
        {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            out.push(text[i + 1..j].to_string());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn analyze(source: &str) -> Analysis {
    let mut errors: Vec<Issue> = Vec::new();
    let mut warnings: Vec<Issue> = Vec::new();
    if source.len() > MAX_SOURCE_BYTES {
        errors.push(Issue::new(
            "source_too_large",
            format!(
                "source is {} bytes; the bound is {MAX_SOURCE_BYTES}",
                source.len()
            ),
        ));
    }
    let passages = parse_passages(source, &mut errors);
    if passages.len() > MAX_PASSAGES {
        errors.push(Issue::new(
            "too_many_passages",
            format!("{} passages; the bound is {MAX_PASSAGES}", passages.len()),
        ));
    }
    // Duplicate names.
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for p in &passages {
        if let Some(first) = seen.get(p.name.as_str()) {
            errors.push(
                Issue::new(
                    "duplicate_passage",
                    format!(
                        "passage {:?} is defined again (first at line {first})",
                        p.name
                    ),
                )
                .at(&p.name, p.line),
            );
        } else {
            seen.insert(p.name.as_str(), p.line);
        }
    }
    let by_name: HashMap<&str, &Passage> = passages.iter().map(|p| (p.name.as_str(), p)).collect();

    // StoryData.
    let mut ifid = String::new();
    let mut start = String::new();
    let mut story_data = Value::Null;
    match by_name.get("StoryData") {
        None => errors.push(Issue::new("missing_story_data", "no StoryData passage")),
        Some(p) => match serde_json::from_str::<Value>(p.body.trim()) {
            Ok(v) => {
                story_data = v.clone();
                match v.get("ifid").and_then(|x| x.as_str()) {
                    Some(s) if valid_ifid(s) => ifid = s.to_string(),
                    _ => errors.push(
                        Issue::new(
                            "bad_ifid",
                            "StoryData.ifid is missing or not a canonical UUID",
                        )
                        .at("StoryData", p.line),
                    ),
                }
                match v.get("format").and_then(|x| x.as_str()) {
                    Some(f) if f == FORMAT_NAME => {}
                    other => errors.push(
                        Issue::new(
                            "format_pin_mismatch",
                            format!(
                                "StoryData.format is {other:?}; the pipeline pin is {FORMAT_NAME} {FORMAT_VERSION}"
                            ),
                        )
                        .at("StoryData", p.line),
                    ),
                }
                match v.get("format-version").and_then(|x| x.as_str()) {
                    Some(f) if f == FORMAT_VERSION => {}
                    other => errors.push(
                        Issue::new(
                            "format_version_pin_mismatch",
                            format!(
                                "StoryData.format-version is {other:?}; the pipeline pin is {FORMAT_VERSION}"
                            ),
                        )
                        .at("StoryData", p.line),
                    ),
                }
                start = v
                    .get("start")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Start")
                    .to_string();
            }
            Err(e) => errors.push(
                Issue::new(
                    "bad_story_data_json",
                    format!("StoryData is not valid JSON: {e}"),
                )
                .at("StoryData", p.line),
            ),
        },
    }

    // StoryTitle.
    let title = match by_name.get("StoryTitle") {
        None => {
            errors.push(Issue::new("missing_story_title", "no StoryTitle passage"));
            String::new()
        }
        Some(p) => {
            let t = p
                .body
                .lines()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .to_string();
            if t.is_empty() {
                errors.push(
                    Issue::new("empty_story_title", "StoryTitle passage is empty")
                        .at("StoryTitle", p.line),
                );
            }
            t
        }
    };

    // Links, macro balance, variables.
    let mut links: Vec<LinkRef> = Vec::new();
    let mut variables: BTreeMap<String, VariableInfo> = BTreeMap::new();
    for p in &passages {
        check_macro_balance(p, &mut errors);
        links.extend(extract_links(p));
        for var in variable_names(&p.body) {
            variables
                .entry(var)
                .or_default()
                .referenced_in
                .insert(p.name.clone());
        }
        for (name, closing, args) in macro_tokens(&p.body) {
            if !closing && name == "set" {
                for var in variable_names(&args) {
                    let info = variables.entry(var.clone()).or_default();
                    info.assigned_in.insert(p.name.clone());
                    if p.name == "StoryInit" {
                        info.initialized_in.insert(p.name.clone());
                        if info.initial_expression.is_none() {
                            // RHS of `to` or `=`, for the bridge record.
                            let rhs = args
                                .split_once(" to ")
                                .map(|(_, r)| r)
                                .or_else(|| args.split_once('=').map(|(_, r)| r))
                                .map(|r| r.trim().to_string());
                            if let Some(rhs) = rhs {
                                // Only the expression for THIS variable:
                                // take text after the variable name.
                                if let Some(pos) = args.find(&format!("${var}")) {
                                    let tail = &args[pos + var.len() + 1..];
                                    let expr = tail
                                        .strip_prefix(" to ")
                                        .or_else(|| tail.strip_prefix('='))
                                        .or_else(|| tail.strip_prefix(" to"))
                                        .map(|r| r.trim().to_string())
                                        .unwrap_or(rhs);
                                    info.initial_expression = Some(expr);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if links.len() > MAX_LINKS {
        errors.push(Issue::new(
            "too_many_links",
            format!("{} links; the bound is {MAX_LINKS}", links.len()),
        ));
    }
    // Dangling targets.
    for link in &links {
        if !by_name.contains_key(link.target.as_str()) {
            errors.push(
                Issue::new(
                    "dangling_link",
                    format!("{} -> {:?}: no such passage", link.kind, link.target),
                )
                .at(
                    &link.from,
                    by_name.get(link.from.as_str()).map(|p| p.line).unwrap_or(0),
                ),
            );
        }
    }
    // Reachability from the start passage over story passages.
    if !start.is_empty() {
        if !by_name.contains_key(start.as_str()) {
            errors.push(Issue::new(
                "missing_start_passage",
                format!("StoryData start {start:?} is not a passage"),
            ));
        } else {
            let mut reachable: BTreeSet<String> = BTreeSet::new();
            let mut queue = vec![start.clone()];
            while let Some(name) = queue.pop() {
                if !reachable.insert(name.clone()) {
                    continue;
                }
                for link in links.iter().filter(|l| l.from == name) {
                    queue.push(link.target.clone());
                }
            }
            for p in &passages {
                if !is_special(p) && !reachable.contains(&p.name) {
                    errors.push(
                        Issue::new(
                            "unreachable_passage",
                            format!("passage {:?} is not reachable from start {start:?}", p.name),
                        )
                        .at(&p.name, p.line),
                    );
                }
            }
        }
    }
    // State discipline warnings (not errors): the host's save
    // conventions want defaults in StoryInit and a Story JavaScript
    // passage carrying the save configuration.
    for (var, info) in &variables {
        if !info.initialized_in.contains("StoryInit") && !info.assigned_in.is_empty() {
            warnings.push(Issue::new(
                "state_not_initialized_in_storyinit",
                format!("${var} is assigned but has no StoryInit default; saves from older builds may lack it"),
            ));
        }
    }
    if !by_name.contains_key("Story JavaScript") {
        warnings.push(Issue::new(
            "no_story_javascript",
            "no Story JavaScript passage: the estate save conventions (autosave tags, slot bound) live there",
        ));
    }

    Analysis {
        title,
        ifid,
        start,
        story_data,
        passages,
        links,
        variables,
        errors,
        warnings,
    }
}

/// The loss-aware bridge projection toward the VN-2 ink-JSON
/// interchange. Deterministic: source order for passages and edges,
/// sorted keys for variables.
fn bridge_json(analysis: &Analysis, source_sha256: &str) -> Value {
    let mut passage_objs = Vec::new();
    for p in &analysis.passages {
        let choices: Vec<Value> = analysis
            .links
            .iter()
            .filter(|l| l.from == p.name && l.kind == "link")
            .map(|l| json!({"text": l.text, "target": l.target}))
            .collect();
        let jumps: Vec<Value> = analysis
            .links
            .iter()
            .filter(|l| l.from == p.name && l.kind != "link")
            .map(|l| json!({"kind": l.kind, "target": l.target}))
            .collect();
        let mut vars: Vec<String> = variable_names(&p.body);
        vars.sort();
        vars.dedup();
        passage_objs.push(json!({
            "name": p.name,
            "kind": if is_special(p) { "special" } else { "story" },
            "tags": p.tags,
            "metadata": p.metadata,
            "text": p.body.trim(),
            "choices": choices,
            "jumps": jumps,
            "variablesReferenced": vars,
        }));
    }
    let edges: Vec<Value> = analysis
        .links
        .iter()
        .map(|l| json!({"from": l.from, "to": l.target, "kind": l.kind, "text": l.text}))
        .collect();
    let variables: Vec<Value> = analysis
        .variables
        .iter()
        .map(|(name, info)| {
            json!({
                "name": name,
                "initialExpression": info.initial_expression,
                "initializedIn": info.initialized_in.iter().collect::<Vec<_>>(),
                "assignedIn": info.assigned_in.iter().collect::<Vec<_>>(),
                "referencedIn": info.referenced_in.iter().collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "format": "meister-twee-story-data-bridge/1",
        "targetInterchange": "ink-json",
        "status": "loss-aware-projection-not-runnable-ink-json",
        "note": "A deterministic projection of the Twee graph into the story-data shape the VN-2 ink-JSON interchange consumes. It is not executable by the ink runtime; VN-2's emitter/reader pair (built with M2) is the runnable form.",
        "mapping": {
            "passage": "ink knot (name sanitised by the VN-2 emitter; mapping table below is byte-exact)",
            "wikiLinkOrLinkMacro": "choice with a divert to the target knot",
            "gotoMacro": "unconditional divert",
            "includeMacro": "external function / included knot reference (emitter decides)",
            "storyInitSet": "VAR declaration with the recorded initial expression",
            "sugarCubeMacro": "carried as source text plus a loss entry; never silently translated",
        },
        "knotNameMapping": analysis.passages.iter().map(|p| {
            let knot: String = p.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
            json!({"passage": p.name, "knot": knot})
        }).collect::<Vec<_>>(),
        "source": {"sha256": source_sha256, "notation": "Twee 3"},
        "story": {
            "title": analysis.title,
            "ifid": analysis.ifid,
            "start": analysis.start,
            "storyFormat": FORMAT_NAME,
            "storyFormatVersion": FORMAT_VERSION,
            "storyData": analysis.story_data,
        },
        "variables": variables,
        "passages": passage_objs,
        "edges": edges,
        "losses": [
            {"code": "macros_not_translated", "detail": "SugarCube macros (set/if/link families and any custom macros) are preserved as passage source text; the projection records graph and state shape, not macro semantics."},
            {"code": "presentation_not_projected", "detail": "Story Stylesheet, Story JavaScript, and widget passages are listed as special passages; their behaviour is host-side and has no ink counterpart."},
            {"code": "save_semantics_not_projected", "detail": "SugarCube save/history state is a runtime property of the format, not of the story graph; the interchange carries position and declared variables only."},
            {"code": "expressions_not_evaluated", "detail": "Initial expressions are recorded verbatim from StoryInit <<set>> macros; nothing is evaluated at bridge time."}
        ]
    })
}

// ---------- toolchain ----------

struct ToolchainInfo {
    root: PathBuf,
    tweego_version_line: String,
}

fn default_toolchain() -> PathBuf {
    if let Some(v) = env::var_os("MEISTER_TWINE_TOOLCHAIN") {
        return PathBuf::from(v);
    }
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".local/share/meister/twine-toolchain/2.1.1-sugarcube-2.37.3")
}

fn verify_toolchain(root: &Path) -> Result<ToolchainInfo, Issue> {
    let binary = root.join("tweego");
    let format = root.join("storyformats/sugarcube-2/format.js");
    for (path, want, what) in [
        (&binary, TWEEGO_BINARY_SHA256, "tweego binary"),
        (&format, FORMAT_SHA256, "SugarCube format.js"),
    ] {
        let bytes = fs::read(path).map_err(|e| {
            Issue::new(
                "toolchain_missing",
                format!("cannot read {} at {}: {e}", what, path.display()),
            )
        })?;
        let got = hash::sha256_hex(&bytes);
        if got != want {
            return Err(Issue::new(
                "toolchain_hash_mismatch",
                format!(
                    "{what} sha256 is {got}; the pin is {want} — refusing to compile with an unpinned tool"
                ),
            ));
        }
    }
    // Tweego's informational commands print to stderr and exit 1
    // (observed 2.1.1 quirk); the text is the evidence, not the code.
    let version_out = Command::new(&binary)
        .arg("--version")
        .output()
        .map_err(|e| {
            Issue::new(
                "toolchain_unrunnable",
                format!("tweego --version failed to run: {e}"),
            )
        })?;
    let version_text = format!(
        "{}{}",
        String::from_utf8_lossy(&version_out.stdout),
        String::from_utf8_lossy(&version_out.stderr)
    );
    let version_line = version_text
        .lines()
        .find(|l| l.contains("tweego, version"))
        .unwrap_or("")
        .trim()
        .to_string();
    if !version_line.contains(TWEEGO_VERSION) {
        return Err(Issue::new(
            "toolchain_version_mismatch",
            format!("tweego --version printed {version_line:?}; the pin is {TWEEGO_VERSION}"),
        ));
    }
    let list_out = Command::new(&binary)
        .arg("--list-formats")
        .env("TWEEGO_PATH", root)
        .output()
        .map_err(|e| {
            Issue::new(
                "toolchain_unrunnable",
                format!("tweego --list-formats failed to run: {e}"),
            )
        })?;
    let list_text = format!(
        "{}{}",
        String::from_utf8_lossy(&list_out.stdout),
        String::from_utf8_lossy(&list_out.stderr)
    );
    if !list_text.contains(&format!("{FORMAT_NAME} ({FORMAT_VERSION})")) {
        return Err(Issue::new(
            "toolchain_format_mismatch",
            format!("tweego --list-formats does not offer {FORMAT_NAME} ({FORMAT_VERSION})"),
        ));
    }
    Ok(ToolchainInfo {
        root: root.to_path_buf(),
        tweego_version_line: version_line,
    })
}

fn toolchain_json(info: &ToolchainInfo) -> Value {
    json!({
        "compiler": {"name": "Tweego", "version": TWEEGO_VERSION, "versionLine": info.tweego_version_line,
                     "binarySha256": TWEEGO_BINARY_SHA256, "archiveSha256": TWEEGO_ARCHIVE_SHA256},
        "storyFormat": {"name": FORMAT_NAME, "version": FORMAT_VERSION, "formatJsSha256": FORMAT_SHA256, "formatArchiveSha256": FORMAT_ARCHIVE_SHA256},
        "root": info.root.display().to_string(),
    })
}

// ---------- CLI ----------

struct CliError {
    code: &'static str,
    message: String,
    exit: u8,
}

impl CliError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        CliError {
            code,
            message: message.into(),
            exit: 1,
        }
    }
    fn usage(message: impl Into<String>) -> Self {
        CliError {
            code: "usage",
            message: message.into(),
            exit: 2,
        }
    }
}

struct Args {
    map: HashMap<String, String>,
    flags: BTreeSet<String>,
}

impl Args {
    fn parse(rest: &[String]) -> Result<Args, CliError> {
        let mut map = HashMap::new();
        let mut flags = BTreeSet::new();
        let mut i = 0;
        while i < rest.len() {
            let a = &rest[i];
            if a == "--force" || a == "--json" {
                flags.insert(a.clone());
                i += 1;
            } else if a.starts_with("--") {
                let Some(v) = rest.get(i + 1) else {
                    return Err(CliError::usage(format!("{a} needs a value")));
                };
                map.insert(a.clone(), v.clone());
                i += 2;
            } else {
                return Err(CliError::usage(format!("unexpected argument {a:?}")));
            }
        }
        Ok(Args { map, flags })
    }
    fn need(&self, key: &str) -> Result<String, CliError> {
        self.map
            .get(key)
            .cloned()
            .ok_or_else(|| CliError::usage(format!("missing required {key}")))
    }
    fn opt(&self, key: &str) -> Option<String> {
        self.map.get(key).cloned()
    }
}

fn lane_gate(args: &Args) -> Result<(), CliError> {
    let origin = args.opt("--origin-lane").unwrap_or_default();
    let label = args.opt("--content-label").unwrap_or_default();
    if origin != "qompass" {
        return Err(CliError::new(
            "lane_mismatch",
            format!("origin_lane {origin:?} refused: this pipeline serves the qompass lane only"),
        ));
    }
    if label != "sfw" {
        return Err(CliError::new(
            "lane_unclassified",
            format!(
                "content_label {label:?} refused: only sfw input is processed; unclassified defaults to refused"
            ),
        ));
    }
    Ok(())
}

fn read_source(path: &Path) -> Result<(String, String), CliError> {
    let bytes = fs::read(path).map_err(|e| {
        CliError::new(
            "source_unreadable",
            format!("cannot read {}: {e}", path.display()),
        )
    })?;
    let sha = hash::sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| {
        CliError::new(
            "source_not_utf8",
            "the Twee source is not valid UTF-8; the pipeline is UTF-8 only",
        )
    })?;
    Ok((text, sha))
}

fn print_json(v: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| "{}".to_string())
    );
}

fn cmd_validate(args: &Args) -> Result<Value, CliError> {
    lane_gate(args)?;
    let source_path = PathBuf::from(args.need("--source")?);
    let (text, sha) = read_source(&source_path)?;
    let analysis = analyze(&text);
    let report = analysis.report(&sha, text.len());
    if analysis.errors.is_empty() {
        Ok(report)
    } else {
        Err(CliError {
            code: "validation_failed",
            message: serde_json::to_string(&report).unwrap_or_default(),
            exit: 1,
        })
    }
}

fn cmd_bridge(args: &Args) -> Result<Value, CliError> {
    lane_gate(args)?;
    let source_path = PathBuf::from(args.need("--source")?);
    let (text, sha) = read_source(&source_path)?;
    let analysis = analyze(&text);
    if !analysis.errors.is_empty() {
        return Err(CliError::new(
            "validation_failed",
            format!(
                "bridge refused: {} validation error(s); run validate for the report",
                analysis.errors.len()
            ),
        ));
    }
    let bridge = bridge_json(&analysis, &sha);
    let out = PathBuf::from(args.need("--output")?);
    let mut text_out = serde_json::to_string_pretty(&bridge)
        .map_err(|e| CliError::new("bridge_failed", e.to_string()))?;
    text_out.push('\n');
    fs::write(&out, &text_out).map_err(|e| {
        CliError::new(
            "bridge_write_failed",
            format!("cannot write {}: {e}", out.display()),
        )
    })?;
    Ok(json!({
        "ok": true,
        "output": out.display().to_string(),
        "sha256": hash::sha256_hex(text_out.as_bytes()),
        "status": bridge["status"],
    }))
}

fn cmd_toolchain(args: &Args) -> Result<Value, CliError> {
    let root = args
        .opt("--toolchain")
        .map(PathBuf::from)
        .unwrap_or_else(default_toolchain);
    let info = verify_toolchain(&root).map_err(|e| CliError::new(e.code, e.message))?;
    Ok(json!({"ok": true, "toolchain": toolchain_json(&info)}))
}

fn cmd_build(args: &Args) -> Result<Value, CliError> {
    lane_gate(args)?;
    let source_path = PathBuf::from(args.need("--source")?);
    let output_dir = PathBuf::from(args.need("--output-dir")?);
    let toolchain_root = args
        .opt("--toolchain")
        .map(PathBuf::from)
        .unwrap_or_else(default_toolchain);
    let (text, sha) = read_source(&source_path)?;
    let analysis = analyze(&text);
    if !analysis.errors.is_empty() {
        return Err(CliError::new(
            "validation_failed",
            format!(
                "build refused before compiling: {} validation error(s); first: {}",
                analysis.errors.len(),
                analysis
                    .errors
                    .first()
                    .map(|e| e.message.clone())
                    .unwrap_or_default()
            ),
        ));
    }
    let toolchain =
        verify_toolchain(&toolchain_root).map_err(|e| CliError::new(e.code, e.message))?;

    // Compile into a scratch directory; the output directory is
    // touched only after a good compile exists.
    let scratch = env::temp_dir().join(format!("meister-twine-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch)
        .map_err(|e| CliError::new("scratch_failed", format!("cannot create scratch dir: {e}")))?;
    let story_tmp = scratch.join("story.html");
    let output = Command::new(toolchain_root.join("tweego"))
        .arg("-f")
        .arg("sugarcube-2")
        .arg("--log-files")
        .arg("-o")
        .arg(&story_tmp)
        .arg(&source_path)
        .env("TWEEGO_PATH", &toolchain_root)
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .map_err(|e| CliError::new("compile_failed", format!("tweego failed to run: {e}")))?;
    if !output.status.success() {
        let _ = fs::remove_dir_all(&scratch);
        return Err(CliError::new(
            "compile_failed",
            format!(
                "tweego exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let story_bytes = fs::read(&story_tmp)
        .map_err(|e| CliError::new("compile_failed", format!("compiled story unreadable: {e}")))?;
    let story_text = String::from_utf8_lossy(&story_bytes).to_string();
    if !story_text.contains("<tw-storydata") || !story_text.contains("SugarCube") {
        let _ = fs::remove_dir_all(&scratch);
        return Err(CliError::new(
            "compile_failed",
            "compiled output lacks the Twine story data chunk or the SugarCube runtime marker",
        ));
    }

    // Host shell + bridge + manifest (all deterministic: no clocks).
    let shell = HOST_SHELL
        .replace("{{TITLE}}", &html_escape(&analysis.title))
        .replace("{{IFID}}", &analysis.ifid)
        .replace("{{STORY_FILE}}", "story.html");
    let bridge = bridge_json(&analysis, &sha);
    let mut bridge_text = serde_json::to_string_pretty(&bridge)
        .map_err(|e| CliError::new("bridge_failed", e.to_string()))?;
    bridge_text.push('\n');

    let manifest = json!({
        "format": "meister-twine-build/1",
        "origin_lane": "qompass",
        "content_label": "sfw",
        "story": {
            "title": analysis.title,
            "ifid": analysis.ifid,
            "start": analysis.start,
            "passages": analysis.passages.len(),
            "storyPassages": analysis.story_passages().len(),
            "links": analysis.links.len(),
        },
        "toolchain": toolchain_json(&toolchain),
        "source": {"sha256": sha, "bytes": text.len(), "notation": "Twee 3"},
        "bridge": {"file": "story-data.bridge.json", "status": bridge["status"],
                   "sha256": hash::sha256_hex(bridge_text.as_bytes())},
        "outputs": {
            "index.html": {"sha256": hash::sha256_hex(shell.as_bytes()), "bytes": shell.len()},
            "story.html": {"sha256": hash::sha256_hex(&story_bytes), "bytes": story_bytes.len()},
        },
        "host": {
            "shell": "estate twine host shell v1 (assets/twine-host-shell.html)",
            "distribution": "itch.io HTML5 / direct web: upload the whole output directory; index.html is the entry point",
            "saveConvention": "SugarCube browser saves (autosave on passages tagged `autosave`, bounded slots) + disk export from the Saves dialog; saves are keyed by story title + IFID",
        }
    });
    let mut manifest_text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| CliError::new("manifest_failed", e.to_string()))?;
    manifest_text.push('\n');

    // Publish into the output directory.
    if output_dir.exists() {
        let has_files = fs::read_dir(&output_dir)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false);
        if has_files && !args.flags.contains("--force") {
            let _ = fs::remove_dir_all(&scratch);
            return Err(CliError::new(
                "output_exists",
                format!(
                    "{} is not empty; pass --force to replace the pipeline's outputs there",
                    output_dir.display()
                ),
            ));
        }
        for name in [
            "index.html",
            "story.html",
            "story-data.bridge.json",
            "manifest.json",
        ] {
            let _ = fs::remove_file(output_dir.join(name));
        }
    }
    fs::create_dir_all(&output_dir).map_err(|e| {
        CliError::new(
            "output_failed",
            format!("cannot create {}: {e}", output_dir.display()),
        )
    })?;
    let write = |name: &str, bytes: &[u8]| -> Result<(), CliError> {
        fs::write(output_dir.join(name), bytes)
            .map_err(|e| CliError::new("output_failed", format!("cannot write {name}: {e}")))
    };
    write("story.html", &story_bytes)?;
    write("index.html", shell.as_bytes())?;
    write("story-data.bridge.json", bridge_text.as_bytes())?;
    write("manifest.json", manifest_text.as_bytes())?;
    let _ = fs::remove_dir_all(&scratch);

    // Schisma proving, observe-mode (tranche-2 embedding, following
    // the tranche-1 hosts): the fresh output is proved and the
    // verdict rides in-band in this JSON, but a FAIL — or a proving
    // infrastructure error — never changes the build's success
    // semantics or exit status. The gating surface is the `prove`
    // verb. `MEISTER_TWINE_PROVE=0` skips proving entirely.
    let proving = if prove::proving_enabled() {
        let data_dir = match args.opt("--data-dir") {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => prove::default_data_dir(),
        };
        match data_dir {
            Ok(data_dir) => match prove::prove_output(&output_dir, &data_dir) {
                Ok(report) => report.json(),
                Err(e) => json!({"verdict": "ERROR", "error": e}),
            },
            Err(e) => json!({"verdict": "ERROR", "error": e}),
        }
    } else {
        json!({"verdict": "SKIPPED", "reason": "MEISTER_TWINE_PROVE=0"})
    };

    Ok(json!({
        "ok": true,
        "outputDir": output_dir.display().to_string(),
        "manifestSha256": hash::sha256_hex(manifest_text.as_bytes()),
        "storySha256": hash::sha256_hex(&story_bytes),
        "warnings": analysis.warnings.iter().map(|w| w.json()).collect::<Vec<_>>(),
        "proving": proving,
    }))
}

fn cmd_prove(args: &Args) -> Result<Value, CliError> {
    // `prove` reads build artefacts derived from story content, so
    // it carries the same lane gate as the other content verbs.
    lane_gate(args)?;
    let out_dir = PathBuf::from(args.need("--out")?);
    let data_dir = match args.opt("--data-dir") {
        Some(dir) => PathBuf::from(dir),
        None => prove::default_data_dir().map_err(|e| CliError::new("prove_failed", e))?,
    };
    let report =
        prove::prove_output(&out_dir, &data_dir).map_err(|e| CliError::new("prove_failed", e))?;
    let value = json!({"ok": report.evaluation.verdict() == "PASS", "proving": report.json()});
    if report.evaluation.verdict() == "PASS" {
        Ok(value)
    } else {
        // FAIL gates: exit 2 (tranche-1 semantics), with the full
        // proving report as the message, printed raw by `main`.
        Err(CliError {
            code: "prove_failed",
            message: serde_json::to_string(&value).unwrap_or_default(),
            exit: 2,
        })
    }
}

fn usage() -> String {
    "usage:\n  meister-twine validate --source S.twee --origin-lane qompass --content-label sfw\n  meister-twine bridge --source S.twee --output B.json --origin-lane qompass --content-label sfw\n  meister-twine build --source S.twee --output-dir DIR [--toolchain DIR] [--data-dir DIR] [--force] --origin-lane qompass --content-label sfw\n  meister-twine prove --out DIR [--data-dir DIR] --origin-lane qompass --content-label sfw\n  meister-twine toolchain [--toolchain DIR]"
        .to_string()
}

fn main() -> ExitCode {
    let argv: Vec<String> = env::args().skip(1).collect();
    let Some((cmd, rest)) = argv.split_first() else {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    };
    let args = match Args::parse(rest) {
        Ok(a) => a,
        Err(e) => {
            eprintln!(
                "{{\"error\":{{\"code\":\"{}\",\"message\":{:?}}}",
                e.code, e.message
            );
            return ExitCode::from(e.exit);
        }
    };
    let result = match cmd.as_str() {
        "validate" => cmd_validate(&args),
        "bridge" => cmd_bridge(&args),
        "build" => cmd_build(&args),
        "prove" => cmd_prove(&args),
        "toolchain" => cmd_toolchain(&args),
        _ => Err(CliError::usage(format!(
            "unknown command {cmd:?}\n{}",
            usage()
        ))),
    };
    match result {
        Ok(v) => {
            print_json(&v);
            ExitCode::SUCCESS
        }
        Err(e) => {
            // Validation and prove failures carry the full report as the message.
            if (e.code == "validation_failed" || e.code == "prove_failed")
                && e.message.starts_with('{')
            {
                eprintln!("{}", e.message);
            } else {
                eprintln!(
                    "{}",
                    json!({"error": {"code": e.code, "message": e.message}})
                );
            }
            ExitCode::from(e.exit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#":: StoryData
{"ifid":"12345678-1234-4234-9234-1234567890AB","format":"SugarCube","format-version":"2.37.3","start":"Start"}

:: StoryTitle
A Tiny Trial

:: StoryInit
<<set $key to false>>

:: Story JavaScript [script]
Config.saves.autosave = ["autosave"];

:: Start [autosave]
Begin. [[Take the key->Key Room]] [[Skip it->Plain Room]]

:: Key Room
<<set $key to true>>
[[Onward->Door]]

:: Plain Room
[[Onward->Door]]

:: Door
<<if $key>>It opens.<</if>>
The end.
"#;

    fn codes(a: &Analysis) -> Vec<&'static str> {
        a.errors.iter().map(|e| e.code).collect()
    }

    #[test]
    fn valid_story_passes() {
        let a = analyze(VALID);
        assert!(
            a.errors.is_empty(),
            "errors: {:?}",
            a.errors.iter().map(|e| &e.message).collect::<Vec<_>>()
        );
        assert_eq!(a.story_passages().len(), 4);
        assert_eq!(a.title, "A Tiny Trial");
    }

    #[test]
    fn duplicate_passage_fails() {
        let bad = format!("{VALID}\n:: Start\nAgain.\n");
        assert!(codes(&analyze(&bad)).contains(&"duplicate_passage"));
    }

    #[test]
    fn dangling_link_fails() {
        let bad = VALID.replace("->Door", "->Nowhere");
        assert!(codes(&analyze(&bad)).contains(&"dangling_link"));
    }

    #[test]
    fn unclosed_if_fails() {
        let bad = VALID.replace("<</if>>", "");
        assert!(codes(&analyze(&bad)).contains(&"unclosed_macro"));
    }

    #[test]
    fn bad_story_data_fails() {
        let bad = VALID.replace("\"start\":\"Start\"", "start:Start");
        let a = analyze(&bad);
        assert!(codes(&a).contains(&"bad_story_data_json") || codes(&a).contains(&"bad_ifid"));
    }

    #[test]
    fn format_pin_mismatch_fails() {
        let bad = VALID.replace("\"SugarCube\"", "\"Harlowe\"");
        assert!(codes(&analyze(&bad)).contains(&"format_pin_mismatch"));
    }

    #[test]
    fn unreachable_passage_fails() {
        let bad = format!("{VALID}\n:: Orphan\nNo one links here.\n");
        assert!(codes(&analyze(&bad)).contains(&"unreachable_passage"));
    }

    #[test]
    fn bridge_records_state_and_losses() {
        let a = analyze(VALID);
        let b = bridge_json(&a, "abc");
        assert_eq!(b["status"], "loss-aware-projection-not-runnable-ink-json");
        let vars = b["variables"].as_array().unwrap();
        let key = vars.iter().find(|v| v["name"] == "key").unwrap();
        assert_eq!(key["initialExpression"], "false");
        assert!(b["losses"].as_array().unwrap().len() >= 3);
    }
}
