//! Line mode: the code surface.
//!
//! Every TUI act has a line-mode form emitting JSON on
//! stdout — `facets`, `list`, `show`, `select` — so the
//! catalogue is fully drivable from scripts and other
//! tools, and the browse state (filter + selection) is the
//! same serialisable shape on both surfaces.
//!
//! Exit codes: 0 ok · 2 usage error · 3 a typed refusal or
//! a missing entry (the JSON body names it).

use serde_json::{Value, json};

use crate::catalogue::{Catalogue, StackClass};
use crate::facets::{Filter, visible, vocabulary};
use crate::select::{Selection, select};

const USAGE: &str = "usage: facets | list [--genre G]... [--animation A]... \
[--stack-class single|hybrid]... [--language L]... | show <slug> | \
select <slug> [--require-animation A]... [--require-stack-class single|hybrid] \
[--require-target T]...";

fn error_json(message: &str) -> String {
    serde_json::to_string_pretty(&json!({ "error": message }))
        .unwrap_or_else(|_| "{\"error\": \"unserialisable\"}".to_string())
}

fn take_values(args: &[String], flag: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            values.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    values
}

fn positional(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2;
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    out
}

fn filter_from(args: &[String]) -> Filter {
    let mut filter = Filter::default();
    for value in take_values(args, "--genre") {
        filter.genres.insert(value);
    }
    for value in take_values(args, "--animation") {
        filter.animation.insert(value);
    }
    for value in take_values(args, "--stack-class") {
        filter.stack_classes.insert(value);
    }
    for value in take_values(args, "--language") {
        filter.languages.insert(value);
    }
    filter
}

/// Run one line-mode command against a loaded catalogue.
/// Returns (stdout text, exit code).
pub fn run_line(catalogue: &Catalogue, args: &[String]) -> (String, i32) {
    let Some(command) = args.first() else {
        return (error_json(USAGE), 2);
    };
    let rest = &args[1..];
    match command.as_str() {
        "facets" => {
            let vocab = vocabulary(catalogue);
            (serde_json::to_string_pretty(&vocab).unwrap_or_default(), 0)
        }
        "list" => {
            let filter = filter_from(rest);
            let rows: Vec<Value> = visible(catalogue, &filter)
                .iter()
                .map(|e| {
                    json!({
                        "slug": e.slug,
                        "title": e.title,
                        "kind": e.kind.as_str(),
                        "genres": e.genres,
                        "animation": e.animation,
                        "stack_class": e.stack.class.as_str(),
                        "languages": e.stack.languages,
                        "framework": e.stack.framework,
                        "targets": e.stack.targets,
                        "status": e.status,
                    })
                })
                .collect();
            (serde_json::to_string_pretty(&rows).unwrap_or_default(), 0)
        }
        "show" => {
            let Some(slug) = positional(rest).into_iter().next() else {
                return (error_json(USAGE), 2);
            };
            match catalogue.get(&slug) {
                Some(entry) => (serde_json::to_string_pretty(entry).unwrap_or_default(), 0),
                None => (error_json(&format!("no catalogue entry named `{slug}`")), 3),
            }
        }
        "select" => {
            let Some(slug) = positional(rest).into_iter().next() else {
                return (error_json(USAGE), 2);
            };
            let mut selection = Selection {
                slug,
                ..Selection::default()
            };
            selection.require_animation = take_values(rest, "--require-animation");
            selection.require_targets = take_values(rest, "--require-target");
            if let Some(class) = take_values(rest, "--require-stack-class")
                .into_iter()
                .next()
            {
                match StackClass::parse(&class) {
                    Some(parsed) => selection.require_stack_class = Some(parsed),
                    None => {
                        return (
                            error_json(&format!("unknown stack class `{class}` (single|hybrid)")),
                            2,
                        );
                    }
                }
            }
            match select(catalogue, &selection) {
                Ok(config) => (serde_json::to_string_pretty(&config).unwrap_or_default(), 0),
                Err(error) => (error_json(&error.to_string()), 3),
            }
        }
        other => (
            error_json(&format!("unknown command `{other}` — {USAGE}")),
            2,
        ),
    }
}
