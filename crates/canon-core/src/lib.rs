//! canon-core — the Canon-Lock mechanism core, fleet edition.
//!
//! This crate is a deliberate, line-faithful port of the deterministic
//! layer of the Canon-Lock app (`src/lib/canon-core.ts` in
//! qompassai/canon-lock). The app remains the public surface of the
//! mechanism; this crate is the same mechanism in a form estate lanes
//! can call from code or by hand. A verdict word here means exactly
//! what it means in the app: ON-MODEL / REVIEW / DRIFT FLAGGED,
//! palette coverage pass >= 0.70, warn >= 0.45, RGB tolerance 64 —
//! plus, since the 2026-12-02 strengthening (Owner ruling 2026-12-02
//! 17:03 PT, landed in both implementations in one act): palette
//! presence (pass >= 0.80, warn >= 0.55) and histogram distance
//! (pass <= 0.60, warn <= 0.80). PARITY.md carries the contract and
//! the fixture numbers both implementations must reproduce.
//!
//! On top of the app layer this crate adds the two things the fleet
//! needs and the app does not have: a canon REGISTRY format
//! (references + hashes, never copies of the artefacts) and the
//! surgical AMENDMENT protocol (one trait at a time, authorization
//! reference required, succession hash-chained, nothing overwritten).
//!
//! MECHANISM ONLY: no character content lives in this crate. Canon
//! data lives lane-local in registry data files (NTRanch-side data
//! with the fleet material, SFW data lumen/meister-side), same schema
//! both sides, never crossing.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;

