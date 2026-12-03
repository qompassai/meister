//! canon-lock — the fleet CLI for the Canon-Lock mechanism core.
//!
//! Dual-usability surface: every operation the library exposes is
//! reachable here by hand, with the same semantics lanes get from
//! code. Commands:
//!   extract <image>                 image facts (adaptive palette) as JSON
//!   check   --registry F --character ID --candidate IMG [--reference IMG] [--json]
//!                                   severity-ranked drift report
//!   verify  --registry F            hash-chain + locally-resolvable keeper pins
//!   seal    --registry F            (re)compute every entry's canon_hash
//!   amend   --registry F --character ID --trait T --value V --ruling REF [--date D]
//!                                   surgical canon amendment (Owner act;
//!                                   refuses without --ruling)
//!   view    --registry F [--character ID]
//!                                   human-readable canon, amendments rendered
//!                                   with old values struck through (rule 13)

use canon_core::*;
use std::process::ExitCode;

fn load_facts(path: &str) -> Result<ImageFacts, String> {
    // Format is sniffed from content, not the file extension —
    // the browser decoder the app uses does the same, and estate
    // artefacts exist whose extension lies about their format
    // (Alma's cow-maid keeper is a JPEG under a .png name).
    let img = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("open {}: {}", path, e))?
        .decode()
        .map_err(|e| format!("open {}: {}", path, e))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    Ok(extract_image_facts(rgba.as_raw(), w, h, 6))
}

fn load_registry(path: &str) -> Result<Registry, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path, e))?;
    let reg: Registry = serde_json::from_str(&text).map_err(|e| format!("parse {}: {}", path, e))?;
    if reg.schema != REGISTRY_SCHEMA {
        return Err(format!("schema mismatch: {} (want {})", reg.schema, REGISTRY_SCHEMA));
    }
    Ok(reg)
}

