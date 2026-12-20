//! Schisma proving gates for the Twine pipeline CLI (`meister-twine
//! prove` and the in-build `proving` block), tranche 2.
//!
//! Half validation, half adversarial, per estate test discipline: a
//! real build of the trial title proves PASS in-band and writes a
//! verdict record, the `prove` verb re-verifies it with exit 0, and
//! the falsifier arms — a deleted export file, a corrupted manifest
//! — must FAIL by name. The broken-source build refusal is
//! re-checked here as the regression arm.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_meister-twine")
}

fn trial_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/twine/glass-observatory/story.twee")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("meister-twine-prove-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn lane_args() -> [&'static str; 4] {
    ["--origin-lane", "qompass", "--content-label", "sfw"]
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().unwrap()
}

fn run_env(args: &[&str], key: &str, value: &str) -> Output {
    Command::new(bin())
        .args(args)
        .env(key, value)
        .output()
        .unwrap()
}

/// Build the trial title into `out_dir`, proving into `data_dir`;
/// returns the parsed build JSON.
fn build_trial(out_dir: &Path, data_dir: &Path) -> serde_json::Value {
    let src = trial_source();
    let mut args = vec![
        "build",
        "--source",
        src.to_str().unwrap(),
        "--output-dir",
        out_dir.to_str().unwrap(),
        "--data-dir",
        data_dir.to_str().unwrap(),
    ];
    args.extend(lane_args());
    let out = run(&args);
    assert!(
        out.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn prove(out_dir: &Path, data_dir: &Path) -> Output {
    let mut args = vec![
        "prove",
        "--out",
        out_dir.to_str().unwrap(),
        "--data-dir",
        data_dir.to_str().unwrap(),
    ];
    args.extend(lane_args());
    run(&args)
}

fn copy_output(src: &Path, dst: &Path, skip: Option<&str>) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_string();
        if skip == Some(name.as_str()) {
            continue;
        }
        fs::copy(entry.path(), dst.join(&name)).unwrap();
    }
}

// ---------- validation ----------

#[test]
fn build_reports_proving_pass_and_writes_verdict_record() {
    let root = temp_dir("buildpass");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    let report = build_trial(&out_dir, &data_dir);
    assert_eq!(report["ok"], true);
    let proving = &report["proving"];
    assert_eq!(proving["verdict"], "PASS", "proving block: {proving}");
    assert!(proving["durationMs"].is_number());
    let checks = proving["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 3);
    for id in [
        "last-build-verdict",
        "export-census-agree",
        "template-conformance",
    ] {
        let check = checks.iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(check["outcome"], "PASS", "check {id}: {check}");
    }
    // The verdict record and the probe log landed in the data dir.
    let verdicts = data_dir.join("verdicts");
    let records: Vec<_> = fs::read_dir(&verdicts)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .collect();
    assert_eq!(records.len(), 1, "verdicts dir: {:?}", verdicts);
    let record_text = fs::read_to_string(records[0].path()).unwrap();
    assert!(
        record_text.contains("\"schisma/verdict/1\""),
        "{record_text}"
    );
    assert!(record_text.contains("\"meister-twine\""), "{record_text}");
    assert!(data_dir.join("events.jsonl").exists());
}

#[test]
fn prove_verb_passes_on_fresh_build() {
    let root = temp_dir("verbpass");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    build_trial(&out_dir, &data_dir);
    let out = prove(&out_dir, &data_dir);
    assert!(
        out.status.success(),
        "prove failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["proving"]["verdict"], "PASS");
}

#[test]
fn kill_switch_skips_in_build_proving() {
    let root = temp_dir("killswitch");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    let src = trial_source();
    let mut args = vec![
        "build",
        "--source",
        src.to_str().unwrap(),
        "--output-dir",
        out_dir.to_str().unwrap(),
        "--data-dir",
        data_dir.to_str().unwrap(),
    ];
    args.extend(lane_args());
    let out = run_env(&args, "MEISTER_TWINE_PROVE", "0");
    assert!(out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["proving"]["verdict"], "SKIPPED");
    assert!(!data_dir.join("verdicts").exists());
}

// ---------- adversarial ----------

#[test]
fn prove_fails_naming_census_when_a_file_is_deleted() {
    let root = temp_dir("deleted");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    build_trial(&out_dir, &data_dir);
    let broken = root.join("pkg-minus-one");
    copy_output(&out_dir, &broken, Some("story.html"));
    let out = prove(&broken, &data_dir);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let report: serde_json::Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|_| panic!("stderr is not JSON: {text}"));
    assert_eq!(report["ok"], false);
    assert_eq!(report["proving"]["verdict"], "FAIL");
    let out_of_family = report["proving"]["outOfFamily"].as_array().unwrap();
    assert!(
        out_of_family.iter().any(|v| v == "export-census-agree"),
        "outOfFamily: {out_of_family:?}"
    );
}

#[test]
fn prove_fails_on_corrupt_manifest() {
    let root = temp_dir("corrupt");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    build_trial(&out_dir, &data_dir);
    let broken = root.join("pkg-corrupt");
    copy_output(&out_dir, &broken, None);
    fs::write(broken.join("manifest.json"), "{not json").unwrap();
    let out = prove(&broken, &data_dir);
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let report: serde_json::Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|_| panic!("stderr is not JSON: {text}"));
    assert_eq!(report["proving"]["verdict"], "FAIL");
}

#[test]
fn prove_fails_on_tampered_story_bytes() {
    let root = temp_dir("tampered");
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    build_trial(&out_dir, &data_dir);
    let broken = root.join("pkg-tampered");
    copy_output(&out_dir, &broken, None);
    fs::write(broken.join("story.html"), "<html>tampered</html>").unwrap();
    let out = prove(&broken, &data_dir);
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let report: serde_json::Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|_| panic!("stderr is not JSON: {text}"));
    let out_of_family = report["proving"]["outOfFamily"].as_array().unwrap();
    assert!(
        out_of_family.iter().any(|v| v == "last-build-verdict"),
        "outOfFamily: {out_of_family:?}"
    );
}

// ---------- regression ----------

#[test]
fn broken_source_still_refused_by_build() {
    let root = temp_dir("broken-src");
    let good = fs::read_to_string(trial_source()).unwrap();
    let broken_src = root.join("broken.twee");
    fs::write(&broken_src, format!("{good}\n:: Start\nAgain.\n")).unwrap();
    let out_dir = root.join("pkg");
    let data_dir = root.join("data");
    let mut args = vec![
        "build",
        "--source",
        broken_src.to_str().unwrap(),
        "--output-dir",
        out_dir.to_str().unwrap(),
        "--data-dir",
        data_dir.to_str().unwrap(),
    ];
    args.extend(lane_args());
    let out = run(&args);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(text.contains("validation_failed"), "{text}");
    assert!(
        !out_dir.exists(),
        "a refused build must leave no output directory"
    );
}
