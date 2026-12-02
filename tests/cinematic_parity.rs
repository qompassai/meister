//! Parity gates for the vendored `cinematic-core` crate (SPEC §7):
//! the vendored copy is byte-identical to the crate of record, and
//! the parity fixture freezes and manifests to the pinned hashes
//! shared with the ardor side. If the two vendored copies or the
//! two surfaces ever diverge, exactly one side's pins fail.

use std::path::{Path, PathBuf};

use cinematic_core::{freeze_document, manifest_document, sha256_hex};
use serde_json::Value;

/// Crate-of-record tree hash at vendoring time (PINS.txt method:
/// SHA-256 over every file under the crate directory, sorted by
/// relative path with POSIX separators, excluding `target/` and
/// `PINS.txt`; per file feed the relative path as UTF-8, one NUL
/// byte, the raw file bytes, one NUL byte).
const CRATE_TREE_HASH: &str = "83240dda5592a492bb65f4ac6e3de67acf2a1c124b64fdb9f3dfaea80f09534c";
/// Frozen hash of `fixtures/parity-shot.json` (SPEC §7).
const PARITY_FROZEN_HASH: &str = "cbcf0cb6a092ea162f43b43b1f4fed3719dcbf4243035e47722ba0dbcdebb239";
/// Manifest hash of the parity fixture (SPEC §7).
const PARITY_MANIFEST_HASH: &str =
    "2e3df3ea61103d19292aadc10f7d52f6ad444a18cb75db909a0e8c7f15e7286f";

fn crate_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/cinematic-core")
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
    sha256_hex(&buf)
}

fn parity_fixture() -> Value {
    let path = crate_dir().join("fixtures/parity-shot.json");
    let text = std::fs::read_to_string(&path).expect("parity fixture readable");
    serde_json::from_str(&text).expect("parity fixture parses")
}

#[test]
fn vendored_crate_tree_hash_matches_the_crate_of_record() {
    assert_eq!(tree_hash(&crate_dir()), CRATE_TREE_HASH);
}

#[test]
fn parity_fixture_freezes_to_the_pinned_hash() {
    let frozen = freeze_document(&parity_fixture()).expect("parity fixture freezes");
    assert_eq!(
        frozen["freeze"]["hash"].as_str().expect("freeze hash"),
        PARITY_FROZEN_HASH
    );
}

#[test]
fn parity_fixture_manifest_matches_the_pinned_hash() {
    let manifest = manifest_document(&parity_fixture()).expect("parity manifest builds");
    assert_eq!(
        manifest["freeze"]["hash"].as_str().expect("manifest hash"),
        PARITY_MANIFEST_HASH
    );
}
