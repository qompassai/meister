//! `meister-cine` CLI: the SFW surface over the vendored
//! `cinematic-core` crate (SPEC §7) — a thin shell over the crate
//! API with the identical subcommand grammar and refusal behaviour
//! as the crate's own `cine-core` bin. Subcommands:
//! `check <file>`, `freeze <file>`, `manifest <file>`,
//! `eval <file> <frame>`. Refusals print their `CINE-*` code to
//! stderr and exit 1; usage errors exit 2.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use cinematic_core::{
    CineError, evaluate, freeze_document, manifest_document, serialize_canonical, validate,
};
use serde_json::Value;

fn load(path: &str) -> Result<Value, CineError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| CineError::format(format!("cannot read {path}: {e}")))?;
    serde_json::from_str(&text)
        .map_err(|e| CineError::format(format!("{path} is not valid JSON: {e}")))
}

fn run() -> Result<String, CineError> {
    let args: Vec<String> = std::env::args().collect();
    let usage =
        "usage: meister-cine <check|freeze|manifest> <file> | meister-cine eval <file> <frame>";
    if args.len() < 3 {
        eprintln!("{usage}");
        std::process::exit(2);
    }
    let command = args[1].as_str();
    let doc = load(&args[2])?;
    match command {
        "check" => {
            validate(&doc)?;
            match doc["freeze"]["hash"].as_str() {
                Some(hash) => Ok(format!("OK cinematic-shot/1 frozen {hash}")),
                None => Ok("OK cinematic-shot/1 working".to_string()),
            }
        }
        "freeze" => Ok(serialize_canonical(&freeze_document(&doc)?)),
        "manifest" => Ok(serialize_canonical(&manifest_document(&doc)?)),
        "eval" => {
            if args.len() < 4 {
                eprintln!("{usage}");
                std::process::exit(2);
            }
            let frame: i64 = args[3]
                .parse()
                .map_err(|_| CineError::range(format!("frame {} is not an integer", args[3])))?;
            let state = evaluate(&doc, frame)?;
            let value = serde_json::to_value(&state)
                .map_err(|e| CineError::format(format!("cannot serialise state: {e}")))?;
            Ok(serialize_canonical(&value))
        }
        _ => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
