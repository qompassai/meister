//! Parity gates for the vendored `canon-core` crate (the Canon-Lock
//! fleet core; see `crates/canon-core/PARITY.md`): the vendored copy
//! is byte-identical to the crate of record prepared in the SFW
//! bundle, the Fixture Faye exemplar registry's hash chain verifies
//! against its pinned canon hash, and the palette statistic —
//! coverage plus the strengthened palette-presence and
//! histogram-distance terms — reproduces the witness numbers the
//! crate of record produces. If the bundled copies or the app/core
//! pair ever diverge, exactly one side's pins fail.

use std::path::{Path, PathBuf};

use canon_core::{
    aggregate_checks, amend_entry, deterministic_checks, entry_canon_hash, extract_image_facts,
    histogram_distance, histogram_status, palette_coverage, palette_presence, verify_entry_chain,
    AmendError, CanonEntry, CharacterBible, CheckStatus, ImageFacts, OverallVerdict, Registry,
};
use sha2::{Digest, Sha256};

/// Crate-of-record tree hash at vendoring time (PINS method:
/// SHA-256 over every file under the crate directory, sorted by
/// relative path with POSIX separators, excluding `target/` and
/// `PINS.txt`; per file feed the relative path as UTF-8, one NUL
/// byte, the raw file bytes, one NUL byte). This pin is the
/// strengthened-statistic crate (palette-presence + histogram
/// distance, PARITY.md 2026-12-02); it supersedes the
/// pre-strengthening pin d83a5c1a… of the original landing.
const CRATE_TREE_HASH: &str = "e64fa2bd4a678728ff66015af88607331c945ac984486c3a30ad5e510d1bd154";
/// Canon hash of the Fixture Faye entry in `canon/demo-canon.json`
/// (one demonstration amendment applied; see that file). The hash
/// binds identity, keeper pins, bible content and amendment count,
/// so it witnesses the registry format and the hash semantics at
/// once. Unchanged by the statistic strengthening.
const FAYE_CANON_HASH: &str = "a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce";
/// Palette coverage of the R/B channel-swapped witness image
/// against the Fixture Faye bible palette, as produced by the
/// crate of record: exactly one of six equal-mass colours survives
/// the swap inside tolerance 64, and the verdict is DRIFT FLAGGED.
/// The on-model witness is 1.0.
const SWAPPED_COVERAGE: f64 = 0.16666666666666669;
/// Strengthened-term witnesses on the same swapped image, measured
/// on the crate of record: presence also falls to one of six, and
/// the histogram distance against the on-model witness is total
/// (no extraction bucket is shared between the two images).
const SWAPPED_PRESENCE: f64 = 0.16666666666666666;
const SWAPPED_HISTOGRAM: f64 = 1.0;
/// Dropped-colour witness (the crate's strengthening control):
/// Faye's gold redistributed over the remaining on-palette colours
/// keeps coverage at 1.0 while presence falls to five of six.
const DROPPED_PRESENCE: f64 = 5.0 / 6.0;
/// Achromatic channel-swap witness (the Prima plant class, the
/// crate's second strengthening control): coverage stays in the
/// pass band at 0.9 and presence warns at 0.75, while the
/// histogram term lands the swap at 0.65 — warn band, never
/// pass-clean — and the aggregated verdict is REVIEW.
const ACHRO_COVERAGE: f64 = 0.9;
const ACHRO_PRESENCE: f64 = 0.75;
const ACHRO_HISTOGRAM: f64 = 0.65;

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