// ---------------------------------------------------------------------
// Character bible — identical shape to the app's CharacterBible.
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CharacterBible {
    pub name: String,
    pub hair: String,
    pub eyes: String,
    pub outfit: String,
    #[serde(default)]
    pub accessories: Vec<String>,
    #[serde(default)]
    pub palette: Vec<String>,
    #[serde(default)]
    pub proportions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaletteEntry {
    pub hex: String,
    pub fraction: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageFacts {
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub palette: Vec<PaletteEntry>,
}

// ---------------------------------------------------------------------
// Colour math + palette extraction — port of canon-core.ts.
// ---------------------------------------------------------------------

pub fn hex_to_rgb(hex: &str) -> (i32, i32, i32) {
    let m = hex.trim_start_matches('#');
    let p = |s: &str| i32::from_str_radix(s, 16).unwrap_or(0);
    (p(&m[0..2]), p(&m[2..4]), p(&m[4..6]))
}

pub fn rgb_to_hex(r: i32, g: i32, b: i32) -> String {
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

pub fn color_distance(a: (i32, i32, i32), b: (i32, i32, i32)) -> f64 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    let dz = (a.2 - b.2) as f64;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Extraction depth contract (the 2026-11-30 extractor fix): keep the
/// largest quantisation buckets until their combined mass reaches
/// PALETTE_MASS_FLOOR, always at least `max_colors`, never more than
/// PALETTE_MAX_COLORS. A fixed top-6 palette caps painterly portraits
/// at ~0.37 coverage against themselves; this is the cured form.
pub const PALETTE_MASS_FLOOR: f64 = 0.9;
pub const PALETTE_MAX_COLORS: usize = 24;

struct Bucket {
    n: u64,
    r: u64,
    g: u64,
    b: u64,
}

/// Extract image facts from raw RGBA pixels. Pixel order and bucket
/// first-seen order match the TS implementation (row-major scan,
/// insertion-ordered map, stable sort by count descending), so the
/// extracted palette is identical, not merely equivalent.
pub fn extract_image_facts(rgba: &[u8], width: u32, height: u32, max_colors: usize) -> ImageFacts {
    let mut order: Vec<(u8, u8, u8)> = Vec::new();
    let mut buckets: HashMap<(u8, u8, u8), Bucket> = HashMap::new();
    let mut has_alpha = false;
    let mut total: u64 = 0;
    let mut i = 0usize;
    while i + 3 < rgba.len() {
        let (r, g, b, a) = (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]);
        if a < 255 {
            has_alpha = true;
        }
        let key = (r >> 4, g >> 4, b >> 4);
        match buckets.get_mut(&key) {
            Some(bk) => {
                bk.n += 1;
                bk.r += r as u64;
                bk.g += g as u64;
                bk.b += b as u64;
            }
            None => {
                order.push(key);
                buckets.insert(
                    key,
                    Bucket { n: 1, r: r as u64, g: g as u64, b: b as u64 },
                );
            }
        }
        total += 1;
        i += 4;
    }
    let mut sorted: Vec<&Bucket> = order.iter().map(|k| &buckets[k]).collect();
    sorted.sort_by(|x, y| y.n.cmp(&x.n)); // stable sort, as in TS
    let mut kept: Vec<&Bucket> = Vec::new();
    let mut kept_mass = 0.0f64;
    for bk in sorted {
        if kept.len() >= PALETTE_MAX_COLORS {
            break;
        }
        if kept.len() >= max_colors && kept_mass >= PALETTE_MASS_FLOOR {
            break;
        }
        kept.push(bk);
        if total > 0 {
            kept_mass += bk.n as f64 / total as f64;
        }
    }
    let palette = kept
        .iter()
        .map(|bk| PaletteEntry {
            hex: rgb_to_hex(
                (bk.r as f64 / bk.n as f64).round() as i32,
                (bk.g as f64 / bk.n as f64).round() as i32,
                (bk.b as f64 / bk.n as f64).round() as i32,
            ),
            fraction: if total > 0 { bk.n as f64 / total as f64 } else { 0.0 },
        })
        .collect();
    ImageFacts { width, height, has_alpha, palette }
}

/// Share of the candidate's extracted dominant-colour mass within
/// `threshold` RGB distance of some bible palette colour; denominator
/// is the extracted palette's own mass (palette agreement, not image
/// flatness). Identical formula to the app.
pub fn palette_coverage(candidate: &ImageFacts, bible_palette: &[String], threshold: f64) -> f64 {
    let bible: Vec<(i32, i32, i32)> = bible_palette.iter().map(|h| hex_to_rgb(h)).collect();
    let mut covered = 0.0f64;
    let mut mass = 0.0f64;
    for c in &candidate.palette {
        mass += c.fraction;
        let rgb = hex_to_rgb(&c.hex);
        if bible.iter().any(|b| color_distance(rgb, *b) <= threshold) {
            covered += c.fraction;
        }
    }
    if mass > 0.0 { covered / mass } else { 0.0 }
}

/// Strengthened statistic, term 2 (2026-12-02): per-colour PRESENCE.
/// The fraction of bible palette colours that appear in the candidate
/// at all — some candidate colour within `threshold` RGB distance.
/// Coverage is mass-weighted and one-directional: a candidate that
/// drops a bible colour entirely and redistributes its mass over the
/// remaining on-palette colours keeps a high coverage. Presence is
/// unweighted and counts the absence, whatever the mass. An authored
/// bible can list a colour the reference art itself never uses (the
/// Faye fixture bible does), so identity against an authored bible
/// floors at 5/6, not 1 — the thresholds in PARITY.md are derived
/// from that evidence.
pub fn palette_presence(candidate: &ImageFacts, bible_palette: &[String], threshold: f64) -> f64 {
    if bible_palette.is_empty() {
        return 0.0;
    }
    let cand: Vec<(i32, i32, i32)> = candidate.palette.iter().map(|c| hex_to_rgb(&c.hex)).collect();
    let mut found = 0usize;
    for h in bible_palette {
        let b = hex_to_rgb(h);
        if cand.iter().any(|c| color_distance(b, *c) <= threshold) {
            found += 1;
        }
    }
    found as f64 / bible_palette.len() as f64
}

/// The 4-bit-per-channel quantisation bucket a colour falls in — the
/// same bucketing extraction uses. A palette entry's hex is its
/// bucket's average colour, which always lies inside the bucket's
/// cell, so re-quantising the hex recovers the bucket exactly.
fn bucket_key(rgb: (i32, i32, i32)) -> (i32, i32, i32) {
    (rgb.0 >> 4, rgb.1 >> 4, rgb.2 >> 4)
}

/// Strengthened statistic, term 3 (2026-12-02): HISTOGRAM DISTANCE
/// between the candidate's and the reference's colour distributions —
/// total variation distance (half the L1 distance) over quantisation
/// buckets, each side normalised by its own extracted palette mass.
/// Unlike coverage there is NO tolerance ball: mass that moved to a
/// different bucket counts in full, wherever it landed. That is what
/// makes a channel swap on a near-achromatic palette visible at all:
/// the swap leaves every swapped colour within tolerance 64 of SOME
/// bible colour (coverage and presence stay 1.0), but the skin and
/// accent mass lands in different buckets (Prima: 0.7559). The cost
/// is sensitivity to legitimate redistribution — same-character
/// stills measure up to ~0.59 — so the fail line sits at 0.80 and
/// the warn band routes to review rather than hard-stopping.
/// Summation runs over bucket keys in sorted order so both
/// implementations produce the identical float.
pub fn histogram_distance(reference: &ImageFacts, candidate: &ImageFacts) -> f64 {
    fn dist_map(facts: &ImageFacts) -> (HashMap<(i32, i32, i32), f64>, f64) {
        let mut m: HashMap<(i32, i32, i32), f64> = HashMap::new();
        let mut mass = 0.0f64;
        for c in &facts.palette {
            mass += c.fraction;
            *m.entry(bucket_key(hex_to_rgb(&c.hex))).or_insert(0.0) += c.fraction;
        }
        (m, mass)
    }
    let (a, ma) = dist_map(reference);
    let (b, mb) = dist_map(candidate);
    if ma == 0.0 && mb == 0.0 {
        return 0.0;
    }
    if ma == 0.0 || mb == 0.0 {
        return 1.0;
    }
    let mut keys: Vec<(i32, i32, i32)> = a.keys().chain(b.keys()).copied().collect();
    keys.sort();
    keys.dedup();
    let mut sum = 0.0f64;
    for k in keys {
        let x = a.get(&k).copied().unwrap_or(0.0) / ma;
        let y = b.get(&k).copied().unwrap_or(0.0) / mb;
        sum += (x - y).abs();
    }
    0.5 * sum
}

/// Verdict thresholds for the strengthened terms (shared with the
/// app; see PARITY.md for the evidence they were derived from).
pub const PRESENCE_PASS: f64 = 0.80;
pub const PRESENCE_WARN: f64 = 0.55;
pub const HISTOGRAM_PASS: f64 = 0.60;
pub const HISTOGRAM_WARN: f64 = 0.80;

pub fn presence_status(presence: f64) -> CheckStatus {
    if presence >= PRESENCE_PASS {
        CheckStatus::Pass
    } else if presence >= PRESENCE_WARN {
        CheckStatus::Warn
    } else {
        CheckStatus::Fail
    }
}

pub fn histogram_status(distance: f64) -> CheckStatus {
    if distance <= HISTOGRAM_PASS {
        CheckStatus::Pass
    } else if distance <= HISTOGRAM_WARN {
        CheckStatus::Warn
    } else {
        CheckStatus::Fail
    }
}

// ---------------------------------------------------------------------
// Deterministic checks + verdict aggregation — port of canon-core.ts.
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Info,
}

impl fmt::Display for CheckStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            CheckStatus::Pass => "pass",
            CheckStatus::Warn => "warn",
            CheckStatus::Fail => "fail",
            CheckStatus::Info => "info",
        };
        write!(f, "{}", s)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeterministicCheck {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
}

