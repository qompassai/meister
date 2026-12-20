//! Schisma proving for `meister-twine` build outputs — the twine
//! pipeline verifying its own exports in situ, through the estate's
//! `schisma` crate (schisma DESIGN §6 maker checks; tranche 2
//! embedding, following the tranche-1 reference shape of
//! `decision_scan selfcheck`).
//!
//! Registered checks (DESIGN §6):
//!
//! * `last-build-verdict` — the manifest in the output directory is
//!   a well-formed `meister-twine-build/1` record and every artefact
//!   it declares (the wrapped `index.html`, the compiled
//!   `story.html`, the bridge projection) is present with the exact
//!   size and SHA-256 the manifest claims. The probe re-derives the
//!   build's verdict from the artefacts: `"PASS"` only when the
//!   manifest and the bytes agree.
//! * `export-census-agree` — two independent enumerations of the
//!   export agree: the file list the manifest declares (its
//!   `outputs` keys, the bridge file, and `manifest.json` itself)
//!   versus a recursive on-disk enumeration of the output directory.
//!   Counts and identities must match exactly — nothing missing,
//!   nothing extra.
//! * `template-conformance` — the wrapped `index.html` is byte-for-
//!   byte the estate host shell with the manifest's story title and
//!   IFID substituted (the shape the build contract declares), and
//!   the manifest's `host.shell` field names that shell.
//!
//! §6 also names `undo-stack-bounded`; that invariant is internal
//! to an interactive editor and is not observable from this CLI's
//! artefacts, so it is deliberately not registered here.
//!
//! Proving is observe-mode in `build` (the verdict is reported
//! in-band and never changes the build's exit status); the
//! standalone `prove` verb is the gating surface and exits 0 on
//! PASS, 2 on FAIL — the tranche-1 exit semantics.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use schisma::{Check, Expect, JsonValue, Registry, Retention, Store};
use serde_json::Value;

use super::{HOST_SHELL, hash, html_escape};

/// The schisma host slug for this surface.
pub const HOST: &str = "meister-twine";

/// Recursion bound for the on-disk census.
const MAX_CENSUS_DEPTH: usize = 16;
/// Entry bound for the on-disk census.
const MAX_CENSUS_ENTRIES: usize = 4096;

/// One proving run's outcome: the schisma evaluation plus the
/// bookkeeping the CLI reports in-band.
pub struct ProveReport {
    /// The evaluated checks, in registration order.
    pub evaluation: schisma::Evaluation,
    /// Wall time of the whole proving run, milliseconds.
    pub duration_ms: u128,
    /// The data directory the verdict record was written under.
    pub data_dir: PathBuf,
    /// Path of the JSON verdict record (`schisma/verdict/1`).
    pub verdict_record: PathBuf,
}

impl ProveReport {
    /// The in-band JSON block (`proving`) carried by `build` and
    /// `prove` output: verdict string, per-check outcomes, and the
    /// proving duration.
    pub fn json(&self) -> Value {
        let (pass, fail, error) = self.evaluation.counts();
        let checks: Vec<Value> = self
            .evaluation
            .results
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.id,
                    "description": r.description,
                    "outcome": r.outcome.as_str(),
                    "expected": r.expected,
                    "observed": r.observed.as_ref().map(|v| {
                        serde_json::from_str(&v.to_json()).unwrap_or(Value::Null)
                    }),
                    "note": r.note,
                })
            })
            .collect();
        let out_of_family: Vec<Value> = self
            .evaluation
            .out_of_family()
            .map(|r| serde_json::json!(r.id))
            .collect();
        serde_json::json!({
            "verdict": self.evaluation.verdict(),
            "durationMs": self.duration_ms,
            "counts": {"pass": pass, "fail": fail, "error": error},
            "checks": checks,
            "outOfFamily": out_of_family,
            "dataDir": self.data_dir.display().to_string(),
            "verdictRecord": self.verdict_record.display().to_string(),
        })
    }
}

/// The default schisma data directory for this host (XDG).
///
/// # Errors
/// A message when neither `XDG_DATA_HOME` (absolute) nor `HOME`
/// yields a base directory.
pub fn default_data_dir() -> Result<PathBuf, String> {
    schisma::xdg_data_dir(HOST).map_err(|e| e.to_string())
}

