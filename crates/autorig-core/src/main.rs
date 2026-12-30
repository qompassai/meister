//! meister-autorig CLI — the by-hand surface for autorig-core.
//!
//! Verbs (report = a lumen-autorig-report/1 JSON file):
//!   check <report>                      validate + freeze hash
//!   dump <report>                       canonical report JSON
//!   slots <report>                      the slot table rows
//!   anchors <report>                    the measured anchors
//!   strands <report>                    the strand list
//!   set-anchor <report> <name> <x> <y>  edit a point anchor in place
//!   set-depth <report> <slot> <depth>   edit a slot depth in place

#![forbid(unsafe_code)]

use std::process::ExitCode;

use autorig_core::{
    anchors, freeze_hash, parse_report, set_anchor, set_slot_depth, slots, strands,
};

fn load(path: &str) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_report(&text)
}

fn save(path: &str, doc: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

fn print(value: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
}

fn run_app() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() == 2 => {
            let doc = load(&args[1])?;
            println!("OK {} {}", autorig_core::FORMAT, freeze_hash(&doc));
            Ok(())
        }
        Some("dump") if args.len() == 2 => {
            print(&load(&args[1])?);
            Ok(())
        }
        Some("slots") if args.len() == 2 => {
            print(&serde_json::Value::Array(slots(&load(&args[1])?)));
            Ok(())
        }
        Some("anchors") if args.len() == 2 => {
            let doc = load(&args[1])?;
            print(&anchors(&doc).ok_or("report carries no anchors")?);
            Ok(())
        }
        Some("strands") if args.len() == 2 => {
            print(&serde_json::Value::Array(strands(&load(&args[1])?)));
            Ok(())
        }
        Some("set-anchor") if args.len() == 5 => {
            let mut doc = load(&args[1])?;
            let (x, y) = (
                args[3].parse::<f64>().map_err(|e| e.to_string())?,
                args[4].parse::<f64>().map_err(|e| e.to_string())?,
            );
            set_anchor(&mut doc, &args[2], x, y)?;
            save(&args[1], &doc)
        }
        Some("set-depth") if args.len() == 4 => {
            let mut doc = load(&args[1])?;
            let depth = args[3].parse::<f64>().map_err(|e| e.to_string())?;
            set_slot_depth(&mut doc, &args[2], depth)?;
            save(&args[1], &doc)
        }
        _ => Err("usage: meister-autorig check|dump|slots|anchors|strands <report> | set-anchor <report> <name> <x> <y> | set-depth <report> <slot> <depth>".into()),
    }
}

fn main() -> ExitCode {
    match run_app() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
