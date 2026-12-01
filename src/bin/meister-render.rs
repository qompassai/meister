//! meister-render — the operator CLI for the render-chunk stage
//! contract (see `render`; OpenToonz walk Item 12, Owner-ruled
//! 2026-12-01).
//!
//! This is a pipeline CLI, not an MCP tool: the render queue is a
//! stage contract first, and this CLI is both of its surfaces —
//! the code surface (every command takes exact arguments and
//! answers with one JSON document on stdout, so any driver or
//! model can operate the queue to full precision) and the hand
//! surface (an operator reads chunk status and re-issues a failed
//! chunk with these same commands, never by editing state files).
//!
//! Commands:
//!
//! * `enqueue --queue Q --task TASK.json` — verify the task's
//!   artefact against its freeze hash, then split it into chunks
//!   in the queue. A hash mismatch refuses before any state
//!   changes.
//! * `status --queue Q [--task ID]` — print the queue state (or
//!   one task with its chunks and summary) as JSON. Read-only.
//! * `dispatch --queue Q --chunk ID [--budget-secs N]` — execute
//!   one queued chunk as a named, guarded job: freeze re-verified,
//!   the chunk's executor argv run under a per-chunk wall budget,
//!   its frames hashed into the chunk result. Job-guard discipline
//!   (local-job-guards): the job writes a STATUS.md with the
//!   standard vocabulary and exactly one terminal line; success is
//!   the recorded result's presence, not the runner's exit code;
//!   a failure is recorded as data on the chunk and never retried
//!   in place.
//! * `redispatch --queue Q --chunk ID` — return one failed chunk
//!   to `queued`. Completed chunks are untouched by construction.
//! * `verify --queue Q [--task ID]` — the operator census: every
//!   task's artefact hash, chunk tiling, and recorded results
//!   re-checked against the files on disk.
//!
//! Lane law: every mutating command (`enqueue`, `dispatch`,
//! `redispatch`) requires an explicit `--origin-lane qompass` and
//! `--content-label sfw`; anything else is refused before any
//! file is read or written. Read-only commands (`status`,
//! `verify`) read Meister's own state and need no lane flags.
//!
//! Exit codes: 0 success; 1 the operation ran and failed (a chunk
//! dispatch failure, a verify census failure); 2 a refusal (lane,
//! contract, or usage) — the refusal's typed code is in the JSON.

#![forbid(unsafe_code)]

#[path = "../hash.rs"]
mod hash;
// The bin decides lane law through the server's own gate
// (`check_fields` + the code/lane constants); the envelope
// helpers in `lane` serve the MCP server and are unused here.
#[allow(dead_code)]
#[path = "../lane.rs"]
mod lane;
#[path = "../render.rs"]
mod render;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use render::{Chunk, ChunkFailure, ChunkStatus, FrameResult, Queue, RenderError, RenderTask};
use serde_json::{Value, json};

/// Default per-chunk wall budget for one dispatch (job-guards:
/// a per-unit budget stated up front, exhaustion fails the unit,
/// never retries it in place).
const DEFAULT_BUDGET_SECS: u64 = 1200;
/// How much of a failed executor's stderr is kept in the failure
/// reason recorded on the chunk.
const STDERR_TAIL_CHARS: usize = 500;

/// A CLI-level refusal or failure, printed as one JSON document.
struct CliError {
    code: String,
    reason: String,
    exit: u8,
}

impl CliError {
    fn refusal(code: impl Into<String>, reason: impl Into<String>) -> Self {
        CliError {
            code: code.into(),
            reason: reason.into(),
            exit: 2,
        }
    }
    fn failure(code: impl Into<String>, reason: impl Into<String>) -> Self {
        CliError {
            code: code.into(),
            reason: reason.into(),
            exit: 1,
        }
    }
}

impl From<RenderError> for CliError {
    fn from(e: RenderError) -> Self {
        CliError::refusal(e.code.to_string(), e.reason)
    }
}

type CliResult<T> = Result<T, CliError>;

/// Minimal flag parser in the `meister-twine` CLI's shape. The
/// command word is split off before parsing; everything after it
/// is `--flag value` pairs (a flag with no value reads `true`).
struct Args {
    map: BTreeMap<String, Vec<String>>,
}

impl Args {
    fn parse(argv: &[String]) -> Args {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut i = 0;
        while i < argv.len() {
            let arg = &argv[i];
            if let Some(name) = arg.strip_prefix("--") {
                let value = if i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                    i += 1;
                    argv[i].clone()
                } else {
                    "true".to_string()
                };
                map.entry(name.to_string()).or_default().push(value);
            }
            i += 1;
        }
        Args { map }
    }

    fn need(&self, name: &str) -> CliResult<&str> {
        self.map
            .get(name)
            .and_then(|v| v.first())
            .map(|s| s.as_str())
            .ok_or_else(|| CliError::refusal("usage", format!("missing required --{name}")))
    }

    fn opt(&self, name: &str) -> Option<&str> {
        self.map
            .get(name)
            .and_then(|v| v.first())
            .map(|s| s.as_str())
    }
}

