//! The render-chunk stage contract (OpenToonz walk Item 12,
//! Owner-ruled 2026-12-01).
//!
//! Meister's render queue does not exist yet as a formal queue;
//! what lands here, ahead of that formalization, is the *contract*
//! a render stage obeys when it does: a render task names one
//! frozen artefact and one frame range, the task splits into
//! frame-range chunks, every chunk carries its own status as data,
//! and a failed chunk is re-dispatchable on its own — re-issuing it
//! never re-renders a completed chunk.
//!
//! Shapes (all JSON, all stamps versioned):
//!
//! - Task — `meister-render-task/1`: `{ task_id, artefact:
//!   { kind, path, freeze_hash }, range: { start, end }
//!   (end-exclusive), seed?, output: { dir, pattern }, chunk_frames,
//!   executor: [argv...], origin_lane, content_label, evidence }`.
//!   The executor is an argv template: the adapter binding to
//!   whichever primo render lane executes the chunk (a Blender
//!   lane, an ffmpeg frame lane, a lumen stage — the contract does
//!   not care). Placeholders `{artefact}`, `{start}`, `{end}`,
//!   `{count}`, `{out_dir}`, `{seed}` are substituted per chunk at
//!   dispatch time (see `meister-render`).
//! - Queue — `meister-render-queue/1`: the state document. Tasks
//!   plus their chunks, each chunk `{ chunk_id, task_id, index,
//!   range, status, attempts, failure?, result? }` with status one
//!   of `queued | running | done | failed`. The queue file is the
//!   only state; chunk status is read from it, never from logs.
//! - Chunk result: the frames the chunk produced, each with its
//!   SHA-256, plus a manifest hash over that list. A completed
//!   chunk's result is immutable under the contract: no transition
//!   out of `done` exists.
//!
//! Laws enforced here, mechanically:
//!
//! - **Freeze before render.** A task's artefact is re-hashed and
//!   compared to its `freeze_hash` before the task is enqueued and
//!   again before any chunk of it is dispatched. A mismatch is a
//!   typed refusal (`render_freeze_hash_mismatch`) and no state
//!   changes.
//! - **Exact tiling.** Chunk ranges tile the task range with no
//!   gaps and no overlaps; the census (`tiling_census`) is checked
//!   at enqueue and again by the operator `verify` surface.
//! - **Transitions are one-way.** `queued -> running -> done |
//!   failed`, and `failed -> queued` only through `redispatch`.
//!   Anything else is a typed refusal. Success is the result
//!   artefact's presence in the queue document, not a runner's
//!   exit code (job-guards checkpoint rule).
//! - **Lane law.** A task is a Meister record: it carries
//!   `origin_lane` / `content_label` / `evidence` from birth, and
//!   validation refuses anything but the qompass/SFW combination
//!   (see `lane`); the CLI additionally requires the operator to
//!   state the lane explicitly on every mutating command.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hash;

/// Version stamp of the render-task document.
pub const TASK_FORMAT: &str = "meister-render-task/1";
/// Version stamp of the render-queue state document.
pub const QUEUE_FORMAT: &str = "meister-render-queue/1";
/// Byte cap on a frozen artefact this contract will hash. A hash
/// function alone does not earn unbounded reads (see `hash`):
/// callers refuse above the cap rather than hashing without limit.
pub const ARTEFACT_BYTE_CAP: u64 = 512 * 1024 * 1024;

/// Refusal code: the task document is malformed or breaks a rule.
pub const CODE_TASK_INVALID: &str = "render_task_invalid";
/// Refusal code: the queue document cannot be read or parsed.
pub const CODE_QUEUE_UNREADABLE: &str = "render_queue_unreadable";
/// Refusal code: a task with this id is already in the queue.
pub const CODE_TASK_DUPLICATE: &str = "render_task_duplicate";
/// Refusal code: no task with this id is in the queue.
pub const CODE_TASK_NOT_FOUND: &str = "render_task_not_found";
/// Refusal code: no chunk with this id is in the queue.
pub const CODE_CHUNK_NOT_FOUND: &str = "render_chunk_not_found";
/// Refusal code: the chunk is in a state the operation forbids.
pub const CODE_CHUNK_STATE: &str = "render_chunk_state";
/// Refusal code: the artefact cannot be read at the named path.
pub const CODE_ARTEFACT_UNREADABLE: &str = "render_artefact_unreadable";
/// Refusal code: the artefact exceeds the byte cap.
pub const CODE_ARTEFACT_TOO_LARGE: &str = "render_artefact_too_large";
/// Refusal code: the artefact's bytes do not match its freeze hash.
pub const CODE_FREEZE_HASH_MISMATCH: &str = "render_freeze_hash_mismatch";
/// Refusal code: chunk ranges do not tile the task range exactly.
pub const CODE_TILING_BROKEN: &str = "render_tiling_broken";
/// Refusal code: a chunk result does not cover its chunk's range.
pub const CODE_RESULT_INCOMPLETE: &str = "render_result_incomplete";