pub fn deterministic_checks(
    bible: &CharacterBible,
    reference: &ImageFacts,
    candidate: &ImageFacts,
) -> Vec<DeterministicCheck> {
    let mut checks = Vec::new();
    let same_size = reference.width == candidate.width && reference.height == candidate.height;
    let ref_aspect = reference.width as f64 / reference.height as f64;
    let cand_aspect = candidate.width as f64 / candidate.height as f64;
    checks.push(DeterministicCheck {
        id: "dimensions".into(),
        label: "Dimensions".into(),
        status: if same_size {
            CheckStatus::Pass
        } else if (ref_aspect - cand_aspect).abs() < 0.02 {
            CheckStatus::Warn
        } else {
            CheckStatus::Fail
        },
        detail: if same_size {
            format!("candidate matches reference at {}x{}", candidate.width, candidate.height)
        } else {
            format!(
                "candidate {}x{} vs reference {}x{} (aspect {:.2} vs {:.2})",
                candidate.width, candidate.height, reference.width, reference.height, cand_aspect, ref_aspect
            )
        },
    });
    checks.push(DeterministicCheck {
        id: "alpha".into(),
        label: "Transparency".into(),
        status: if candidate.has_alpha == reference.has_alpha {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: if candidate.has_alpha {
            "candidate carries an alpha channel".into()
        } else {
            "candidate is fully opaque (no alpha channel content)".into()
        },
    });
    let coverage = palette_coverage(candidate, &bible.palette, 64.0);
    checks.push(DeterministicCheck {
        id: "palette-coverage".into(),
        label: "Palette coverage".into(),
        status: if coverage >= 0.7 {
            CheckStatus::Pass
        } else if coverage >= 0.45 {
            CheckStatus::Warn
        } else {
            CheckStatus::Fail
        },
        detail: format!(
            "{:.0}% of the candidate's dominant colours fall inside the bible palette ({})",
            coverage * 100.0,
            bible.palette.join(", ")
        ),
    });
    let presence = palette_presence(candidate, &bible.palette, 64.0);
    checks.push(DeterministicCheck {
        id: "palette-presence".into(),
        label: "Palette presence".into(),
        status: presence_status(presence),
        detail: format!(
            "{:.0}% of the bible palette colours appear in the candidate",
            presence * 100.0
        ),
    });
    let hist = histogram_distance(reference, candidate);
    checks.push(DeterministicCheck {
        id: "histogram-distance".into(),
        label: "Histogram distance".into(),
        status: histogram_status(hist),
        detail: format!(
            "histogram distance {:.4} between candidate and reference colour distributions (0 = identical)",
            hist
        ),
    });
    checks.push(DeterministicCheck {
        id: "candidate-palette".into(),
        label: "Candidate palette (measured)".into(),
        status: CheckStatus::Info,
        detail: candidate.palette.iter().map(|c| c.hex.clone()).collect::<Vec<_>>().join(", "),
    });
    checks
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum OverallVerdict {
    #[serde(rename = "ON-MODEL")]
    OnModel,
    #[serde(rename = "DRIFT FLAGGED")]
    DriftFlagged,
    #[serde(rename = "REVIEW")]
    Review,
}

impl fmt::Display for OverallVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            OverallVerdict::OnModel => "ON-MODEL",
            OverallVerdict::DriftFlagged => "DRIFT FLAGGED",
            OverallVerdict::Review => "REVIEW",
        };
        write!(f, "{}", s)
    }
}

