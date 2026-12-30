//! meister-paint CLI — the by-hand face of paint-core.
//!
//! Verbs:
//!   check <spec.json>                        validate, print the freeze hash
//!   dump <spec.json>                         print an inspection summary
//!   brushes                                  list the 11 standard brushes as JSON
//!   build --brush N --seed S --colour R,G,B,A --from X,Y --to X,Y --canvas W,H
//!                                            write a one-stroke op-log (canonical bytes)
//!   set-weight <spec.json> <w>               print the edited spec (canonical bytes)
//!   set-opacity <spec.json> <o>              likewise
//!   set-seed <spec.json> <s>                 likewise
//!   set-peak <spec.json> <p>                 likewise (bump models only)
//!
//! A refused edit prints an error and writes nothing.

use paint_core::Value;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("meister-paint: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load(path: &str) -> Result<Value, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn arg<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
        .ok_or_else(|| format!("missing {name}"))
}

fn parse_pair(s: &str) -> Result<[f64; 2], String> {
    let mut it = s.split(',');
    let x: f64 = it.next().and_then(|v| v.parse().ok()).ok_or("bad pair")?;
    let y: f64 = it.next().and_then(|v| v.parse().ok()).ok_or("bad pair")?;
    Ok([x, y])
}

fn canonical(spec: &Value) -> String {
    String::from_utf8(paint_core::canonical_bytes(spec)).unwrap_or_default()
}

fn run(args: &[String]) -> Result<String, String> {
    let verb = args.first().map(|s| s.as_str()).ok_or("no verb")?;
    match verb {
        "check" => {
            let spec = load(&args[1])?;
            paint_core::validate(&spec).map_err(|e| e.to_string())?;
            Ok(format!(
                "OK {} {}",
                paint_core::FORMAT,
                paint_core::freeze_hash(&spec)
            ))
        }
        "dump" => {
            let spec = load(&args[1])?;
            let summary = paint_core::dump(&spec).map_err(|e| e.to_string())?;
            serde_json::to_string(&summary).map_err(|e| e.to_string())
        }
        "brushes" => {
            serde_json::to_string(&paint_core::standard_brushes()).map_err(|e| e.to_string())
        }
        "build" => {
            let brush = arg(args, "--brush")?;
            let seed: u64 = arg(args, "--seed")?.parse().map_err(|_| "bad --seed")?;
            let colour_s = arg(args, "--colour")?;
            let mut ci = colour_s.split(',');
            let mut colour = [0u8; 4];
            for c in &mut colour {
                *c = ci
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("bad --colour")?;
            }
            let from = parse_pair(arg(args, "--from")?)?;
            let to = parse_pair(arg(args, "--to")?)?;
            let canvas = parse_pair(arg(args, "--canvas")?)?;
            let spec = paint_core::build_spec(
                brush,
                seed,
                colour,
                from,
                to,
                [canvas[0] as u32, canvas[1] as u32],
            )
            .map_err(|e| e.to_string())?;
            Ok(canonical(&spec))
        }
        "set-weight" | "set-opacity" | "set-seed" | "set-peak" => {
            let spec = load(&args[1])?;
            let raw = &args[2];
            let next = match verb {
                "set-weight" => {
                    paint_core::set_weight(&spec, 0, raw.parse().map_err(|_| "bad weight")?)
                }
                "set-opacity" => {
                    paint_core::set_opacity(&spec, 0, raw.parse().map_err(|_| "bad opacity")?)
                }
                "set-seed" => paint_core::set_seed(&spec, 0, raw.parse().map_err(|_| "bad seed")?),
                _ => paint_core::set_peak(&spec, 0, raw.parse().map_err(|_| "bad peak")?),
            }
            .map_err(|e| e.to_string())?;
            Ok(canonical(&next))
        }
        other => Err(format!("unknown verb: {other}")),
    }
}