/// A typed contract refusal: a stable code plus a human-readable
/// reason, safe to return to any caller (CLI, MCP, or a test).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError {
    /// Stable machine-readable code (`render_*`).
    pub code: &'static str,
    /// Human-readable reason.
    pub reason: String,
}

impl RenderError {
    fn new(code: &'static str, reason: impl Into<String>) -> Self {
        RenderError {
            code,
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl std::error::Error for RenderError {}

/// A frame range, end-exclusive: `start <= frame < end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRange {
    /// First frame of the range.
    pub start: u32,
    /// One past the last frame of the range.
    pub end: u32,
}

impl FrameRange {
    /// Number of frames in the range (0 when the range is empty).
    pub fn len(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// True when the range names no frames.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// A reference to one frozen artefact, by path and content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtefactRef {
    /// Artefact kind (e.g. `frozen-clip`, `scene`); free-form but
    /// required, so a queue reads as what it renders.
    pub kind: String,
    /// Path of the artefact file. Relative paths resolve against
    /// the queue file's directory.
    pub path: String,
    /// SHA-256 of the artefact's bytes, lowercase hex. The freeze
    /// hash is the task's identity: bytes that do not match it are
    /// not the artefact the task was enqueued for.
    pub freeze_hash: String,
}

/// Where a task's frames land and how they are named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSpec {
    /// Output directory. Relative paths resolve against the queue
    /// file's directory. All chunks of a task share it: the frames
    /// assemble in one place.
    pub dir: String,
    /// File-name pattern for one frame: `{frame}`, `{frame:04}`,
    /// `{frame:06}` are the supported placeholders (zero-padded to
    /// the stated width; bare `{frame}` is unpadded).
    pub pattern: String,
}

/// One render task: a frozen artefact, a frame range, and the
/// executor binding that renders any chunk of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderTask {
    /// Format stamp; must be `meister-render-task/1`.
    pub format: String,
    /// Unique task id within the queue.
    pub task_id: String,
    /// The frozen artefact to render.
    pub artefact: ArtefactRef,
    /// The frame range to render, end-exclusive.
    pub range: FrameRange,
    /// Seed for renderers that take one; `None` when the back end
    /// has no seed. Carried as data either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Output directory and frame file-name pattern.
    pub output: OutputSpec,
    /// Frames per chunk. The last chunk takes the remainder.
    pub chunk_frames: u32,
    /// Executor argv template (the adapter binding). Elements may
    /// carry the placeholders `{artefact}`, `{start}`, `{end}`,
    /// `{count}`, `{out_dir}`, `{seed}`.
    pub executor: Vec<String>,
    /// Lane law: the origin lane this record was born in.
    pub origin_lane: String,
    /// Lane law: the content label this record was born with.
    pub content_label: String,
    /// Lane law: evidence for the classification, from birth.
    pub evidence: String,
}

/// A chunk's lifecycle state. Serialized as the lowercase string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChunkStatus {
    /// Split from its task, not yet dispatched.
    Queued,
    /// A dispatch is executing it now.
    Running,
    /// Rendered; its result is recorded and immutable.
    Done,
    /// The last dispatch failed; the failure is recorded as data.
    Failed,
}

/// A chunk failure, carried as data on the chunk itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkFailure {
    /// Stable failure code (e.g. `executor_exit`, `executor_budget`).
    pub code: String,
    /// Human-readable reason, including the runner's own report.
    pub reason: String,
}

/// One rendered frame and its content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameResult {
    /// Frame number within the task's range.
    pub frame: u32,
    /// File name (the output pattern applied to this frame).
    pub file: String,
    /// SHA-256 of the frame file's bytes, lowercase hex.
    pub sha256: String,
}