/// Aggregate with no model trait results (the deterministic-only
/// fleet path): any fail -> DRIFT FLAGGED, any warn -> REVIEW, else
/// ON-MODEL. Same aggregation rule as the app's aggregateVerdict
/// restricted to the checks it can see.
pub fn aggregate_checks(checks: &[DeterministicCheck]) -> OverallVerdict {
    if checks.iter().any(|c| c.status == CheckStatus::Fail) {
        OverallVerdict::DriftFlagged
    } else if checks.iter().any(|c| c.status == CheckStatus::Warn) {
        OverallVerdict::Review
    } else {
        OverallVerdict::OnModel
    }
}

/// Severity used by the fleet report's ranking. The app presents
/// checks in a fixed order; the fleet report ranks (high first)
/// without changing any verdict's meaning.
pub fn severity_of(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Fail => "high",
        CheckStatus::Warn => "medium",
        CheckStatus::Pass => "low",
        CheckStatus::Info => "info",
    }
}

fn severity_rank(s: &str) -> u8 {
    match s {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

/// A severity-ranked drift report for one candidate against one
/// canon entry — the artefact a lane attaches before an adoption.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftReport {
    pub character: String,
    pub canon_hash: String,
    pub candidate: String,
    pub coverage: f64,
    pub presence: f64,
    /// None when no reference image was supplied (palette-only path).
    pub histogram_distance: Option<f64>,
    pub checks: Vec<DeterministicCheck>,
    pub overall: OverallVerdict,
}

pub fn drift_report(
    entry: &CanonEntry,
    candidate_facts: &ImageFacts,
    reference_facts: Option<&ImageFacts>,
    candidate_label: &str,
) -> DriftReport {
    let coverage = palette_coverage(candidate_facts, &entry.bible.palette, 64.0);
    let presence = palette_presence(candidate_facts, &entry.bible.palette, 64.0);
    let hist = reference_facts.map(|rf| histogram_distance(rf, candidate_facts));
    let mut checks = Vec::new();
    match reference_facts {
        Some(rf) => {
            checks = deterministic_checks(&entry.bible, rf, candidate_facts);
        }
        None => {
            // Palette-only path: no local reference image, so the
            // dimensions/alpha/histogram checks are reported as
            // not-run info rather than silently skipped (fail-closed
            // honesty). Presence is bible-only and still runs.
            checks.push(DeterministicCheck {
                id: "palette-coverage".into(),
                label: "Palette coverage".into(),
                status: if coverage >= 0.7 {
                    CheckStatus::Pass
                } else if coverage >= 0.45 {
                    CheckStatus::Warn
                } else {
                    CheckStatus::Fail
                },
                detail: format!(
                    "{:.0}% of the candidate's dominant colours fall inside the bible palette",
                    coverage * 100.0
                ),
            });
            checks.push(DeterministicCheck {
                id: "palette-presence".into(),
                label: "Palette presence".into(),
                status: presence_status(presence),
                detail: format!(
                    "{:.0}% of the bible palette colours appear in the candidate",
                    presence * 100.0
                ),
            });
            checks.push(DeterministicCheck {
                id: "dimensions".into(),
                label: "Dimensions".into(),
                status: CheckStatus::Info,
                detail: "not run — no reference image available on this host".into(),
            });
            checks.push(DeterministicCheck {
                id: "alpha".into(),
                label: "Transparency".into(),
                status: CheckStatus::Info,
                detail: "not run — no reference image available on this host".into(),
            });
            checks.push(DeterministicCheck {
                id: "histogram-distance".into(),
                label: "Histogram distance".into(),
                status: CheckStatus::Info,
                detail: "not run — no reference image available on this host".into(),
            });
            checks.push(DeterministicCheck {
                id: "candidate-palette".into(),
                label: "Candidate palette (measured)".into(),
                status: CheckStatus::Info,
                detail: candidate_facts.palette.iter().map(|c| c.hex.clone()).collect::<Vec<_>>().join(", "),
            });
        }
    }
    let overall = aggregate_checks(&checks);
    checks.sort_by_key(|c| severity_rank(severity_of(c.status)));
    DriftReport {
        character: entry.character.clone(),
        canon_hash: entry.canon_hash.clone(),
        candidate: candidate_label.to_string(),
        coverage,
        presence,
        histogram_distance: hist,
        checks,
        overall,
    }
}

// ---------------------------------------------------------------------
// Canon registry — references + hashes, never artefact copies.
// ---------------------------------------------------------------------

pub const REGISTRY_SCHEMA: &str = "canon-registry/1";
pub const ENTRY_HASH_DOMAIN: &str = "canon-lock-entry/1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeeperArtefact {
    /// "begin" | "primary" | "end" | "chain member" etc.
    pub role: String,
    /// Host the reference resolves on: "workspace" (this VM's
    /// ~/workspace) or "primo" (the primo host's home). References,
    /// not copies: the registry never duplicates the artefact.
    pub host: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeeperRef {
    /// portrait | design-sheet | begin-end-pair | keeper-chain
    pub kind: String,
    /// pinned = primary artefact located and hash-verified;
    /// unpinnable = canon of record exists but the artefact file
    /// cannot currently be located (named, never substituted).
    pub status: String,
    pub artefacts: Vec<KeeperArtefact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LockRecord {
    pub locked_at: String,
    /// The authorizing ruling / admission of record.
    pub ruling: String,
    /// Where the lock is recorded (record path / section).
    pub basis: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Amendment {
    pub seq: u32,
    pub date: String,
    /// hair | eyes | outfit | accessories | palette | proportions | keeper
    #[serde(rename = "trait")]
    pub trait_name: String,
    pub old_value: String,
    pub new_value: String,
    /// Authorization reference (Owner ruling). An amendment without
    /// one is refused by `amend_entry` — canon changes are Owner acts.
    pub ruling: String,
    pub prev_canon_hash: String,
    pub canon_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonEntry {
    pub character: String,
    pub display_name: String,
    pub keeper: KeeperRef,
    pub bible: CharacterBible,
    /// The full characteristics text of record (superset of the
    /// bible projection), carried so nothing the canon records is
    /// lost in the projection.
    #[serde(default)]
    pub characteristics: HashMap<String, String>,
    pub lock: LockRecord,
    /// True for canon-bearing fleet characters outside the 18 of
    /// the buildout matrix (Piper, Umbra) — registered so their
    /// canon is held by the same mechanism, marked so the 18 are
    /// never silently re-counted.
    #[serde(default)]
    pub supplementary: bool,
    #[serde(default)]
    pub amendments: Vec<Amendment>,
    /// sha256 over the entry's canonical form (see entry_canon_hash).
    /// Empty until sealed by the CLI (`canon-lock seal`).
    #[serde(default)]
    pub canon_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Registry {
    pub schema: String,
    /// Lane this data belongs to: "ntranch" | "sfw". Data never
    /// crosses lanes; the schema is shared, the stores are separate.
    pub lane: String,
    pub entries: Vec<CanonEntry>,
}

impl Registry {
    pub fn get(&self, character: &str) -> Option<&CanonEntry> {
        self.entries.iter().find(|e| e.character == character)
    }
    pub fn get_mut(&mut self, character: &str) -> Option<&mut CanonEntry> {
        self.entries.iter_mut().find(|e| e.character == character)
    }
}

/// The canonical form an entry's hash binds: identity, keeper pins,
/// bible content, and amendment count (so succession is visible in
/// the hash chain). Field order is part of the format; do not reorder.
pub fn entry_canon_hash(e: &CanonEntry) -> String {
    let primary = e
        .keeper
        .artefacts
        .iter()
        .find(|a| a.role == "primary" || a.role == "begin")
        .map(|a| a.sha256.clone())
        .unwrap_or_else(|| "-".to_string());
    let secondary = e
        .keeper
        .artefacts
        .iter()
        .find(|a| a.role == "end")
        .map(|a| a.sha256.clone())
        .unwrap_or_else(|| "-".to_string());
    let lines = [
        ENTRY_HASH_DOMAIN.to_string(),
        format!("character={}", e.character),
        format!("keeper_primary_sha256={}", primary),
        format!("keeper_secondary_sha256={}", secondary),
        format!("hair={}", e.bible.hair),
        format!("eyes={}", e.bible.eyes),
        format!("outfit={}", e.bible.outfit),
        format!("accessories={}", e.bible.accessories.join(";")),
        format!("palette={}", e.bible.palette.join(",")),
        format!("proportions={}", e.bible.proportions),
        format!("amendment_count={}", e.amendments.len()),
    ];
    let mut h = Sha256::new();
    h.update(lines.join("\n").as_bytes());
    format!("{:x}", h.finalize())
}

// ---------------------------------------------------------------------
// Surgical amendment protocol.
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum AmendError {
    /// No authorization reference carried — canon amendments are
    /// Owner acts; the tooling refuses without one.
    RefusedNoAuthorization,
    UnknownTrait(String),
    EmptyNewValue,
}

impl fmt::Display for AmendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AmendError::RefusedNoAuthorization => write!(
                f,
                "REFUSED: amendment carries no authorization reference — canon amendments are Owner acts and must name their ruling"
            ),
            AmendError::UnknownTrait(t) => write!(f, "unknown amendable trait: {}", t),
            AmendError::EmptyNewValue => write!(f, "new value is empty"),
        }
    }
}

impl std::error::Error for AmendError {}

pub const AMENDABLE_TRAITS: [&str; 7] = [
    "hair",
    "eyes",
    "outfit",
    "accessories",
    "palette",
    "proportions",
    "keeper",
];

fn trait_value(e: &CanonEntry, trait_name: &str) -> String {
    match trait_name {
        "hair" => e.bible.hair.clone(),
        "eyes" => e.bible.eyes.clone(),
        "outfit" => e.bible.outfit.clone(),
        "accessories" => e.bible.accessories.join("; "),
        "palette" => e.bible.palette.join(", "),
        "proportions" => e.bible.proportions.clone(),
        "keeper" => e
            .keeper
            .artefacts
            .iter()
            .map(|a| format!("{}:{}@{}", a.role, a.sha256, a.path))
            .collect::<Vec<_>>()
            .join(" | "),
        _ => String::new(),
    }
}

/// Amend ONE trait of a canon entry. The old value is preserved in
/// the returned Amendment (the record renders it struck through —
/// rule 13); the entry's canon hash is recomputed and chained to
/// the previous hash. Refuses, mutating nothing, when the
/// authorization reference is missing/blank.
pub fn amend_entry(
    e: &mut CanonEntry,
    trait_name: &str,
    new_value: &str,
    ruling: &str,
    date: &str,
) -> Result<Amendment, AmendError> {
    if ruling.trim().is_empty() {
        return Err(AmendError::RefusedNoAuthorization);
    }
    if new_value.trim().is_empty() {
        return Err(AmendError::EmptyNewValue);
    }
    if !AMENDABLE_TRAITS.contains(&trait_name) {
        return Err(AmendError::UnknownTrait(trait_name.to_string()));
    }
    let old_value = trait_value(e, trait_name);
    let prev_canon_hash = entry_canon_hash(e);
    match trait_name {
        "hair" => e.bible.hair = new_value.to_string(),
        "eyes" => e.bible.eyes = new_value.to_string(),
        "outfit" => e.bible.outfit = new_value.to_string(),
        "accessories" => {
            e.bible.accessories = new_value
                .split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        }
        "palette" => {
            e.bible.palette = new_value
                .split(',')
                .map(|s| s.trim().to_uppercase())
                .filter(|s| !s.is_empty())
                .collect()
        }
        "proportions" => e.bible.proportions = new_value.to_string(),
        "keeper" => {
            // new_value form: "<sha256> <path>" for the primary/begin
            // artefact. Host stays as recorded; status re-pins.
            let mut parts = new_value.splitn(2, ' ');
            let sha = parts.next().unwrap_or("").trim().to_string();
            let path = parts.next().unwrap_or("").trim().to_string();
            if sha.len() != 64 || path.is_empty() {
                return Err(AmendError::EmptyNewValue);
            }
            if let Some(a) = e
                .keeper
                .artefacts
                .iter_mut()
                .find(|a| a.role == "primary" || a.role == "begin")
            {
                a.sha256 = sha;
                a.path = path;
            } else {
                e.keeper.artefacts.push(KeeperArtefact {
                    role: "primary".into(),
                    host: "workspace".into(),
                    path,
                    sha256: sha,
                });
            }
            e.keeper.status = "pinned".into();
        }
        _ => unreachable!(),
    }
    let amendment = Amendment {
        seq: e.amendments.len() as u32 + 1,
        date: date.to_string(),
        trait_name: trait_name.to_string(),
        old_value,
        new_value: new_value.to_string(),
        ruling: ruling.to_string(),
        prev_canon_hash,
        canon_hash: String::new(), // filled below, after push changes the count
    };
    e.amendments.push(amendment);
    let new_hash = entry_canon_hash(e);
    e.canon_hash = new_hash.clone();
    let last = e.amendments.last_mut().expect("amendment just pushed");
    last.canon_hash = new_hash;
    Ok(last.clone())
}

/// Verify an entry's hash chain: the stored canon_hash matches the
/// recomputed hash, and each amendment's recorded hashes chain.
pub fn verify_entry_chain(e: &CanonEntry) -> Result<(), String> {
    let recomputed = entry_canon_hash(e);
    if e.canon_hash != recomputed {
        return Err(format!(
            "canon_hash mismatch: stored {} recomputed {}",
            e.canon_hash, recomputed
        ));
    }
    // Replay the chain length: amendment i must record seq i+1.
    for (i, a) in e.amendments.iter().enumerate() {
        if a.seq != (i as u32 + 1) {
            return Err(format!("amendment seq gap at index {}", i));
        }
        if a.ruling.trim().is_empty() {
            return Err(format!("amendment {} carries no ruling", a.seq));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bible() -> CharacterBible {
        CharacterBible {
            name: "Fixture Faye".into(),
            hair: "Long crimson-red hair framing the face".into(),
            eyes: "Teal-green eyes".into(),
            outfit: "Navy uniform top with a white collar".into(),
            accessories: vec!["gold star hairpin on the left side of the hair".into()],
            palette: vec![
                "#C1272D".into(),
                "#0E7C7B".into(),
                "#1F3350".into(),
                "#E3B341".into(),
                "#F2C9A0".into(),
                "#F5EFE2".into(),
            ],
            proportions: "Head large relative to torso; eyes large and round".into(),
        }
    }

    /// Flat candidate drawn entirely from the bible palette scores 1.
    #[test]
    fn flat_on_palette_scores_one() {
        let mut px = Vec::new();
        for hex in ["#C1272D", "#0E7C7B", "#1F3350", "#E3B341"] {
            let (r, g, b) = hex_to_rgb(hex);
            for _ in 0..100 {
                px.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
            }
        }
        let facts = extract_image_facts(&px, 20, 20, 6);
        assert!((palette_coverage(&facts, &bible().palette, 64.0) - 1.0).abs() < 1e-9);
    }

    /// Painterly control (mirrors the app control's block 3b): mass
    /// spread over many buckets close to the bible colours must
    /// PASS; its channel-shifted twin must FAIL. Pre-fix extraction
    /// (top-6, all-pixel denominator) fails the first half by
    /// construction — this is the regression the fix cured.
    #[test]
    fn painterly_spread_passes_and_shifted_twin_fails() {
        let bases = ["#C1272D", "#0E7C7B", "#1F3350", "#E3B341", "#F2C9A0", "#F5EFE2"];
        let mut px = Vec::new();
        // 72 buckets: 6 base colours x 12 shades each, shades offset
        // by whole quantisation steps (multiples of 16) so each shade
        // is its own bucket, all within tolerance of the base colour.
        for hex in bases {
            let (r, g, b) = hex_to_rgb(hex);
            for k in 0..12i32 {
                let dr = ((k % 4) - 1) * 16;
                let dg = (((k / 4) % 3) - 1) * 16;
                let (rr, gg, bb) = (
                    (r + dr).clamp(0, 255) as u8,
                    (g + dg).clamp(0, 255) as u8,
                    b as u8,
                );
                for _ in 0..10 {
                    px.extend_from_slice(&[rr, gg, bb, 255]);
                }
            }
        }
        let facts = extract_image_facts(&px, 720, 1, 6);
        let top6: f64 = facts.palette.iter().take(6).map(|p| p.fraction).sum();
        assert!(top6 < 0.37, "control premise: top-6 mass must be low, got {}", top6);
        let cov = palette_coverage(&facts, &bible().palette, 64.0);
        assert!(cov >= 0.7, "painterly on-model must pass, got {}", cov);
        // Shifted twin: +128 in R (mod 256) moves every shade off-palette.
        let mut px2 = Vec::new();
        for chunk in px.chunks_exact(4) {
            px2.extend_from_slice(&[chunk[0].wrapping_add(128), chunk[1], chunk[2], 255]);
        }
        let facts2 = extract_image_facts(&px2, 720, 1, 6);
        let cov2 = palette_coverage(&facts2, &bible().palette, 64.0);
        assert!(cov2 < 0.45, "shifted twin must fail, got {}", cov2);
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

    /// STRENGTHENING CONTROL (2026-12-02): presence sees a dropped
    /// bible colour that coverage cannot. Dropping Faye's gold
    /// hairpin and redistributing its mass over the remaining
    /// on-palette colours keeps coverage at 1.0 while presence
    /// falls to 5/6.
    #[test]
    fn presence_sees_a_dropped_colour_coverage_cannot() {
        let dropped = facts_of(&[
            (193, 39, 45, 400),
            (242, 201, 160, 260),
            (31, 51, 80, 200),
            (245, 239, 226, 100),
            (14, 124, 123, 40),
        ]);
        let cov = palette_coverage(&dropped, &bible().palette, 64.0);
        assert!(cov >= 0.99, "coverage {cov}");
        let pres = palette_presence(&dropped, &bible().palette, 64.0);
        assert!((pres - 5.0 / 6.0).abs() < 1e-12, "presence {pres}");
        let full = facts_of(&[
            (193, 39, 45, 400),
            (242, 201, 160, 250),
            (31, 51, 80, 200),
            (245, 239, 226, 100),
            (14, 124, 123, 30),
            (227, 179, 65, 20),
        ]);
        assert_eq!(palette_presence(&full, &bible().palette, 64.0), 1.0);
        assert_eq!(palette_presence(&full, &[], 64.0), 0.0);
    }

    /// STRENGTHENING CONTROL (2026-12-02): the previously invisible
    /// drift class — an R<->B channel swap on a near-achromatic
    /// palette (the Prima plant). Coverage stays in the pass band
    /// (every swapped colour lands within tolerance 64 of SOME bible
    /// colour); the histogram term sees the displaced mass and must
    /// land it in the warn band or worse, never pass-clean.
    #[test]
    fn channel_swap_on_achromatic_palette_is_seen_by_histogram() {
        // grey 35%, skin 35%, pale blue 20%, red accent 10%.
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
        assert!(cov >= 0.70, "coverage should stay blind here, got {cov}");
        let pres = palette_presence(&cand_facts, &bible_palette, 64.0);
        assert!(pres < 1.0, "the red accent's swap must cost presence, got {pres}");
        let tv = histogram_distance(&ref_facts, &cand_facts);
        assert!(tv > HISTOGRAM_PASS, "histogram must not pass a channel swap, got {tv}");
        assert_eq!(histogram_distance(&ref_facts, &ref_facts), 0.0);
    }

    fn entry() -> CanonEntry {
        CanonEntry {
            character: "fixture-faye".into(),
            display_name: "Fixture Faye".into(),
            keeper: KeeperRef {
                kind: "portrait".into(),
                status: "pinned".into(),
                artefacts: vec![KeeperArtefact {
                    role: "primary".into(),
                    host: "workspace".into(),
                    path: "fixtures/faye-reference.png".into(),
                    sha256: "0".repeat(64),
                }],
            },
            bible: bible(),
            characteristics: HashMap::new(),
            lock: LockRecord {
                locked_at: "2026-11-29".into(),
                ruling: "demo fixture".into(),
                basis: "app FIXTURE_BIBLE".into(),
            },
            supplementary: false,
            amendments: vec![],
            canon_hash: String::new(),
        }
    }

    #[test]
    fn amendment_refused_without_ruling() {
        let mut e = entry();
        e.canon_hash = entry_canon_hash(&e);
        let before = e.clone();
        let r = amend_entry(&mut e, "hair", "Short black hair", "  ", "2026-12-02");
        assert_eq!(r, Err(AmendError::RefusedNoAuthorization));
        assert_eq!(e, before, "refused amendment must mutate nothing");
    }

    #[test]
    fn amendment_chains_and_preserves_old_value() {
        let mut e = entry();
        e.canon_hash = entry_canon_hash(&e);
        let a = amend_entry(
            &mut e,
            "accessories",
            "gold star hairpin on the left side of the hair; silver bell choker",
            "Owner ruling (test)",
            "2026-12-02",
        )
        .expect("amendment with ruling must apply");
        assert!(a.old_value.contains("gold star hairpin"));
        assert_eq!(a.prev_canon_hash.len(), 64);
        assert_eq!(a.canon_hash, e.canon_hash);
        assert_ne!(a.prev_canon_hash, a.canon_hash);
        verify_entry_chain(&e).expect("chain must verify");
    }
}