/// The lane gate for mutating commands: the operator states the
/// lane explicitly, and the server's own gate (`lane::check_fields`)
/// decides — before any file is touched. The invocation itself is
/// the evidence: a mutating command is an operator act, stated.
fn lane_gate(args: &Args) -> CliResult<()> {
    match lane::check_fields(
        args.opt("origin-lane"),
        args.opt("content-label"),
        Some("meister-render operator invocation"),
    ) {
        lane::GateOutcome::Allow => Ok(()),
        lane::GateOutcome::Refuse { code, reason } => Err(CliError::refusal(code, reason)),
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
}

/// Current UTC time in the STATUS.md line format the job-guards
/// vocabulary uses: `[YYYY-MM-DD HH:MM:SS UTC]`.
fn status_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let day_secs = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm), proleptic
    // Gregorian; bounded and exact for any realistic clock.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "[{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC]",
        year,
        month,
        day,
        day_secs / 3600,
        (day_secs % 3600) / 60,
        day_secs % 60
    )
}

/// Append one line to a job's STATUS.md (job-guards format).
fn status_line(job_dir: &Path, text: &str) {
    let _ = fs::create_dir_all(job_dir);
    let path = job_dir.join("STATUS.md");
    let line = format!("{} {}\n", status_stamp(), text);
    let mut existing = fs::read_to_string(&path).unwrap_or_default();
    existing.push_str(&line);
    let _ = fs::write(&path, existing);
}

fn queue_dir(queue_path: &Path) -> PathBuf {
    queue_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn cmd_enqueue(args: &Args) -> CliResult<Value> {
    lane_gate(args)?;
    let queue_path = PathBuf::from(args.need("queue")?);
    let task_path = PathBuf::from(args.need("task")?);
    let text = fs::read_to_string(&task_path).map_err(|e| {
        CliError::refusal(
            "usage",
            format!("cannot read task {}: {e}", task_path.display()),
        )
    })?;
    let task: RenderTask = serde_json::from_str(&text).map_err(|e| {
        CliError::refusal(
            render::CODE_TASK_INVALID,
            format!("cannot parse task document: {e}"),
        )
    })?;
    render::validate_task(&task)?;
    let base = queue_dir(&queue_path);
    // Freeze gate: verify before the queue is even loaded, so a
    // tampered artefact leaves no trace in any state.
    render::verify_artefact(&task, &base)?;
    let mut queue = Queue::load(&queue_path)?;
    let ids = render::enqueue(&mut queue, task)?;
    queue.save(&queue_path)?;
    Ok(json!({ "ok": true, "command": "enqueue", "chunks": ids }))
}

fn cmd_status(args: &Args) -> CliResult<Value> {
    let queue_path = PathBuf::from(args.need("queue")?);
    let queue = Queue::load(&queue_path)?;
    if let Some(task_id) = args.opt("task") {
        let task = queue.task(task_id).ok_or_else(|| {
            CliError::refusal(
                render::CODE_TASK_NOT_FOUND,
                format!("no task {task_id:?} in this queue"),
            )
        })?;
        let summary = render::task_summary(&queue, task_id)?;
        let chunks: Vec<&Chunk> = queue.chunks_of(task_id);
        Ok(json!({
            "ok": true, "command": "status",
            "task": task, "summary": summary, "chunks": chunks,
        }))
    } else {
        Ok(json!({ "ok": true, "command": "status", "queue": queue }))
    }
}

fn cmd_redispatch(args: &Args) -> CliResult<Value> {
    lane_gate(args)?;
    let queue_path = PathBuf::from(args.need("queue")?);
    let chunk_id = args.need("chunk")?;
    let mut queue = Queue::load(&queue_path)?;
    let chunk = render::redispatch(&mut queue, chunk_id)?;
    queue.save(&queue_path)?;
    Ok(json!({ "ok": true, "command": "redispatch", "chunk": chunk }))
}

/// Run one chunk's executor under its wall budget. Returns the
/// process outcome as data: exit description plus the stderr tail.
/// The executor's stderr goes to a file in the job dir, never a
/// pipe: a renderer that logs more than a pipe buffer would
/// otherwise block on its own output and hang the dispatch.
fn run_executor(argv: &[String], budget: Duration, stderr_path: &Path) -> Result<(), ChunkFailure> {
    let (program, rest) = argv.split_first().expect("executor argv is non-empty");
    let stderr_file = fs::File::create(stderr_path).map_err(|e| ChunkFailure {
        code: "executor_spawn".to_string(),
        reason: format!("cannot open executor log {}: {e}", stderr_path.display()),
    })?;
    let mut child = Command::new(program)
        .args(rest)
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .map_err(|e| ChunkFailure {
            code: "executor_spawn".to_string(),
            reason: format!("cannot start executor {program:?}: {e}"),
        })?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let stderr = fs::read_to_string(stderr_path).unwrap_or_default();
                let tail: String = stderr
                    .chars()
                    .rev()
                    .take(STDERR_TAIL_CHARS)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                return Err(ChunkFailure {
                    code: "executor_exit".to_string(),
                    reason: format!("executor exited {status}; stderr tail: {}", tail.trim()),
                });
            }
            Ok(None) => {
                if started.elapsed() > budget {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ChunkFailure {
                        code: "executor_budget".to_string(),
                        reason: format!(
                            "executor exceeded its {}s per-chunk budget and was killed",
                            budget.as_secs()
                        ),
                    });
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(ChunkFailure {
                    code: "executor_spawn".to_string(),
                    reason: format!("cannot wait on executor: {e}"),
                });
            }
        }
    }
}