/// A completed chunk's product: every frame of its range, hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkResult {
    /// The frames, in ascending frame order.
    pub frames: Vec<FrameResult>,
    /// SHA-256 of the canonical JSON of `frames`: the chunk's
    /// result identity, compared across re-dispatches to prove
    /// completed work was not touched.
    pub manifest_sha256: String,
}

/// One frame-range chunk of a task, with its status as data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// `<task_id>#<index>` — unique within the queue.
    pub chunk_id: String,
    /// The task this chunk was split from.
    pub task_id: String,
    /// Zero-based position within the task's chunk sequence.
    pub index: u32,
    /// This chunk's frame range, end-exclusive.
    pub range: FrameRange,
    /// Lifecycle state.
    pub status: ChunkStatus,
    /// Dispatch attempts so far (incremented at each dispatch).
    pub attempts: u32,
    /// The last failure, when `status` is `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ChunkFailure>,
    /// The rendered frames, when `status` is `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ChunkResult>,
}

/// The queue state document: every task and chunk, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// Format stamp; must be `meister-render-queue/1`.
    pub format: String,
    /// Tasks in enqueue order.
    pub tasks: Vec<RenderTask>,
    /// Chunks in (task, index) order.
    pub chunks: Vec<Chunk>,
}

impl Queue {
    /// An empty queue document.
    pub fn new() -> Self {
        Queue {
            format: QUEUE_FORMAT.to_string(),
            tasks: Vec::new(),
            chunks: Vec::new(),
        }
    }

    /// Load a queue document from disk. A missing file is an empty
    /// queue (the first enqueue creates it); an unreadable or
    /// malformed one is a typed refusal — state is never guessed.
    pub fn load(path: &Path) -> Result<Queue, RenderError> {
        if !path.exists() {
            return Ok(Queue::new());
        }
        let text = fs::read_to_string(path).map_err(|e| {
            RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!("cannot read queue {}: {e}", path.display()),
            )
        })?;
        let queue: Queue = serde_json::from_str(&text).map_err(|e| {
            RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!("cannot parse queue {}: {e}", path.display()),
            )
        })?;
        if queue.format != QUEUE_FORMAT {
            return Err(RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!(
                    "queue {} has format stamp {:?}, expected {QUEUE_FORMAT:?}",
                    path.display(),
                    queue.format
                ),
            ));
        }
        Ok(queue)
    }

    /// Save the queue document atomically: write a sibling temp
    /// file, then rename over the target, so a crash mid-save
    /// leaves the previous state intact.
    pub fn save(&self, path: &Path) -> Result<(), RenderError> {
        let text = serde_json::to_string_pretty(self).map_err(|e| {
            RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!("cannot serialize queue: {e}"),
            )
        })?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| {
            RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!("cannot write queue {}: {e}", tmp.display()),
            )
        })?;
        fs::rename(&tmp, path).map_err(|e| {
            RenderError::new(
                CODE_QUEUE_UNREADABLE,
                format!("cannot replace queue {}: {e}", path.display()),
            )
        })?;
        Ok(())
    }

    /// The task with this id, if present.
    pub fn task(&self, task_id: &str) -> Option<&RenderTask> {
        self.tasks.iter().find(|t| t.task_id == task_id)
    }

    /// The chunk with this id, if present.
    pub fn chunk(&self, chunk_id: &str) -> Option<&Chunk> {
        self.chunks.iter().find(|c| c.chunk_id == chunk_id)
    }

    fn chunk_mut(&mut self, chunk_id: &str) -> Result<&mut Chunk, RenderError> {
        self.chunks
            .iter_mut()
            .find(|c| c.chunk_id == chunk_id)
            .ok_or_else(|| {
                RenderError::new(
                    CODE_CHUNK_NOT_FOUND,
                    format!("no chunk {chunk_id:?} in this queue"),
                )
            })
    }

    /// The chunks of one task, in index order.
    pub fn chunks_of(&self, task_id: &str) -> Vec<&Chunk> {
        let mut out: Vec<&Chunk> = self
            .chunks
            .iter()
            .filter(|c| c.task_id == task_id)
            .collect();
        out.sort_by_key(|c| c.index);
        out
    }
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

