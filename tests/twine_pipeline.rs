//! Integration gates for the Twine pipeline CLI (`meister-twine`).
//!
//! Half validation, half adversarial, per estate test discipline:
//! the shipped trial title must validate clean, and every planted
//! broken-Twee control must be refused with its typed code, before
//! any compiler runs. Build-level refusal is checked too: a broken
//! source must leave no output directory behind.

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
    let dir = std::env::temp_dir().join(format!("meister-twine-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().unwrap()
}

fn lane_args() -> [&'static str; 4] {
    ["--origin-lane", "qompass", "--content-label", "sfw"]
}

fn validate(source: &Path) -> Output {
    let mut args = vec!["validate", "--source", source.to_str().unwrap()];
    args.extend(lane_args());
    run(&args)
}

fn stderr_json(out: &Output) -> serde_json::Value {
    let text = String::from_utf8_lossy(&out.stderr);
    let first = text.lines().next().unwrap_or("");
    serde_json::from_str(first).unwrap_or_else(|_| panic!("stderr is not JSON: {text}"))
}

fn broken_variant(tag: &str, transform: impl Fn(&str) -> String) -> PathBuf {
    let good = fs::read_to_string(trial_source()).unwrap();
    let dir = temp_dir(tag);
    let path = dir.join("broken.twee");
    fs::write(&path, transform(&good)).unwrap();
    path
}

// ---------- validation ----------

#[test]
fn trial_title_validates_clean() {
    let out = validate(&trial_source());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["counts"]["storyPassages"], 13);
    assert_eq!(report["story"]["title"], "The Glass Observatory");
    assert_eq!(report["story"]["format"], "SugarCube");
    assert_eq!(report["story"]["formatVersion"], "2.37.3");
}

#[test]
fn lane_gate_refuses_unclassified_and_wrong_lane() {
    let src = trial_source();
    let out = run(&[
        "validate",
        "--source",
        src.to_str().unwrap(),
        "--origin-lane",
        "qompass",
        "--content-label",
        "unclassified",
    ]);
    assert!(!out.status.success());
    assert_eq!(stderr_json(&out)["error"]["code"], "lane_unclassified");

    let out = run(&[
        "validate",
        "--source",
        src.to_str().unwrap(),
        "--origin-lane",
        "ntranch",
        "--content-label",
        "sfw",
    ]);
    assert!(!out.status.success());
    assert_eq!(stderr_json(&out)["error"]["code"], "lane_mismatch");
}

// ---------- adversarial: planted broken Twee must fail ----------

#[test]
fn duplicate_passage_is_refused() {
    let path = broken_variant("dup", |s| format!("{s}\n:: Start\nAgain.\n"));
    let out = validate(&path);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(text.contains("duplicate_passage"), "{text}");
}

#[test]
fn dangling_link_is_refused() {
    let path = broken_variant("dangle", |s| {
        s.replace("->Star Cabinet", "->Missing Cabinet")
    });
    let out = validate(&path);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(text.contains("dangling_link"), "{text}");
}

#[test]
fn unclosed_macro_is_refused() {
    let path = broken_variant("unclosed", |s| s.replace("<</if>>", ""));
    let out = validate(&path);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(text.contains("unclosed_macro"), "{text}");
}

#[test]
fn corrupt_story_data_is_refused() {
    let path = broken_variant("storydata", |s| {
        s.replace("\"format\": \"SugarCube\"", "format: SugarCube")
    });
    let out = validate(&path);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        text.contains("bad_story_data_json") || text.contains("bad_ifid"),
        "{text}"
    );
}

#[test]
fn wrong_format_pin_is_refused() {
    let path = broken_variant("pin", |s| s.replace("\"SugarCube\"", "\"Harlowe\""));
    let out = validate(&path);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(text.contains("format_pin_mismatch"), "{text}");
}

#[test]
fn build_of_broken_source_writes_nothing() {
    let path = broken_variant("buildbroken", |s| format!("{s}\n:: Start\nAgain.\n"));
    let out_dir = temp_dir("buildbroken-out").join("pkg");
    let mut args = vec![
        "build",
        "--source",
        path.to_str().unwrap(),
        "--output-dir",
        out_dir.to_str().unwrap(),
    ];
    args.extend(lane_args());
    let out = run(&args);
    assert!(!out.status.success());
    assert_eq!(stderr_json(&out)["error"]["code"], "validation_failed");
    assert!(
        !out_dir.exists(),
        "a refused build must leave no output directory"
    );
}

// ---------- bridge ----------

#[test]
fn bridge_projection_is_deterministic_and_honest() {
    let dir = temp_dir("bridge");
    let out_path = dir.join("bridge.json");
    let src = trial_source();
    let mut args = vec![
        "bridge",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_path.to_str().unwrap(),
    ];
    args.extend(lane_args());
    let out = run(&args);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bridge: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out_path).unwrap()).unwrap();
    assert_eq!(
        bridge["status"],
        "loss-aware-projection-not-runnable-ink-json"
    );
    assert_eq!(bridge["targetInterchange"], "ink-json");
    let passages = bridge["passages"].as_array().unwrap();
    assert_eq!(passages.len(), 18);
    let vars = bridge["variables"].as_array().unwrap();
    let has_key = vars.iter().find(|v| v["name"] == "hasKey").unwrap();
    assert_eq!(has_key["initialExpression"], "false");
    assert!(bridge["losses"].as_array().unwrap().len() >= 3);
    // The stateful branch survives the projection as graph edges.
    let edges = bridge["edges"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|e| e["from"] == "Brass Key" && e["to"] == "Star Cabinet")
    );
    assert!(
        edges
            .iter()
            .any(|e| e["from"] == "Star Cabinet" && e["to"] == "Cabinet Open")
    );
}