fn save_registry_atomic(path: &str, reg: &Registry) -> Result<(), String> {
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())? + "\n";
    let tmp = format!("{}.tmp", path);
    std::fs::write(&tmp, &text).map_err(|e| format!("write {}: {}", tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename to {}: {}", path, e))
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn sha256_file(path: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {}", path, e))?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(format!("{:x}", h.finalize()))
}

fn cmd_extract(args: &[String]) -> Result<(), String> {
    let path = args.get(2).ok_or("usage: canon-lock extract <image>")?;
    let facts = load_facts(path)?;
    println!("{}", serde_json::to_string_pretty(&facts).map_err(|e| e.to_string())?);
    Ok(())
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let reg_path = arg(args, "--registry").ok_or("check needs --registry")?;
    let character = arg(args, "--character").ok_or("check needs --character")?;
    let candidate = arg(args, "--candidate").ok_or("check needs --candidate")?;
    let reg = load_registry(&reg_path)?;
    let entry = reg
        .get(&character)
        .ok_or_else(|| format!("no canon entry for {}", character))?;
    if entry.keeper.status != "pinned" {
        eprintln!(
            "warning: {} canon status is {} — checking against the bible text/palette only",
            character, entry.keeper.status
        );
    }
    let cand_facts = load_facts(&candidate)?;
    let ref_facts = match arg(args, "--reference") {
        Some(p) => Some(load_facts(&p)?),
        None => None,
    };
    let report = drift_report(entry, &cand_facts, ref_facts.as_ref(), &candidate);
    if args.iter().any(|a| a == "--json") {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        println!("canon check — {} (canon {})", report.character, &report.canon_hash[..12]);
        println!("candidate: {}", report.candidate);
        println!("palette coverage: {:.4}", report.coverage);
        println!("palette presence: {:.4}", report.presence);
        match report.histogram_distance {
            Some(d) => println!("histogram distance: {:.4}", d),
            None => println!("histogram distance: not run (no reference)"),
        }
        for c in &report.checks {
            println!(
                "  [{:>4}] {:<6} {} — {}",
                severity_of(c.status),
                c.status,
                c.label,
                c.detail
            );
        }
        println!("overall: {}", report.overall);
    }
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let reg_path = arg(args, "--registry").ok_or("verify needs --registry")?;
    let reg = load_registry(&reg_path)?;
    let mut bad = 0;
    for e in &reg.entries {
        let chain = verify_entry_chain(e);
        let mut notes = Vec::new();
        for a in &e.keeper.artefacts {
            if a.host == "workspace" {
                let resolved = if a.path.starts_with('/') {
                    a.path.clone()
                } else {
                    format!("{}/workspace/{}", std::env::var("HOME").unwrap_or_default(), a.path)
                };
                match sha256_file(&resolved) {
                    Ok(actual) if actual == a.sha256 => notes.push(format!("{}: pin OK", a.role)),
                    Ok(actual) => {
                        notes.push(format!("{}: PIN MISMATCH (file {})", a.role, &actual[..12]));
                        bad += 1;
                    }
                    Err(_) => notes.push(format!("{}: file not found here", a.role)),
                }
            } else {
                notes.push(format!("{}: {}-hosted reference (not hashed from this host)", a.role, a.host));
            }
        }
        match chain {
            Ok(()) => println!("{}: chain OK; keeper {}", e.character, notes.join("; ")),
            Err(msg) => {
                println!("{}: CHAIN BROKEN — {}", e.character, msg);
                bad += 1;
            }
        }
    }
    if bad > 0 {
        Err(format!("{} verification failure(s)", bad))
    } else {
        Ok(())
    }
}

fn cmd_seal(args: &[String]) -> Result<(), String> {
    let reg_path = arg(args, "--registry").ok_or("seal needs --registry")?;
    let mut reg = load_registry(&reg_path)?;
    for e in reg.entries.iter_mut() {
        e.canon_hash = entry_canon_hash(e);
        // Keep the last amendment's recorded hash in step with the seal.
        if let Some(last) = e.amendments.last_mut() {
            if last.canon_hash.is_empty() {
                last.canon_hash = e.canon_hash.clone();
            }
        }
    }
    save_registry_atomic(&reg_path, &reg)?;
    println!("sealed {} entries in {}", reg.entries.len(), reg_path);
    Ok(())
}

fn cmd_amend(args: &[String]) -> Result<(), String> {
    let reg_path = arg(args, "--registry").ok_or("amend needs --registry")?;
    let character = arg(args, "--character").ok_or("amend needs --character")?;
    let trait_name = arg(args, "--trait").ok_or("amend needs --trait")?;
    let value = arg(args, "--value").ok_or("amend needs --value")?;
    // --ruling is deliberately NOT defaulted: its absence is the
    // refusal path, exercised by the gates.
    let ruling = arg(args, "--ruling").unwrap_or_default();
    let date = arg(args, "--date").unwrap_or_else(|| "2026-12-02".to_string());
    let mut reg = load_registry(&reg_path)?;
    let entry = reg
        .get_mut(&character)
        .ok_or_else(|| format!("no canon entry for {}", character))?;
    let a = amend_entry(entry, &trait_name, &value, &ruling, &date).map_err(|e| e.to_string())?;
    save_registry_atomic(&reg_path, &reg)?;
    println!("amended {} trait {}", character, a.trait_name);
    println!("  old: {}", a.old_value);
    println!("  new: {}", a.new_value);
    println!("  ruling: {}", a.ruling);
    println!("  canon: {} -> {}", &a.prev_canon_hash[..12], &a.canon_hash[..12]);
    Ok(())
}

fn cmd_view(args: &[String]) -> Result<(), String> {
    let reg_path = arg(args, "--registry").ok_or("view needs --registry")?;
    let reg = load_registry(&reg_path)?;
    let only = arg(args, "--character");
    for e in &reg.entries {
        if let Some(c) = &only {
            if &e.character != c {
                continue;
            }
        }
        println!("# {} ({})", e.display_name, e.character);
        println!("- canon hash: `{}`", e.canon_hash);
        println!("- keeper: {} [{}]", e.keeper.kind, e.keeper.status);
        for a in &e.keeper.artefacts {
            println!("  - {} — `{}` sha256 `{}` ({})", a.role, a.path, a.sha256, a.host);
        }
        println!("- lock: {} — {}", e.lock.locked_at, e.lock.ruling);
        println!("- hair: {}", e.bible.hair);
        println!("- eyes: {}", e.bible.eyes);
        println!("- outfit: {}", e.bible.outfit);
        println!("- accessories: {}", e.bible.accessories.join("; "));
        println!("- palette: {}", e.bible.palette.join(", "));
        println!("- proportions: {}", e.bible.proportions);
        if !e.amendments.is_empty() {
            println!("- amendments:");
            for a in &e.amendments {
                println!(
                    "  {}. {} — {}: ~~{}~~ -> {} (ruling: {}; canon {} -> {})",
                    a.seq, a.date, a.trait_name, a.old_value, a.new_value, a.ruling,
                    &a.prev_canon_hash[..12], &a.canon_hash[..12]
                );
            }
        }
        println!();
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let r = match cmd {
        "extract" => cmd_extract(&args),
        "check" => cmd_check(&args),
        "verify" => cmd_verify(&args),
        "seal" => cmd_seal(&args),
        "amend" => cmd_amend(&args),
        "view" => cmd_view(&args),
        _ => Err("usage: canon-lock <extract|check|verify|seal|amend|view> ...".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("canon-lock: {}", msg);
            if msg.starts_with("REFUSED") {
                ExitCode::from(3)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