/// Split a frame range into consecutive chunks of at most
/// `chunk_frames` frames each. The chunks tile the range exactly
/// by construction; `tiling_census` is the independent check.
pub fn split_range(range: FrameRange, chunk_frames: u32) -> Vec<FrameRange> {
    let mut out = Vec::new();
    if chunk_frames == 0 || range.is_empty() {
        return out;
    }
    let mut start = range.start;
    while start < range.end {
        let end = start.saturating_add(chunk_frames).min(range.end);
        out.push(FrameRange { start, end });
        start = end;
    }
    out
}

/// The outcome of a tiling census over a set of chunk ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TilingReport {
    /// Frames covered.
    pub frames: u32,
    /// Chunks counted.
    pub chunks: usize,
}

/// Census: do `chunks` tile `range` exactly — sorted, contiguous,
/// no gaps, no overlaps, nothing outside? Anything else is a
/// typed refusal naming the first defect found.
pub fn tiling_census(
    range: FrameRange,
    chunks: &[FrameRange],
) -> Result<TilingReport, RenderError> {
    let mut sorted: Vec<FrameRange> = chunks.to_vec();
    sorted.sort_by_key(|r| (r.start, r.end));
    let mut cursor = range.start;
    for chunk in &sorted {
        if chunk.is_empty() {
            return Err(RenderError::new(
                CODE_TILING_BROKEN,
                format!("empty chunk range {}..{}", chunk.start, chunk.end),
            ));
        }
        if chunk.start != cursor {
            let kind = if chunk.start > cursor {
                "gap"
            } else {
                "overlap"
            };
            return Err(RenderError::new(
                CODE_TILING_BROKEN,
                format!("{kind} at frame {cursor}: chunk starts at {}", chunk.start),
            ));
        }
        cursor = chunk.end;
    }
    if cursor != range.end {
        return Err(RenderError::new(
            CODE_TILING_BROKEN,
            format!(
                "chunks end at frame {cursor}, task range ends at {}",
                range.end
            ),
        ));
    }
    Ok(TilingReport {
        frames: range.len(),
        chunks: sorted.len(),
    })
}

/// The frame file name for `frame` under an output pattern.
/// Supports `{frame}`, `{frame:04}`, `{frame:06}` (any width
/// 1..=10). A pattern with no frame placeholder names the same
/// file for every frame — validation refuses it for multi-frame
/// tasks, since chunks could not tell their frames apart.
pub fn frame_file_name(pattern: &str, frame: u32) -> String {
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut rest = pattern;
    while let Some(open) = rest.find("{frame") {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        if let Some(close) = after.find('}') {
            let spec = &after[..=close];
            let inner = &spec[1..spec.len() - 1]; // frame or frame:0N
            match inner.strip_prefix("frame:") {
                Some(width) => {
                    let w: usize = width.parse().unwrap_or(0);
                    out.push_str(&format!("{frame:0w$}"));
                }
                None => out.push_str(&format!("{frame}")),
            }
            rest = &after[close + 1..];
        } else {
            out.push_str(after);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// Substitute the dispatch placeholders in one executor argv
/// element. `{seed}` expands to the decimal seed, or to the
/// empty string when the task carries none.
pub fn substitute(
    template: &str,
    task: &RenderTask,
    chunk: &Chunk,
    artefact: &Path,
    out_dir: &Path,
) -> String {
    template
        .replace("{artefact}", &artefact.display().to_string())
        .replace("{start}", &chunk.range.start.to_string())
        .replace("{end}", &chunk.range.end.to_string())
        .replace("{count}", &chunk.range.len().to_string())
        .replace("{out_dir}", &out_dir.display().to_string())
        .replace(
            "{seed}",
            &task.seed.map(|s| s.to_string()).unwrap_or_default(),
        )
}

/// Resolve a possibly-relative path against the queue directory.
pub fn resolve(base_dir: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_dir.join(p)
    }
}

/// Validate a task document against the contract's rules. Every
/// refusal is typed and names the broken rule; a task that passes
/// here can be split, verified, and dispatched without further
/// shape checks.
pub fn validate_task(task: &RenderTask) -> Result<(), RenderError> {
    let bad = |reason: String| RenderError::new(CODE_TASK_INVALID, reason);
    if task.format != TASK_FORMAT {
        return Err(bad(format!(
            "task format stamp {:?}, expected {TASK_FORMAT:?}",
            task.format
        )));
    }
    if task.task_id.is_empty()
        || !task
            .task_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(bad(format!(
            "task_id {:?} is empty or carries characters outside [A-Za-z0-9._-]",
            task.task_id
        )));
    }
    if task.artefact.kind.is_empty() {
        return Err(bad("artefact.kind is empty".to_string()));
    }
    if task.artefact.path.is_empty() {
        return Err(bad("artefact.path is empty".to_string()));
    }
    let hash = &task.artefact.freeze_hash;
    if hash.len() != 64
        || !hash
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(bad(format!(
            "artefact.freeze_hash {hash:?} is not a lowercase SHA-256 hex digest"
        )));
    }
    if task.range.is_empty() {
        return Err(bad(format!(
            "range {}..{} is empty",
            task.range.start, task.range.end
        )));
    }
    if task.chunk_frames == 0 {
        return Err(bad("chunk_frames is 0".to_string()));
    }
    if task.executor.is_empty() || task.executor.iter().any(|a| a.is_empty()) {
        return Err(bad(
            "executor argv is empty or carries an empty element".to_string()
        ));
    }
    if task.output.dir.is_empty() {
        return Err(bad("output.dir is empty".to_string()));
    }
    if !task.output.pattern.contains("{frame") {
        return Err(bad(format!(
            "output.pattern {:?} carries no {{frame}} placeholder",
            task.output.pattern
        )));
    }
    // Lane law, decided by the same gate the server runs (`lane`):
    // a render task is a Meister record, born classified or refused.
    let evidence = Some(task.evidence.as_str()).filter(|s| !s.trim().is_empty());
    match crate::lane::check_fields(Some(&task.origin_lane), Some(&task.content_label), evidence) {
        crate::lane::GateOutcome::Allow => Ok(()),
        crate::lane::GateOutcome::Refuse { code, reason } => {
            Err(RenderError::new(code, format!("lane law: {reason}")))
        }
    }
}