fn facts_of(runs: &[(u8, u8, u8, usize)]) -> ImageFacts {
    let mut px = Vec::new();
    let total: usize = runs.iter().map(|r| r.3).sum();
    for &(r, g, b, n) in runs {
        for _ in 0..n {
            px.extend_from_slice(&[r, g, b, 255]);
        }
    }
    extract_image_facts(&px, total as u32, 1, 6)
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
fn strengthened_terms_on_the_faye_witness_match_the_crate_of_record() {
    let e = faye_entry();
    let on = extract_image_facts(&witness_rgba(false), 60, 60, 6);
    let sw = extract_image_facts(&witness_rgba(true), 60, 60, 6);
    let pres_on = palette_presence(&on, &e.bible.palette, 64.0);
    assert!((pres_on - 1.0).abs() < 1e-9, "on-model presence {pres_on}");
    assert_eq!(histogram_distance(&on, &on), 0.0);
    let pres_sw = palette_presence(&sw, &e.bible.palette, 64.0);
    assert!(
        (pres_sw - SWAPPED_PRESENCE).abs() < 1e-12,
        "swapped presence {pres_sw}"
    );
    let hist_sw = histogram_distance(&on, &sw);
    assert!(
        (hist_sw - SWAPPED_HISTOGRAM).abs() < 1e-9,
        "swapped histogram {hist_sw}"
    );
    // The full check stack through the bundled copy: the on-model
    // witness is ON-MODEL and the swapped witness is DRIFT FLAGGED
    // under the strengthened statistic, as on the crate of record.
    let checks_on = deterministic_checks(&e.bible, &on, &on);
    assert_eq!(aggregate_checks(&checks_on), OverallVerdict::OnModel);
    let checks_sw = deterministic_checks(&e.bible, &on, &sw);
    assert_eq!(aggregate_checks(&checks_sw), OverallVerdict::DriftFlagged);
}

#[test]
fn presence_sees_a_dropped_colour_through_the_bundled_copy() {
    let e = faye_entry();
    // Faye's gold (227,179,65) dropped, its mass redistributed over
    // the remaining on-palette colours (the crate of record's
    // strengthening control, run here through the bundled copy).
    let dropped = facts_of(&[
        (193, 39, 45, 400),
        (242, 201, 160, 260),
        (31, 51, 80, 200),
        (245, 239, 226, 100),
        (14, 124, 123, 40),
    ]);
    let cov = palette_coverage(&dropped, &e.bible.palette, 64.0);
    assert!((cov - 1.0).abs() < 1e-9, "dropped-colour coverage {cov}");
    let pres = palette_presence(&dropped, &e.bible.palette, 64.0);
    assert!(
        (pres - DROPPED_PRESENCE).abs() < 1e-12,
        "dropped-colour presence {pres}"
    );
    let full = facts_of(&[
        (193, 39, 45, 400),
        (242, 201, 160, 250),
        (31, 51, 80, 200),
        (245, 239, 226, 100),
        (14, 124, 123, 30),
        (227, 179, 65, 20),
    ]);
    assert_eq!(palette_presence(&full, &e.bible.palette, 64.0), 1.0);
}

#[test]
fn histogram_sees_the_achromatic_channel_swap_through_the_bundled_copy() {
    // Near-achromatic palette (the Prima plant class): grey 35%,
    // skin 35%, pale blue 20%, red accent 10%. Coverage is blind to
    // the swap by construction; the histogram term must see it.
    let base: [(u8, u8, u8, usize); 4] = [
        (200, 200, 200, 350),
        (240, 200, 170, 350),
        (180, 200, 235, 200),
        (200, 30, 40, 100),
    ];
    let swapped: Vec<(u8, u8, u8, usize)> =
        base.iter().map(|&(r, g, b, n)| (b, g, r, n)).collect();
    let ref_facts = facts_of(&base);
    let cand_facts = facts_of(&swapped);
    let bible_palette: Vec<String> =
        ref_facts.palette.iter().map(|c| c.hex.clone()).collect();
    let cov = palette_coverage(&cand_facts, &bible_palette, 64.0);
    assert!(
        (cov - ACHRO_COVERAGE).abs() < 1e-9,
        "achromatic swapped coverage {cov}"
    );
    assert!(cov >= 0.70, "coverage stays in the pass band here, got {cov}");
    let pres = palette_presence(&cand_facts, &bible_palette, 64.0);
    assert!(
        (pres - ACHRO_PRESENCE).abs() < 1e-12,
        "achromatic swapped presence {pres}"
    );
    let hist = histogram_distance(&ref_facts, &cand_facts);
    assert!(
        (hist - ACHRO_HISTOGRAM).abs() < 1e-9,
        "achromatic swapped histogram {hist}"
    );
    assert_eq!(histogram_status(hist), CheckStatus::Warn);
    assert_eq!(histogram_distance(&ref_facts, &ref_facts), 0.0);
    // Aggregated through the bundled copy's check stack, the swap
    // lands at REVIEW — seen, routed to a human — never ON-MODEL.
    let bible = CharacterBible {
        name: "achromatic control".into(),
        hair: String::new(),
        eyes: String::new(),
        outfit: String::new(),
        accessories: vec![],
        palette: bible_palette,
        proportions: String::new(),
    };
    let checks = deterministic_checks(&bible, &ref_facts, &cand_facts);
    let status_of = |id: &str| {
        checks
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("check {id} present"))
            .status
    };
    assert_eq!(status_of("palette-coverage"), CheckStatus::Pass);
    assert_eq!(status_of("palette-presence"), CheckStatus::Warn);
    assert_eq!(status_of("histogram-distance"), CheckStatus::Warn);
    assert_eq!(aggregate_checks(&checks), OverallVerdict::Review);
}

#[test]
fn amendment_without_a_ruling_is_refused_and_mutates_nothing() {
    let mut e = faye_entry();
    let before = entry_canon_hash(&e);
    let r = amend_entry(&mut e, "accessories", "test choker", "", "2026-12-02");
    assert_eq!(r.unwrap_err(), AmendError::RefusedNoAuthorization);
    assert_eq!(entry_canon_hash(&e), before);
}