/// Whether in-build proving is enabled: `MEISTER_TWINE_PROVE=0`
/// is the kill switch (overhead measurement); anything else,
/// including unset, proves.
pub fn proving_enabled() -> bool {
    std::env::var("MEISTER_TWINE_PROVE")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// Prove one build output directory: register the §6 checks over
/// the output and its manifest, evaluate them, write the verdict
/// record and probe-log events under `data_dir`.
///
/// # Errors
/// A message when the store cannot be opened or written, or the
/// registry cannot be built. A broken output is NOT an error here:
/// it evaluates to a FAIL verdict inside the returned report.
pub fn prove_output(out_dir: &Path, data_dir: &Path) -> Result<ProveReport, String> {
    let started = Instant::now();
    let mut store = Store::open(data_dir, Retention::default()).map_err(|e| e.to_string())?;
    store
        .record(
            HOST,
            "prove-start",
            JsonValue::object(vec![(
                "output-dir",
                JsonValue::from(out_dir.display().to_string()),
            )]),
        )
        .map_err(|e| e.to_string())?;

    let registry = build_registry(out_dir)?;
    let evaluation = registry.evaluate();
    let (pass, fail, error) = evaluation.counts();
    store
        .record(
            HOST,
            "verdict",
            JsonValue::object(vec![
                ("verdict", JsonValue::from(evaluation.verdict())),
                ("pass", JsonValue::from(pass as u64)),
                ("fail", JsonValue::from(fail as u64)),
                ("error", JsonValue::from(error as u64)),
            ]),
        )
        .map_err(|e| e.to_string())?;
    let (json_path, _md_path) = store
        .write_verdict(&evaluation)
        .map_err(|e| e.to_string())?;
    Ok(ProveReport {
        evaluation,
        duration_ms: started.elapsed().as_millis(),
        data_dir: data_dir.to_path_buf(),
        verdict_record: json_path,
    })
}

fn build_registry(out_dir: &Path) -> Result<Registry, String> {
    let mut registry = Registry::new(HOST).map_err(|e| e.to_string())?;

    let dir = out_dir.to_path_buf();
    registry
        .register(
            Check::new(
                "last-build-verdict",
                "the manifest is a meister-twine-build/1 record and every artefact it declares matches its recorded size and SHA-256 on disk",
                Expect::Equals(JsonValue::from("PASS")),
                move || build_verdict_probe(&dir),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let dir = out_dir.to_path_buf();
    registry
        .register(
            Check::new(
                "export-census-agree",
                "the manifest's declared file list and an independent recursive enumeration of the output directory agree in count and identity",
                Expect::IsTrue,
                move || census_probe(&dir),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let dir = out_dir.to_path_buf();
    registry
        .register(
            Check::new(
                "template-conformance",
                "index.html is the estate host shell with the manifest's title and IFID substituted, as the build contract declares",
                Expect::IsTrue,
                move || template_probe(&dir),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    Ok(registry)
}

/// Load and parse the output's manifest. Any failure is the probe's
/// ERROR: the instrument could not observe, which fails the run.
fn load_manifest(out_dir: &Path) -> schisma::Result<Value> {
    let path = out_dir.join("manifest.json");
    let text = fs::read_to_string(&path).map_err(schisma::Error::from)?;
    serde_json::from_str(&text)
        .map_err(|e| schisma::Error::Invalid(format!("manifest.json is not valid JSON: {e}")))
}

/// The file list the manifest declares: its `outputs` keys, the
/// bridge file it names, and `manifest.json` itself.
fn declared_files(manifest: &Value) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    if let Some(outputs) = manifest["outputs"].as_object() {
        for name in outputs.keys() {
            files.insert(name.clone());
        }
    }
    if let Some(bridge_file) = manifest["bridge"]["file"].as_str() {
        files.insert(bridge_file.to_string());
    }
    files.insert("manifest.json".to_string());
    files
}

/// The declared artefacts whose bytes the manifest pins by hash:
/// (file name, declared sha256, declared bytes).
fn declared_artefacts(manifest: &Value) -> Vec<(String, String, u64)> {
    let mut out = Vec::new();
    if let Some(outputs) = manifest["outputs"].as_object() {
        for (name, entry) in outputs {
            if let (Some(sha), Some(bytes)) = (entry["sha256"].as_str(), entry["bytes"].as_u64()) {
                out.push((name.clone(), sha.to_string(), bytes));
            }
        }
    }
    if let (Some(file), Some(sha)) = (
        manifest["bridge"]["file"].as_str(),
        manifest["bridge"]["sha256"].as_str(),
    ) {
        out.push((file.to_string(), sha.to_string(), 0));
    }
    out
}

/// Independent recursive enumeration of the output directory:
/// relative paths with `/` separators, sorted by the set.
fn enumerate_disk(out_dir: &Path) -> schisma::Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(out_dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_CENSUS_DEPTH {
            return Err(schisma::Error::Limit(format!(
                "census depth exceeds {MAX_CENSUS_DEPTH} at {}",
                dir.display()
            )));
        }
        let entries = fs::read_dir(&dir).map_err(schisma::Error::from)?;
        for entry in entries {
            let entry = entry.map_err(schisma::Error::from)?;
            if files.len() >= MAX_CENSUS_ENTRIES {
                return Err(schisma::Error::Limit(format!(
                    "census exceeds {MAX_CENSUS_ENTRIES} files"
                )));
            }
            let path = entry.path();
            let file_type = entry.file_type().map_err(schisma::Error::from)?;
            if file_type.is_dir() {
                stack.push((path, depth + 1));
            } else if file_type.is_file() {
                let rel = path
                    .strip_prefix(out_dir)
                    .map_err(|_| {
                        schisma::Error::Invalid(format!(
                            "census path {} escapes the output directory",
                            path.display()
                        ))
                    })?
                    .to_string_lossy()
                    .replace('\\', "/");
                files.insert(rel);
            }
        }
    }
    Ok(files)
}

fn build_verdict_probe(out_dir: &Path) -> schisma::Result<JsonValue> {
    let manifest = load_manifest(out_dir)?;
    let mut problems: Vec<String> = Vec::new();
    if manifest["format"].as_str() != Some("meister-twine-build/1") {
        problems.push(format!(
            "manifest format is {:?}, not meister-twine-build/1",
            manifest["format"]
        ));
    }
    if manifest["origin_lane"].as_str() != Some("qompass")
        || manifest["content_label"].as_str() != Some("sfw")
    {
        problems.push("manifest lane fields are not qompass/sfw".to_string());
    }
    let artefacts = declared_artefacts(&manifest);
    if artefacts.is_empty() {
        problems.push("manifest declares no hashed artefacts".to_string());
    }
    for (name, want_sha, want_bytes) in &artefacts {
        match fs::read(out_dir.join(name)) {
            Ok(bytes) => {
                if *want_bytes != 0 && bytes.len() as u64 != *want_bytes {
                    problems.push(format!(
                        "{name}: {} bytes on disk, manifest declares {want_bytes}",
                        bytes.len()
                    ));
                }
                let got_sha = hash::sha256_hex(&bytes);
                if got_sha != *want_sha {
                    problems.push(format!("{name}: sha256 {got_sha} != manifest {want_sha}"));
                }
            }
            Err(e) => problems.push(format!("{name}: unreadable: {e}")),
        }
    }
    if problems.is_empty() {
        Ok(JsonValue::from("PASS"))
    } else {
        Ok(JsonValue::from(format!("FAIL: {}", problems.join("; "))))
    }
}

fn census_probe(out_dir: &Path) -> schisma::Result<JsonValue> {
    let manifest = load_manifest(out_dir)?;
    let declared = declared_files(&manifest);
    let on_disk = enumerate_disk(out_dir)?;
    Ok(JsonValue::Bool(declared == on_disk))
}

fn template_probe(out_dir: &Path) -> schisma::Result<JsonValue> {
    let manifest = load_manifest(out_dir)?;
    let shell_named = manifest["host"]["shell"]
        .as_str()
        .map(|s| s.contains("estate twine host shell"))
        .unwrap_or(false);
    let (Some(title), Some(ifid)) = (
        manifest["story"]["title"].as_str(),
        manifest["story"]["ifid"].as_str(),
    ) else {
        return Ok(JsonValue::Bool(false));
    };
    let expected = HOST_SHELL
        .replace("{{TITLE}}", &html_escape(title))
        .replace("{{IFID}}", ifid)
        .replace("{{STORY_FILE}}", "story.html");
    let actual = fs::read(out_dir.join("index.html")).map_err(schisma::Error::from)?;
    Ok(JsonValue::Bool(
        shell_named && actual == expected.as_bytes(),
    ))
}