/// Re-hash a task's artefact and compare it to the freeze hash.
/// Returns the actual digest on success. This is the freeze gate:
/// it runs before enqueue mutates any state and again before any
/// dispatch renders a frame.
pub fn verify_artefact(task: &RenderTask, base_dir: &Path) -> Result<String, RenderError> {
    let path = resolve(base_dir, &task.artefact.path);
    let meta = fs::metadata(&path).map_err(|e| {
        RenderError::new(
            CODE_ARTEFACT_UNREADABLE,
            format!("cannot stat artefact {}: {e}", path.display()),
        )
    })?;
    if meta.len() > ARTEFACT_BYTE_CAP {
        return Err(RenderError::new(
            CODE_ARTEFACT_TOO_LARGE,
            format!(
                "artefact {} is {} bytes, over the {ARTEFACT_BYTE_CAP}-byte cap",
                path.display(),
                meta.len()
            ),
        ));
    }
    let bytes = fs::read(&path).map_err(|e| {
        RenderError::new(
            CODE_ARTEFACT_UNREADABLE,
            format!("cannot read artefact {}: {e}", path.display()),
        )
    })?;
    let actual = hash::sha256_hex(&bytes);
    if actual != task.artefact.freeze_hash {
        return Err(RenderError::new(
            CODE_FREEZE_HASH_MISMATCH,
            format!(
                "artefact {} hashes to {actual}, task {} froze {}",
                path.display(),
                task.task_id,
                task.artefact.freeze_hash
            ),
        ));
    }
    Ok(actual)
}

/// Enqueue a validated task: split it into chunks and record both.
/// Returns the new chunk ids. The split is census-checked here so
/// a queue written by this contract always tiles.
pub fn enqueue(queue: &mut Queue, task: RenderTask) -> Result<Vec<String>, RenderError> {
    validate_task(&task)?;
    if queue.task(&task.task_id).is_some() {
        return Err(RenderError::new(
            CODE_TASK_DUPLICATE,
            format!("task {:?} is already in this queue", task.task_id),
        ));
    }
    let ranges = split_range(task.range, task.chunk_frames);
    tiling_census(task.range, &ranges)?;
    let mut ids = Vec::with_capacity(ranges.len());
    let chunks: Vec<Chunk> = ranges
        .into_iter()
        .enumerate()
        .map(|(i, range)| {
            let chunk_id = format!("{}#{}", task.task_id, i);
            ids.push(chunk_id.clone());
            Chunk {
                chunk_id,
                task_id: task.task_id.clone(),
                index: i as u32,
                range,
                status: ChunkStatus::Queued,
                attempts: 0,
                failure: None,
                result: None,
            }
        })
        .collect();
    queue.tasks.push(task);
    queue.chunks.extend(chunks);
    Ok(ids)
}

