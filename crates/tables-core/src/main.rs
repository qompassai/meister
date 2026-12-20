//! tables-core CLI — the code surface of meister's data-table
//! layer (the hand surface is the sheet document itself, edited
//! in any text editor; see the crate README).
//!
//! Usage:
//!   tables-core validate <document.json>
//!   tables-core export   <document.json> <export.json>
//!   tables-core consume  <export.json> <sheet> <row-id>
//!
//! Exit codes: 0 success; 1 validation refused the document
//! (every violation is printed, one per line, code first);
//! 2 usage or IO failure.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use serde_json::Value;

fn read_json(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))
}

fn print_errors(errors: &[tables_core::TableError]) -> ExitCode {
    for e in errors {
        eprintln!("{e}");
    }
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    match argv.as_slice() {
        ["validate", path] => match read_json(path) {
            Ok(doc) => match tables_core::validate(&doc) {
                Ok(report) => {
                    println!("{}", report.to_json());
                    ExitCode::SUCCESS
                }
                Err(errors) => print_errors(&errors),
            },
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        ["export", path, out] => match read_json(path) {
            Ok(doc) => match tables_core::export(&doc) {
                Ok(text) => match std::fs::write(out, &text) {
                    Ok(()) => {
                        println!("exported {} bytes to {out}", text.len());
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("write {out}: {e}");
                        ExitCode::from(2)
                    }
                },
                Err(errors) => print_errors(&errors),
            },
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        ["consume", path, sheet, id] => match read_json(path) {
            Ok(doc) => match tables_core::consume(&doc, sheet, id) {
                Ok(row) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&row).expect("row serialization")
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            },
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!(
                "usage: tables-core <validate <doc>|export <doc> <out>|consume <export> <sheet> <id>>"
            );
            ExitCode::from(2)
        }
    }
}
