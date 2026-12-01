//! Integration gates for the render-chunk contract CLI
//! (`meister-render`).
//!
//! Half validation, half adversarial, per estate test discipline:
//! a task must split, render chunk by chunk, fail as data, and
//! re-dispatch without touching completed work — and every
//! planted defect (a tampered freeze hash, a broken tiling, a
//! wrong-lane invocation, a second dispatch of a finished chunk)
//! must be refused with its typed code.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_meister-render")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("meister-render-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().unwrap()
}

fn stdout_json(output: &Output) -> Value {
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {text}"))
}

fn sha256_of(path: &Path) -> String {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("sha256sum is available on estate machines");
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

fn lane_args() -> [&'static str; 4] {
    ["--origin-lane", "qompass", "--content-label", "sfw"]
}

/// Write the fake render lane: a shell executor that writes one
/// deterministic file per frame in its range, and fails once for
/// a chunk when a `fail-<start>` sentinel exists in the work dir
/// (the sentinel is consumed, modelling a transient lane failure).
fn write_executor(dir: &Path) -> PathBuf {
    let script = dir.join("fake-render.sh");
    let body = format!(
        "#!/bin/sh\n\
         start=\"$1\"; end=\"$2\"; out=\"$3\"\n\
         if [ -f \"{dir}/fail-$start\" ]; then\n\
         \x20 rm \"{dir}/fail-$start\"\n\
         \x20 echo \"planted lane failure\" >&2\n\
         \x20 exit 3\n\
         fi\n\
         n=\"$start\"\n\
         while [ \"$n\" -lt \"$end\" ]; do\n\
         \x20 printf 'frame %s\\n' \"$n\" > \"$out/frame-$(printf '%04d' \"$n\").ppm\"\n\
         \x20 n=$((n+1))\n\
         done\n",
        dir = dir.display()
    );
    fs::write(&script, body).unwrap();
    script
}

/// Write a frozen artefact plus its task document; return the
/// task path. The artefact's freeze hash is its real SHA-256.
fn write_task(dir: &Path, script: &Path, freeze_hash: &str) -> PathBuf {
    fs::write(dir.join("clip.bin"), b"frozen clip fixture bytes\n").unwrap();
    let task = json!({
        "format": "meister-render-task/1",
        "task_id": "trial",
        "artefact": {
            "kind": "frozen-clip",
            "path": "clip.bin",
            "freeze_hash": freeze_hash,
        },
        "range": { "start": 0, "end": 12 },
        "seed": 7,
        "output": { "dir": "frames", "pattern": "frame-{frame:04}.ppm" },
        "chunk_frames": 4,
        "executor": ["sh", script.to_str().unwrap(), "{start}", "{end}", "{out_dir}", "{artefact}"],
        "origin_lane": "qompass",
        "content_label": "sfw",
        "evidence": "integration test fixture",
    });
    let path = dir.join("task.json");
    fs::write(&path, serde_json::to_string_pretty(&task).unwrap()).unwrap();
    path
}

fn enqueue(dir: &Path, task: &Path) -> Output {
    let queue = dir.join("queue.json");
    let mut args = vec![
        "enqueue",
        "--queue",
        queue.to_str().unwrap(),
        "--task",
        task.to_str().unwrap(),
    ];
    args.extend(lane_args());
    run(&args)
}

fn dispatch(dir: &Path, chunk: &str) -> Output {
    let queue = dir.join("queue.json");
    let mut args = vec![
        "dispatch",
        "--queue",
        queue.to_str().unwrap(),
        "--chunk",
        chunk,
    ];
    args.extend(lane_args());
    run(&args)
}

fn task_status(dir: &Path) -> Value {
    let queue = dir.join("queue.json");
    let out = run(&[
        "status",
        "--queue",
        queue.to_str().unwrap(),
        "--task",
        "trial",
    ]);
    assert!(out.status.success());
    stdout_json(&out)
}

fn chunk_of(status: &Value, chunk_id: &str) -> Value {
    status["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["chunk_id"] == chunk_id)
        .unwrap_or_else(|| panic!("chunk {chunk_id} missing from status"))
        .clone()
}

#[test]
fn chunked_render_fails_as_data_and_redispatch_preserves_completed_work() {
    let dir = temp_dir("flow");
    let script = write_executor(&dir);
    let artefact = dir.join("clip.bin");
    fs::write(&artefact, b"frozen clip fixture bytes\n").unwrap();
    let task = write_task(&dir, &script, &sha256_of(&artefact));

    let out = enqueue(&dir, &task);
    assert!(
        out.status.success(),
        "enqueue: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let body = stdout_json(&out);
    assert_eq!(body["chunks"], json!(["trial#0", "trial#1", "trial#2"]));

    // Chunk 0 renders clean.
    let out = dispatch(&dir, "trial#0");
    assert!(
        out.status.success(),
        "dispatch #0: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let snapshot = task_status(&dir);
    let chunk0_before = chunk_of(&snapshot, "trial#0");
    assert_eq!(chunk0_before["status"], "done");

    // Chunk 1 is planted to fail once: the failure lands as data.
    fs::write(dir.join("fail-4"), b"").unwrap();
    let out = dispatch(&dir, "trial#1");
    assert_eq!(out.status.code(), Some(1));
    let body = stdout_json(&out);
    assert_eq!(body["ok"], false);
    assert_eq!(body["code"], "executor_exit");
    let failed = chunk_of(&task_status(&dir), "trial#1");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], "executor_exit");
    assert!(
        failed["failure"]["reason"]
            .as_str()
            .unwrap()
            .contains("planted lane failure")
    );

    // Re-dispatch returns it to queued; dispatch then succeeds
    // (the sentinel was consumed by the failed attempt).
    let queue = dir.join("queue.json");
    let mut args = vec![
        "redispatch",
        "--queue",
        queue.to_str().unwrap(),
        "--chunk",
        "trial#1",
    ];
    args.extend(lane_args());
    let out = run(&args);
    assert!(out.status.success());
    let out = dispatch(&dir, "trial#1");
    assert!(
        out.status.success(),
        "re-dispatch #1: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    // Chunk 2 renders; then the census verifies everything.
    let out = dispatch(&dir, "trial#2");
    assert!(out.status.success());
    let out = run(&["verify", "--queue", queue.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "verify: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let body = stdout_json(&out);
    assert_eq!(body["tasks"][0]["tiling_ok"], true);
    assert_eq!(body["tasks"][0]["artefact_hash_ok"], true);
    assert_eq!(body["tasks"][0]["frames_checked"], 12);

    // The invariance guarantee: the completed chunk's recorded
    // result is byte-identical to its pre-failure snapshot — the
    // failure and re-dispatch of chunk 1 touched nothing already
    // done (chunk 0's whole record compares equal, attempts and
    // all), and chunk 1 needed exactly two attempts.
    let after = task_status(&dir);
    assert_eq!(chunk_of(&after, "trial#0"), chunk0_before);
    assert_eq!(chunk_of(&after, "trial#1")["attempts"], 2);

    // And the frames on disk are the fake lane's deterministic set.
    for frame in 0..12 {
        let file = dir.join(format!("frames/frame-{frame:04}.ppm"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("frame {frame}\n")
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tampered_freeze_hash_is_refused_before_any_state() {
    let dir = temp_dir("tamper");
    let script = write_executor(&dir);
    let task = write_task(&dir, &script, &"0".repeat(64));
    let out = enqueue(&dir, &task);
    assert_eq!(out.status.code(), Some(2));
    let body = stdout_json(&out);
    assert_eq!(body["code"], "render_freeze_hash_mismatch");
    // No queue state was created by the refused enqueue.
    assert!(!dir.join("queue.json").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lane_refusal_precedes_everything() {
    let dir = temp_dir("lane");
    let script = write_executor(&dir);
    let artefact = dir.join("clip.bin");
    fs::write(&artefact, b"frozen clip fixture bytes\n").unwrap();
    let task = write_task(&dir, &script, &sha256_of(&artefact));
    let queue = dir.join("queue.json");

    let out = run(&[
        "enqueue",
        "--queue",
        queue.to_str().unwrap(),
        "--task",
        task.to_str().unwrap(),
        "--origin-lane",
        "qompass",
        "--content-label",
        "nsfw",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout_json(&out)["code"], "lane_mismatch");

    let out = run(&[
        "enqueue",
        "--queue",
        queue.to_str().unwrap(),
        "--task",
        task.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout_json(&out)["code"], "lane_unclassified");
    assert!(!queue.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_of_a_done_chunk_is_refused() {
    let dir = temp_dir("done");
    let script = write_executor(&dir);
    let artefact = dir.join("clip.bin");
    fs::write(&artefact, b"frozen clip fixture bytes\n").unwrap();
    let task = write_task(&dir, &script, &sha256_of(&artefact));
    assert!(enqueue(&dir, &task).status.success());
    assert!(dispatch(&dir, "trial#0").status.success());
    let out = dispatch(&dir, "trial#0");
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout_json(&out)["code"], "render_chunk_state");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn verify_catches_a_broken_tiling() {
    let dir = temp_dir("tiling");
    let script = write_executor(&dir);
    let artefact = dir.join("clip.bin");
    fs::write(&artefact, b"frozen clip fixture bytes\n").unwrap();
    let task = write_task(&dir, &script, &sha256_of(&artefact));
    assert!(enqueue(&dir, &task).status.success());

    // Hand-corrupt the queue: chunk 1 now overlaps chunk 0.
    let queue_path = dir.join("queue.json");
    let mut queue: Value = serde_json::from_str(&fs::read_to_string(&queue_path).unwrap()).unwrap();
    queue["chunks"][1]["range"]["start"] = json!(2);
    fs::write(&queue_path, serde_json::to_string_pretty(&queue).unwrap()).unwrap();

    let out = run(&["verify", "--queue", queue_path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let body = stdout_json(&out);
    assert_eq!(body["ok"], false);
    assert_eq!(body["tasks"][0]["tiling_ok"], false);
    let _ = fs::remove_dir_all(&dir);
}