/// Begin a dispatch: `queued -> running`, attempts incremented.
/// Any other starting state is a refusal — in particular a `done`
/// chunk can never be dispatched again (its result is the
/// checkpoint; re-render is re-dispatch's opposite).
pub fn begin_dispatch(queue: &mut Queue, chunk_id: &str) -> Result<Chunk, RenderError> {
    let chunk = queue.chunk_mut(chunk_id)?;
    if chunk.status != ChunkStatus::Queued {
        return Err(RenderError::new(
            CODE_CHUNK_STATE,
            format!(
                "chunk {chunk_id} is {:?}; only a queued chunk can be dispatched",
                chunk.status
            ),
        ));
    }
    chunk.status = ChunkStatus::Running;
    chunk.attempts += 1;
    Ok(chunk.clone())
}

/// Complete a running chunk with its rendered frames. The result
/// must cover the chunk's range exactly — every frame present,
/// none foreign — or the completion is refused and the chunk
/// stays running (the dispatcher then fails it with the reason).
pub fn complete_chunk(
    queue: &mut Queue,
    chunk_id: &str,
    frames: Vec<FrameResult>,
) -> Result<ChunkResult, RenderError> {
    let chunk = queue.chunk_mut(chunk_id)?;
    if chunk.status != ChunkStatus::Running {
        return Err(RenderError::new(
            CODE_CHUNK_STATE,
            format!(
                "chunk {chunk_id} is {:?}; only a running chunk can complete",
                chunk.status
            ),
        ));
    }
    let mut frames = frames;
    frames.sort_by_key(|f| f.frame);
    let want: Vec<u32> = (chunk.range.start..chunk.range.end).collect();
    let got: Vec<u32> = frames.iter().map(|f| f.frame).collect();
    if got != want {
        return Err(RenderError::new(
            CODE_RESULT_INCOMPLETE,
            format!("chunk {chunk_id} result covers frames {got:?}, its range is {want:?}"),
        ));
    }
    let manifest = serde_json::to_string(&frames).unwrap_or_default();
    let result = ChunkResult {
        manifest_sha256: hash::sha256_hex(manifest.as_bytes()),
        frames,
    };
    chunk.result = Some(result.clone());
    chunk.failure = None;
    chunk.status = ChunkStatus::Done;
    Ok(result)
}

/// Fail a running chunk, recording the failure as data on it.
pub fn fail_chunk(
    queue: &mut Queue,
    chunk_id: &str,
    failure: ChunkFailure,
) -> Result<(), RenderError> {
    let chunk = queue.chunk_mut(chunk_id)?;
    if chunk.status != ChunkStatus::Running {
        return Err(RenderError::new(
            CODE_CHUNK_STATE,
            format!(
                "chunk {chunk_id} is {:?}; only a running chunk can fail",
                chunk.status
            ),
        ));
    }
    chunk.failure = Some(failure);
    chunk.status = ChunkStatus::Failed;
    Ok(())
}

/// Re-dispatch a failed chunk: `failed -> queued`, its failure
/// cleared, ready for `begin_dispatch`. Nothing else in the queue
/// is touched — completed chunks keep their results byte-for-byte,
/// which is the contract's no-re-render guarantee.
pub fn redispatch(queue: &mut Queue, chunk_id: &str) -> Result<Chunk, RenderError> {
    let chunk = queue.chunk_mut(chunk_id)?;
    if chunk.status != ChunkStatus::Failed {
        return Err(RenderError::new(
            CODE_CHUNK_STATE,
            format!(
                "chunk {chunk_id} is {:?}; only a failed chunk can be re-dispatched",
                chunk.status
            ),
        ));
    }
    chunk.status = ChunkStatus::Queued;
    chunk.failure = None;
    Ok(chunk.clone())
}