fn cmd_dispatch(args: &Args) -> CliResult<Value> {
    lane_gate(args)?;
    let queue_path = PathBuf::from(args.need("queue")?);
    let chunk_id = args.need("chunk")?.to_string();
    let budget_secs: u64 = args
        .opt("budget-secs")
        .map(|s| s.parse().unwrap_or(DEFAULT_BUDGET_SECS))
        .unwrap_or(DEFAULT_BUDGET_SECS);
    let base = queue_dir(&queue_path);
    let mut queue = Queue::load(&queue_path)?;
    let chunk = queue.chunk(&chunk_id).cloned().ok_or_else(|| {
        CliError::refusal(
            render::CODE_CHUNK_NOT_FOUND,
            format!("no chunk {chunk_id:?} in this queue"),
        )
    })?;
    let task = queue
        .task(&chunk.task_id)
        .cloned()
        .ok_or_else(|| CliError::refusal(render::CODE_TASK_NOT_FOUND, "chunk's task is missing"))?;
    if chunk.status == ChunkStatus::Done {
        return Err(CliError::refusal(
            render::CODE_CHUNK_STATE,
            format!(
                "chunk {chunk_id} is already done; its recorded result is the checkpoint \
                 and dispatch never re-renders it (re-dispatch is for failed chunks)"
            ),
        ));
    }
    // Freeze gate, again, at the moment of rendering: the artefact
    // verified at enqueue may have changed since.
    render::verify_artefact(&task, &base)?;
    let artefact_path = render::resolve(&base, &task.artefact.path);
    let out_dir = render::resolve(&base, &task.output.dir);
    fs::create_dir_all(&out_dir).map_err(|e| {
        CliError::failure(
            "io",
            format!("cannot create output dir {}: {e}", out_dir.display()),
        )
    })?;

    let running = render::begin_dispatch(&mut queue, &chunk_id)?;
    queue.save(&queue_path)?;
    let job_dir = base
        .join("jobs")
        .join(&task.task_id)
        .join(chunk_id.replace('#', "-"));
    status_line(
        &job_dir,
        &format!(
            "starting — envelope {budget_secs}s, restart {}",
            running.attempts - 1
        ),
    );
    status_line(
        &job_dir,
        &format!(
            "unit: chunk {chunk_id} frames {}..{}",
            chunk.range.start, chunk.range.end
        ),
    );

    let argv: Vec<String> = task
        .executor
        .iter()
        .map(|el| render::substitute(el, &task, &chunk, &artefact_path, &out_dir))
        .collect();
    let outcome = run_executor(
        &argv,
        Duration::from_secs(budget_secs),
        &job_dir.join("executor.stderr.log"),
    );

    let fail = |queue: &mut Queue, failure: ChunkFailure| -> CliError {
        let budget_trip = failure.code == "executor_budget";
        let _ = render::fail_chunk(queue, &chunk_id, failure.clone());
        let _ = queue.save(&queue_path);
        if budget_trip {
            status_line(&job_dir, &format!("FAILED-BUDGET: {}", failure.reason));
        }
        status_line(&job_dir, &format!("unit 'chunk {chunk_id}' exited rc=1"));
        status_line(
            &job_dir,
            &format!("STATUS: DOWN — chunk {chunk_id} failed: {}", failure.reason),
        );
        CliError::failure(
            failure.code.clone(),
            format!("chunk {chunk_id} failed: {}", failure.reason),
        )
    };

    if let Err(failure) = outcome {
        return Err(fail(&mut queue, failure));
    }

    // Collect the chunk's frames: success is the artefacts'
    // presence, hashed — not the runner's exit code.
    let mut frames: Vec<FrameResult> = Vec::with_capacity(chunk.range.len() as usize);
    for frame in chunk.range.start..chunk.range.end {
        let name = render::frame_file_name(&task.output.pattern, frame);
        let file_path = out_dir.join(&name);
        match fs::read(&file_path) {
            Ok(bytes) => frames.push(FrameResult {
                frame,
                file: name,
                sha256: hash::sha256_hex(&bytes),
            }),
            Err(e) => {
                return Err(fail(
                    &mut queue,
                    ChunkFailure {
                        code: "executor_incomplete".to_string(),
                        reason: format!(
                            "executor exited 0 but frame {frame} file {} is unreadable: {e}",
                            file_path.display()
                        ),
                    },
                ));
            }
        }
    }
    let result = match render::complete_chunk(&mut queue, &chunk_id, frames) {
        Ok(result) => result,
        Err(e) => {
            return Err(fail(
                &mut queue,
                ChunkFailure {
                    code: e.code.to_string(),
                    reason: e.reason.clone(),
                },
            ));
        }
    };
    queue.save(&queue_path)?;
    status_line(&job_dir, &format!("unit 'chunk {chunk_id}' exited rc=0"));
    status_line(
        &job_dir,
        &format!(
            "STATUS: DONE — chunk {chunk_id} rendered {} frames, manifest {}",
            result.frames.len(),
            result.manifest_sha256
        ),
    );
    Ok(json!({
        "ok": true, "command": "dispatch", "chunk_id": chunk_id,
        "attempts": running.attempts, "result": result,
    }))
}

