//! Parity gates for the vendored `canon-core` crate (the Canon-Lock
//! fleet core; see `crates/canon-core/PARITY.md`): the vendored copy
//! is byte-identical to the crate of record prepared in the SFW
//! bundle, the Fixture Faye exemplar registry's hash chain verifies
//! against its pinned canon hash, and the palette statistic
//! reproduces the witness numbers the crate of record produces.
//! If the bundled copies or the app/core pair ever diverge, exactly
//! one side's pins fail.

use std::path::{Path, PathBuf};

use canon_core::{
    amend_entry, entry_canon_hash, extract_image_facts, palette_coverage, verify_entry_chain,
    AmendError, CanonEntry, Registry,
};
use sha2::{Digest, Sha256};

/// Crate-of-record tree hash at vendoring time (PINS method:
/// SHA-256 over every file under the crate directory, sorted by
/// relative path with POSIX separators, excluding `target/` and
/// `PINS.txt`; per file feed the relative path as UTF-8, one NUL
/// byte, the raw file bytes, one NUL byte).
const CRATE_TREE_HASH: &str = "d83a5c1a9d030b3f96d89d3413002d535cc683750067c69489898de0082cc758";
/// Canon hash of the Fixture Faye entry in `canon/demo-canon.json`
/// (one demonstration amendment applied; see that file). The hash
/// binds identity, keeper pins, bible content and amendment count,
/// so it witnesses the registry format and the hash semantics at
/// once.
const FAYE_CANON_HASH: &str = "a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce";
/// Palette coverage of the R/B channel-swapped witness image
/// against the Fixture Faye bible palette, as produced by the
/// crate of record (canon-lock 0.1.0): exactly one of six
/// equal-mass colours survives the swap inside tolerance 64, and
/// the verdict is DRIFT FLAGGED. The on-model witness is 1.0.
const SWAPPED_COVERAGE: f64 = 0.16666666666666669;

/// Fixture Faye's bible palette (from `canon/demo-canon.json`).
const BIBLE: [(u8, u8, u8); 6] = [
    (0xC1, 0x27, 0x2D),
    (0x0E, 0x7C, 0x7B),
    (0x1F, 0x33, 0x50),
    (0xE3, 0xB3, 0x41),
    (0xF2, 0xC9, 0xA0),
    (0xF5, 0xEF, 0xE2),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn crate_dir() -> PathBuf {
    repo_root().join("crates/canon-core")
}

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("vendored crate directory readable")
        .map(|e| e.expect("directory entry readable").path())
        .collect();
    entries.sort();
    for path in entries {
        let rel = path.strip_prefix(base).expect("path under crate dir");
        let rel_posix = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            if rel_posix != "target" {
                collect_files(&path, base, out);
            }
        } else if rel_posix != "PINS.txt" {
            out.push(path);
        }
    }
}

fn tree_hash(root: &Path) -> String {
    let mut files = Vec::new();
    collect_files(root, root, &mut files);
    let mut rels: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|p| {
            (
                p.strip_prefix(root)
                    .expect("path under crate dir")
                    .to_string_lossy()
                    .replace('\\', "/"),
                p,
            )
        })
        .collect();
    rels.sort_by(|a, b| a.0.cmp(&b.0));
    let mut buf: Vec<u8> = Vec::new();
    for (rel, path) in &rels {
        buf.extend_from_slice(rel.as_bytes());
        buf.push(0);
        buf.extend_from_slice(&std::fs::read(path).expect("vendored file readable"));
        buf.push(0);
    }
    format!("{:x}", Sha256::digest(&buf))
}

fn faye_entry() -> CanonEntry {
    let path = repo_root().join("canon/demo-canon.json");
    let text = std::fs::read_to_string(&path).expect("exemplar registry readable");
    let reg: Registry = serde_json::from_str(&text).expect("exemplar registry parses");
    reg.get("fixture-faye")
        .expect("fixture-faye entry present")
        .clone()
}

/// 60x60 RGBA witness image: six vertical bands of the bible
/// colours in equal mass, optionally with R/B channels swapped.
fn witness_rgba(swapped: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(60 * 60 * 4);
    for _y in 0..60 {
        for x in 0..60 {
            let (r, g, b) = BIBLE[x / 10];
            let (r, g, b) = if swapped { (b, g, r) } else { (r, g, b) };
            v.extend_from_slice(&[r, g, b, 255]);
        }
    }
    v
}

#[test]
fn vendored_crate_tree_hash_matches_the_crate_of_record() {
    assert_eq!(tree_hash(&crate_dir()), CRATE_TREE_HASH);
}

#[test]
fn exemplar_registry_chain_verifies_with_pinned_canon_hash() {
    let e = faye_entry();
    verify_entry_chain(&e).expect("exemplar chain verifies");
    assert_eq!(entry_canon_hash(&e), FAYE_CANON_HASH);
    assert_eq!(e.canon_hash, FAYE_CANON_HASH);
}

#[test]
fn palette_witness_numbers_match_the_crate_of_record() {
    let e = faye_entry();
    let on = extract_image_facts(&witness_rgba(false), 60, 60, 6);
    let cov_on = palette_coverage(&on, &e.bible.palette, 64.0);
    assert!((cov_on - 1.0).abs() < 1e-9, "on-model coverage {cov_on}");
    let sw = extract_image_facts(&witness_rgba(true), 60, 60, 6);
    let cov_sw = palette_coverage(&sw, &e.bible.palette, 64.0);
    assert!(
        (cov_sw - SWAPPED_COVERAGE).abs() < 1e-12,
        "swapped coverage {cov_sw}"
    );
}

#[test]
fn amendment_without_a_ruling_is_refused_and_mutates_nothing() {
    let mut e = faye_entry();
    let before = entry_canon_hash(&e);
    let r = amend_entry(&mut e, "accessories", "test choker", "", "2026-12-02");
    assert_eq!(r.unwrap_err(), AmendError::RefusedNoAuthorization);
    assert_eq!(entry_canon_hash(&e), before);
}