/// Per-status chunk counts for one task (the operator summary).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TaskSummary {
    /// Total chunks.
    pub chunks: usize,
    /// Chunks waiting for dispatch.
    pub queued: usize,
    /// Chunks executing now.
    pub running: usize,
    /// Chunks rendered and recorded.
    pub done: usize,
    /// Chunks whose last dispatch failed.
    pub failed: usize,
    /// Frames covered by completed chunks.
    pub frames_done: u32,
    /// Frames in the task's range.
    pub frames_total: u32,
}

/// Summarize one task's chunks. Refuses when the task is absent.
pub fn task_summary(queue: &Queue, task_id: &str) -> Result<TaskSummary, RenderError> {
    let task = queue.task(task_id).ok_or_else(|| {
        RenderError::new(
            CODE_TASK_NOT_FOUND,
            format!("no task {task_id:?} in this queue"),
        )
    })?;
    let chunks = queue.chunks_of(task_id);
    let mut summary = TaskSummary {
        chunks: chunks.len(),
        queued: 0,
        running: 0,
        done: 0,
        failed: 0,
        frames_done: 0,
        frames_total: task.range.len(),
    };
    for chunk in chunks {
        match chunk.status {
            ChunkStatus::Queued => summary.queued += 1,
            ChunkStatus::Running => summary.running += 1,
            ChunkStatus::Done => {
                summary.done += 1;
                summary.frames_done += chunk.range.len();
            }
            ChunkStatus::Failed => summary.failed += 1,
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(range: FrameRange, chunk_frames: u32) -> RenderTask {
        RenderTask {
            format: TASK_FORMAT.to_string(),
            task_id: "trial".to_string(),
            artefact: ArtefactRef {
                kind: "frozen-clip".to_string(),
                path: "clip.bin".to_string(),
                freeze_hash: "a".repeat(64),
            },
            range,
            seed: Some(7),
            output: OutputSpec {
                dir: "frames".to_string(),
                pattern: "frame-{frame:04}.ppm".to_string(),
            },
            chunk_frames,
            executor: vec!["render".to_string(), "{start}".to_string()],
            origin_lane: crate::lane::ORIGIN_QOMPASS.to_string(),
            content_label: crate::lane::LABEL_SFW.to_string(),
            evidence: "unit test fixture".to_string(),
        }
    }

    #[test]
    fn split_tiles_exactly_with_remainder() {
        let ranges = split_range(FrameRange { start: 0, end: 12 }, 4);
        assert_eq!(
            ranges,
            vec![
                FrameRange { start: 0, end: 4 },
                FrameRange { start: 4, end: 8 },
                FrameRange { start: 8, end: 12 },
            ]
        );
        let ranges = split_range(FrameRange { start: 3, end: 14 }, 4);
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[2], FrameRange { start: 11, end: 14 });
        assert!(tiling_census(FrameRange { start: 3, end: 14 }, &ranges).is_ok());
    }

    #[test]
    fn tiling_census_refuses_gap_overlap_and_shortfall() {
        let range = FrameRange { start: 0, end: 12 };
        let gap = vec![
            FrameRange { start: 0, end: 4 },
            FrameRange { start: 5, end: 12 },
        ];
        assert_eq!(
            tiling_census(range, &gap).unwrap_err().code,
            CODE_TILING_BROKEN
        );
        let overlap = vec![
            FrameRange { start: 0, end: 5 },
            FrameRange { start: 4, end: 12 },
        ];
        assert_eq!(
            tiling_census(range, &overlap).unwrap_err().code,
            CODE_TILING_BROKEN
        );
        let short = vec![
            FrameRange { start: 0, end: 4 },
            FrameRange { start: 4, end: 8 },
        ];
        assert_eq!(
            tiling_census(range, &short).unwrap_err().code,
            CODE_TILING_BROKEN
        );
    }

    #[test]
    fn frame_names_pad_as_specified() {
        assert_eq!(frame_file_name("frame-{frame:04}.ppm", 7), "frame-0007.ppm");
        assert_eq!(frame_file_name("f{frame}.png", 42), "f42.png");
        assert_eq!(frame_file_name("f-{frame:06}", 42), "f-000042");
    }

    #[test]
    fn validation_refuses_bad_hash_and_lane() {
        let mut t = task(FrameRange { start: 0, end: 4 }, 4);
        t.artefact.freeze_hash = "XYZ".to_string();
        assert_eq!(validate_task(&t).unwrap_err().code, CODE_TASK_INVALID);
        let mut t = task(FrameRange { start: 0, end: 4 }, 4);
        t.content_label = "nsfw".to_string();
        assert_eq!(
            validate_task(&t).unwrap_err().code,
            crate::lane::CODE_MISMATCH
        );
        let mut t = task(FrameRange { start: 0, end: 4 }, 4);
        t.chunk_frames = 0;
        assert_eq!(validate_task(&t).unwrap_err().code, CODE_TASK_INVALID);
    }

    #[test]
    fn enqueue_splits_and_refuses_duplicates() {
        let mut queue = Queue::new();
        let ids = enqueue(&mut queue, task(FrameRange { start: 0, end: 12 }, 4)).unwrap();
        assert_eq!(ids, vec!["trial#0", "trial#1", "trial#2"]);
        assert_eq!(
            enqueue(&mut queue, task(FrameRange { start: 0, end: 12 }, 4))
                .unwrap_err()
                .code,
            CODE_TASK_DUPLICATE
        );
    }

    #[test]
    fn transitions_are_one_way_and_redispatch_is_failed_only() {
        let mut queue = Queue::new();
        enqueue(&mut queue, task(FrameRange { start: 0, end: 8 }, 4)).unwrap();
        // Re-dispatch of a queued chunk refuses.
        assert_eq!(
            redispatch(&mut queue, "trial#0").unwrap_err().code,
            CODE_CHUNK_STATE
        );
        begin_dispatch(&mut queue, "trial#0").unwrap();
        // A second dispatch of a running chunk refuses.
        assert_eq!(
            begin_dispatch(&mut queue, "trial#0").unwrap_err().code,
            CODE_CHUNK_STATE
        );
        fail_chunk(
            &mut queue,
            "trial#0",
            ChunkFailure {
                code: "executor_exit".into(),
                reason: "rc=3".into(),
            },
        )
        .unwrap();
        let chunk = redispatch(&mut queue, "trial#0").unwrap();
        assert_eq!(chunk.status, ChunkStatus::Queued);
        assert!(chunk.failure.is_none());
        begin_dispatch(&mut queue, "trial#0").unwrap();
        let frames: Vec<FrameResult> = (0..4)
            .map(|f| FrameResult {
                frame: f,
                file: format!("f{f}"),
                sha256: "b".repeat(64),
            })
            .collect();
        complete_chunk(&mut queue, "trial#0", frames).unwrap();
        // Done is terminal: neither dispatch nor re-dispatch moves it.
        assert_eq!(
            begin_dispatch(&mut queue, "trial#0").unwrap_err().code,
            CODE_CHUNK_STATE
        );
        assert_eq!(
            redispatch(&mut queue, "trial#0").unwrap_err().code,
            CODE_CHUNK_STATE
        );
    }

    #[test]
    fn completion_refuses_incomplete_coverage() {
        let mut queue = Queue::new();
        enqueue(&mut queue, task(FrameRange { start: 0, end: 4 }, 4)).unwrap();
        begin_dispatch(&mut queue, "trial#0").unwrap();
        let frames = vec![FrameResult {
            frame: 0,
            file: "f0".into(),
            sha256: "b".repeat(64),
        }];
        assert_eq!(
            complete_chunk(&mut queue, "trial#0", frames)
                .unwrap_err()
                .code,
            CODE_RESULT_INCOMPLETE
        );
        // The chunk stays running after a refused completion.
        assert_eq!(queue.chunk("trial#0").unwrap().status, ChunkStatus::Running);
    }

    #[test]
    fn artefact_verification_matches_and_refuses_tamper() {
        let dir = std::env::temp_dir().join(format!("meister-render-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let bytes = b"frozen clip fixture bytes\n";
        fs::write(dir.join("clip.bin"), bytes).unwrap();
        let mut t = task(FrameRange { start: 0, end: 4 }, 4);
        t.artefact.freeze_hash = hash::sha256_hex(bytes);
        assert!(verify_artefact(&t, &dir).is_ok());
        t.artefact.freeze_hash = "0".repeat(64);
        assert_eq!(
            verify_artefact(&t, &dir).unwrap_err().code,
            CODE_FREEZE_HASH_MISMATCH
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