fn cmd_verify(args: &Args) -> CliResult<Value> {
    let queue_path = PathBuf::from(args.need("queue")?);
    let base = queue_dir(&queue_path);
    let queue = Queue::load(&queue_path)?;
    let only = args.opt("task");
    let mut reports = Vec::new();
    let mut all_ok = true;
    for task in &queue.tasks {
        if only.is_some_and(|want| task.task_id != want) {
            continue;
        }
        let chunks = queue.chunks_of(&task.task_id);
        let ranges: Vec<render::FrameRange> = chunks.iter().map(|c| c.range).collect();
        let tiling = render::tiling_census(task.range, &ranges);
        let artefact = render::verify_artefact(task, &base);
        // Re-hash every recorded frame file of every done chunk:
        // the queue's claims are checked against the disk, not
        // trusted (morning-verification rule).
        let mut frames_checked = 0usize;
        let mut frames_bad = Vec::new();
        for chunk in &chunks {
            if let Some(result) = &chunk.result {
                for frame in &result.frames {
                    let path = render::resolve(&base, &task.output.dir).join(&frame.file);
                    match fs::read(&path) {
                        Ok(bytes) if hash::sha256_hex(&bytes) == frame.sha256 => {
                            frames_checked += 1;
                        }
                        _ => frames_bad.push(frame.frame),
                    }
                }
            }
        }
        let task_ok = tiling.is_ok() && artefact.is_ok() && frames_bad.is_empty();
        all_ok = all_ok && task_ok;
        reports.push(json!({
            "task_id": task.task_id,
            "artefact_hash_ok": artefact.is_ok(),
            "artefact_error": artefact.err().map(|e| e.reason),
            "tiling_ok": tiling.is_ok(),
            "tiling_error": tiling.err().map(|e| e.reason),
            "chunks_total": chunks.len(),
            "chunks_done": chunks.iter().filter(|c| c.status == ChunkStatus::Done).count(),
            "frames_checked": frames_checked,
            "frames_bad": frames_bad,
        }));
    }
    let report = json!({ "ok": all_ok, "command": "verify", "tasks": reports });
    if all_ok {
        Ok(report)
    } else {
        print_json(&report);
        Err(CliError::failure(
            "verify",
            "one or more tasks failed the census",
        ))
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = argv.split_first() else {
        eprintln!(
            "usage: meister-render <enqueue|status|dispatch|redispatch|verify> --queue Q ..."
        );
        return ExitCode::from(2);
    };
    let args = Args::parse(rest);
    let result = match command.as_str() {
        "enqueue" => cmd_enqueue(&args),
        "status" => cmd_status(&args),
        "dispatch" => cmd_dispatch(&args),
        "redispatch" => cmd_redispatch(&args),
        "verify" => cmd_verify(&args),
        other => Err(CliError::refusal(
            "usage",
            format!(
                "unknown command {other:?}; expected enqueue|status|dispatch|redispatch|verify"
            ),
        )),
    };
    match result {
        Ok(value) => {
            print_json(&value);
            ExitCode::SUCCESS
        }
        Err(e) => {
            // cmd_verify already printed its full report.
            if e.code != "verify" {
                print_json(&json!({ "ok": false, "code": e.code, "reason": e.reason }));
            }
            ExitCode::from(e.exit)
        }
    }
}
