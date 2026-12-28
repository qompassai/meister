//! Game-commentary mode and the shared speak queue (Group 7):
//! the aituber-kit mode layer's meister leg (VTuber grill item
//! 10), re-derived mechanism-only in meister's idiom. No source
//! code, assets, or sample content from the reference project
//! crosses into this tree; the mode shapes and contracts here are
//! re-derived from its documented behaviour, as fixed in the
//! item-10 shared design of record.
//!
//! Census basis: meister is an authoring and project-state spine.
//! It hosts no live screen capture, no vision model, and no live
//! chat surface — capture belongs to the host shell's capture
//! surface, vision to an estate-local model the host wires, and
//! chat to a platform connector (a named follow-on, not built).
//! What meister does host is runnable pure transforms over
//! caller-supplied documents (`avatar`, `osf`, `turn`), so the
//! commentary mode lands in that shape: an opaque [`Frame`]
//! handle, a [`VisionCommentator`] trait the host (or a test)
//! implements, explicit mode time, and utterances delivered
//! through the design's bounded prioritised [`SpeakQueue`].
//! Slide mode is NOT built here: census found no deck-like
//! surface in this tree (no cutscene/dialogue deck type exists
//! for a traversal mode to sit on). Comment mode is NOT
//! APPLICABLE: census found no live chat surface. Both lines are
//! recorded in the leg account.
//!
//! The mode: every `interval_ms` of mode time the latest frame
//! is described by the commentator and the commentary is queued
//! at `Normal`. A vision failure mid-commentary is a named,
//! counted [`CommentaryEvent::VisionFailed`] event; the mode
//! continues at the next interval — contained, never a hang or a
//! panic. The tool adapter [`run_commentary`] runs one planted
//! session document end-to-end: frames with arrival times, a
//! planted response per frame id (text, or a named vision
//! failure), and the tick times that advance mode time.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use serde_json::{Value, json};

/// Bounds (Tiger Style: every loop and collection is bounded).
pub const MAX_FRAMES: usize = 1_024;
pub const MAX_TICKS: usize = 4_096;
pub const MAX_QUEUE_CAPACITY: usize = 256;
pub const MAX_TEXT_CHARS: usize = 16_384;
pub const DEFAULT_QUEUE_CAPACITY: usize = 32;

/// One named refusal: a stable code and a located message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentaryError {
    /// The document or arguments are malformed.
    BadArgs(String),
    /// A constructor bound was violated (named in the message).
    BoundExceeded(String),
    /// Mode time moved backwards.
    NonMonotonicTime { last_ms: u64, got_ms: u64 },
}

impl fmt::Display for CommentaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommentaryError::BadArgs(message) => write!(f, "bad_args: {message}"),
            CommentaryError::BoundExceeded(message) => {
                write!(f, "bound_exceeded: {message}")
            }
            CommentaryError::NonMonotonicTime { last_ms, got_ms } => write!(
                f,
                "non_monotonic_time: tick at {got_ms}ms follows {last_ms}ms"
            ),
        }
    }
}

impl std::error::Error for CommentaryError {}

pub type CommentaryResult<T> = Result<T, CommentaryError>;

/// An opaque captured-frame handle. Pixel legs belong to the
/// host's capture surface; the mode sees only the handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub content_hash: String,
}

/// Speak priority: chat replies outrank commentary, which
/// outranks idle continuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low = 0,
    Normal = 1,
    // Chat-reply priority: constructed by hosts and tests;
    // commentary itself queues at Normal.
    #[allow(dead_code)]
    High = 2,
}

impl Priority {
    fn as_str(&self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        }
    }
}

/// One queued line of speech.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    pub text: String,
    pub emotion: Option<String>,
    pub priority: Priority,
}

/// The outcome of one [`SpeakQueue::push`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// The utterance is in the queue.
    Queued,
    /// The queue was full and the dropped oldest lowest-priority
    /// item was this utterance itself.
    Dropped,
}

/// The design's bounded prioritised speak queue. Pop takes the
/// highest priority, FIFO inside a priority. Overflow drops the
/// oldest lowest-priority item and counts the drop — never a
/// panic, never unbounded growth.
#[derive(Debug)]
pub struct SpeakQueue {
    capacity: usize,
    items: VecDeque<Utterance>,
    drops: u64,
}

impl SpeakQueue {
    pub fn new(capacity: usize) -> CommentaryResult<SpeakQueue> {
        if capacity == 0 || capacity > MAX_QUEUE_CAPACITY {
            return Err(CommentaryError::BoundExceeded(format!(
                "queue capacity {capacity} is outside 1..={MAX_QUEUE_CAPACITY}"
            )));
        }
        Ok(SpeakQueue {
            capacity,
            items: VecDeque::new(),
            drops: 0,
        })
    }

    pub fn push(&mut self, utterance: Utterance) -> PushOutcome {
        self.items.push_back(utterance);
        if self.items.len() <= self.capacity {
            return PushOutcome::Queued;
        }
        // Overflow: drop the oldest item at the lowest priority
        // present (which may be the item just pushed, at the back).
        let lowest = self
            .items
            .iter()
            .map(|item| item.priority)
            .min()
            .unwrap_or(Priority::Low);
        let index = self
            .items
            .iter()
            .position(|item| item.priority == lowest)
            .unwrap_or(0);
        let new_index = self.items.len() - 1;
        self.items.remove(index);
        self.drops += 1;
        if index == new_index {
            PushOutcome::Dropped
        } else {
            PushOutcome::Queued
        }
    }

    /// Pop the highest-priority utterance, FIFO inside a priority.
    pub fn pop(&mut self) -> Option<Utterance> {
        let highest = self.items.iter().map(|item| item.priority).max()?;
        let index = self
            .items
            .iter()
            .position(|item| item.priority == highest)?;
        self.items.remove(index)
    }

    #[allow(dead_code)] // queue surface: read by hosts and tests
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[allow(dead_code)] // queue surface: read by hosts and tests
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Overflow drops so far, counted.
    pub fn drops(&self) -> u64 {
        self.drops
    }
}

/// The host's vision leg: describe one frame as commentary text.
/// An `Err` is a vision failure — the mode names and counts it
/// and continues. Hosts wire an estate-local vision model; tests
/// plant one.
pub trait VisionCommentator {
    fn describe(&mut self, frame: &Frame) -> Result<String, String>;
}

/// A named mode event. Vision failures are events, not errors of
/// the mode: the stream carries them and the mode continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentaryEvent {
    VisionFailed { frame_id: u64, message: String },
}

impl CommentaryEvent {
    fn to_json(&self) -> Value {
        match self {
            CommentaryEvent::VisionFailed { frame_id, message } => json!({
                "kind": "vision_failed",
                "frame_id": frame_id,
                "message": message,
            }),
        }
    }
}

/// The game-commentary mode over explicit mode time.
pub struct CommentaryMode<C: VisionCommentator> {
    commentator: C,
    interval_ms: u64,
    queue: SpeakQueue,
    latest: Option<Frame>,
    latest_fresh: bool,
    last_tick_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
    vision_failures: u64,
    described: u64,
    events: Vec<CommentaryEvent>,
}

impl<C: VisionCommentator> CommentaryMode<C> {
    pub fn new(
        commentator: C,
        interval_ms: u64,
        queue_capacity: usize,
    ) -> CommentaryResult<CommentaryMode<C>> {
        if interval_ms == 0 {
            return Err(CommentaryError::BoundExceeded(
                "interval_ms must be at least 1".into(),
            ));
        }
        Ok(CommentaryMode {
            commentator,
            interval_ms,
            queue: SpeakQueue::new(queue_capacity)?,
            latest: None,
            latest_fresh: false,
            last_tick_ms: None,
            last_attempt_ms: None,
            vision_failures: 0,
            described: 0,
            events: Vec::new(),
        })
    }

    /// Offer a frame; it becomes the latest. Only the latest is
    /// ever described — a frame superseded before its interval
    /// is never described, and each frame is described at most
    /// once (that is the cadence contract).
    pub fn push_frame(&mut self, frame: Frame) {
        self.latest = Some(frame);
        self.latest_fresh = true;
    }

    /// Advance mode time. When a frame is held and at least
    /// `interval_ms` has passed since the last description
    /// attempt (or none has happened), the latest frame is
    /// described and the commentary queued at `Normal`.
    pub fn tick(&mut self, now_ms: u64) -> CommentaryResult<()> {
        if let Some(last) = self.last_tick_ms
            && now_ms < last
        {
            return Err(CommentaryError::NonMonotonicTime {
                last_ms: last,
                got_ms: now_ms,
            });
        }
        self.last_tick_ms = Some(now_ms);
        if !self.latest_fresh {
            return Ok(());
        }
        let due = match self.last_attempt_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= self.interval_ms,
        };
        if !due {
            return Ok(());
        }
        let Some(frame) = self.latest.clone() else {
            return Ok(());
        };
        self.last_attempt_ms = Some(now_ms);
        self.latest_fresh = false;
        match self.commentator.describe(&frame) {
            Ok(text) => {
                self.described += 1;
                self.queue.push(Utterance {
                    text,
                    emotion: None,
                    priority: Priority::Normal,
                });
            }
            Err(message) => {
                self.vision_failures += 1;
                self.events.push(CommentaryEvent::VisionFailed {
                    frame_id: frame.id,
                    message,
                });
            }
        }
        Ok(())
    }

    /// Drain the next utterance in speak order.
    pub fn next_utterance(&mut self) -> Option<Utterance> {
        self.queue.pop()
    }

    pub fn vision_failures(&self) -> u64 {
        self.vision_failures
    }

    pub fn described(&self) -> u64 {
        self.described
    }

    pub fn queue_drops(&self) -> u64 {
        self.queue.drops()
    }

    pub fn events(&self) -> &[CommentaryEvent] {
        &self.events
    }
}

/// The planted commentator the tool adapter drives: one planted
/// response per frame id — commentary text, or a named vision
/// failure. A frame with no planted response fails by name (and
/// is counted by the mode like any vision failure).
struct PlantedCommentator {
    responses: BTreeMap<u64, Result<String, String>>,
}

impl VisionCommentator for PlantedCommentator {
    fn describe(&mut self, frame: &Frame) -> Result<String, String> {
        match self.responses.get(&frame.id) {
            Some(response) => response.clone(),
            None => Err(format!("no planted response for frame {}", frame.id)),
        }
    }
}

fn frame_from_json(value: &Value, index: usize) -> CommentaryResult<(Frame, u64)> {
    let field = |name: &str| {
        value.get(name).ok_or_else(|| {
            CommentaryError::BadArgs(format!("frames[{index}].{name}: expected a field"))
        })
    };
    let as_u64 = |name: &str| {
        field(name)?.as_u64().ok_or_else(|| {
            CommentaryError::BadArgs(format!(
                "frames[{index}].{name}: expected an unsigned integer"
            ))
        })
    };
    let frame = Frame {
        id: as_u64("id")?,
        width: u32::try_from(as_u64("width")?)
            .map_err(|_| CommentaryError::BadArgs(format!("frames[{index}].width: too large")))?,
        height: u32::try_from(as_u64("height")?)
            .map_err(|_| CommentaryError::BadArgs(format!("frames[{index}].height: too large")))?,
        content_hash: field("content_hash")?
            .as_str()
            .ok_or_else(|| {
                CommentaryError::BadArgs(format!("frames[{index}].content_hash: expected a string"))
            })?
            .to_string(),
    };
    Ok((frame, as_u64("at_ms")?))
}

/// Tool adapter (`meister_commentary_run`, Group 7 / assets),
/// shaped like `osf::decode_take` / `turn::replay_turn`: one
/// planted session document in — `{interval_ms, queue_capacity?,
/// frames, responses, ticks_ms?}` — the drained utterances, the
/// named events, and the counts out. Frames arrive at their
/// `at_ms`; ticks advance mode time (default: every frame's
/// `at_ms`, plus one closing tick a full interval after the last
/// frame). Nothing is stored; nothing is written.
pub fn run_commentary(args: &Value) -> Result<Value, String> {
    run_commentary_typed(args).map_err(|e| e.to_string())
}

fn run_commentary_typed(args: &Value) -> CommentaryResult<Value> {
    let interval_ms = args
        .get("interval_ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            CommentaryError::BadArgs("interval_ms: expected an unsigned integer".into())
        })?;
    let queue_capacity = match args.get("queue_capacity") {
        Some(value) => usize::try_from(value.as_u64().ok_or_else(|| {
            CommentaryError::BadArgs("queue_capacity: expected an unsigned integer".into())
        })?)
        .map_err(|_| CommentaryError::BadArgs("queue_capacity: too large".into()))?,
        None => DEFAULT_QUEUE_CAPACITY,
    };
    let frames_json = args
        .get("frames")
        .and_then(Value::as_array)
        .ok_or_else(|| CommentaryError::BadArgs("frames: expected an array".into()))?;
    if frames_json.len() > MAX_FRAMES {
        return Err(CommentaryError::BoundExceeded(format!(
            "frames is over the bound of {MAX_FRAMES}"
        )));
    }
    let mut frames: Vec<(Frame, u64)> = Vec::with_capacity(frames_json.len());
    for (index, value) in frames_json.iter().enumerate() {
        frames.push(frame_from_json(value, index)?);
    }
    frames.sort_by_key(|(_, at_ms)| *at_ms);

    let responses_json = args
        .get("responses")
        .and_then(Value::as_object)
        .ok_or_else(|| CommentaryError::BadArgs("responses: expected an object".into()))?;
    let mut responses: BTreeMap<u64, Result<String, String>> = BTreeMap::new();
    for (key, value) in responses_json {
        let frame_id: u64 = key.parse().map_err(|_| {
            CommentaryError::BadArgs(format!("responses key {key:?}: expected a frame id"))
        })?;
        let response = if let Some(text) = value.get("text").and_then(Value::as_str) {
            if text.chars().count() > MAX_TEXT_CHARS {
                return Err(CommentaryError::BoundExceeded(format!(
                    "responses.{key}.text is over the bound of {MAX_TEXT_CHARS} chars"
                )));
            }
            Ok(text.to_string())
        } else if let Some(message) = value.get("error").and_then(Value::as_str) {
            Err(message.to_string())
        } else {
            return Err(CommentaryError::BadArgs(format!(
                "responses.{key}: expected {{text}} or {{error}}"
            )));
        };
        responses.insert(frame_id, response);
    }

    let ticks: Vec<u64> = match args.get("ticks_ms") {
        Some(value) => {
            let raw = value
                .as_array()
                .ok_or_else(|| CommentaryError::BadArgs("ticks_ms: expected an array".into()))?;
            if raw.len() > MAX_TICKS {
                return Err(CommentaryError::BoundExceeded(format!(
                    "ticks_ms is over the bound of {MAX_TICKS}"
                )));
            }
            let mut ticks = Vec::with_capacity(raw.len());
            for (index, tick) in raw.iter().enumerate() {
                ticks.push(tick.as_u64().ok_or_else(|| {
                    CommentaryError::BadArgs(format!(
                        "ticks_ms[{index}]: expected an unsigned integer"
                    ))
                })?);
            }
            ticks.sort_unstable();
            ticks
        }
        None => {
            let mut ticks: Vec<u64> = frames.iter().map(|(_, at_ms)| *at_ms).collect();
            if let Some((_, last)) = frames.last() {
                ticks.push(last.saturating_add(interval_ms));
            }
            ticks
        }
    };

    let mut mode = CommentaryMode::new(
        PlantedCommentator { responses },
        interval_ms,
        queue_capacity,
    )?;
    let mut next_frame = 0usize;
    for tick in ticks {
        while next_frame < frames.len() && frames[next_frame].1 <= tick {
            mode.push_frame(frames[next_frame].0.clone());
            next_frame += 1;
        }
        mode.tick(tick)?;
    }

    let mut utterances = Vec::new();
    while let Some(utterance) = mode.next_utterance() {
        utterances.push(json!({
            "text": utterance.text,
            "emotion": utterance.emotion,
            "priority": utterance.priority.as_str(),
        }));
    }
    Ok(json!({
        "utterances": utterances,
        "described": mode.described(),
        "vision_failures": mode.vision_failures(),
        "queue_drops": mode.queue_drops(),
        "events": mode.events().iter().map(CommentaryEvent::to_json).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedCommentator {
        text: String,
    }

    impl VisionCommentator for FixedCommentator {
        fn describe(&mut self, _frame: &Frame) -> Result<String, String> {
            Ok(self.text.clone())
        }
    }

    struct FlakyCommentator {
        calls: u64,
        fail_on: u64,
    }

    impl VisionCommentator for FlakyCommentator {
        fn describe(&mut self, frame: &Frame) -> Result<String, String> {
            self.calls += 1;
            if self.calls == self.fail_on {
                Err("vision offline".into())
            } else {
                Ok(format!("frame {} in view", frame.id))
            }
        }
    }

    fn frame(id: u64) -> Frame {
        Frame {
            id,
            width: 1920,
            height: 1080,
            content_hash: format!("hash-{id}"),
        }
    }

    #[test]
    fn planted_frames_yield_commentary_at_the_cadence() {
        let mut mode = CommentaryMode::new(
            FixedCommentator {
                text: "the hero crosses the bridge".into(),
            },
            1_000,
            8,
        )
        .unwrap();
        mode.push_frame(frame(1));
        mode.tick(0).unwrap();
        // Inside the interval: no new commentary.
        mode.tick(999).unwrap();
        assert_eq!(mode.described(), 1);
        // A newer frame arrives; at the interval it is described.
        mode.push_frame(frame(2));
        mode.tick(1_000).unwrap();
        assert_eq!(mode.described(), 2);
        let first = mode.next_utterance().unwrap();
        assert_eq!(first.text, "the hero crosses the bridge");
        assert_eq!(first.priority, Priority::Normal);
        assert!(mode.next_utterance().is_some());
        assert!(mode.next_utterance().is_none());
        assert_eq!(mode.vision_failures(), 0);
    }

    #[test]
    fn speak_queue_pops_highest_priority_fifo_within() {
        let mut queue = SpeakQueue::new(8).unwrap();
        let say = |text: &str, priority| Utterance {
            text: text.into(),
            emotion: None,
            priority,
        };
        queue.push(say("idle", Priority::Low));
        queue.push(say("commentary", Priority::Normal));
        queue.push(say("reply one", Priority::High));
        queue.push(say("reply two", Priority::High));
        let order: Vec<String> = std::iter::from_fn(|| queue.pop()).map(|u| u.text).collect();
        assert_eq!(order, ["reply one", "reply two", "commentary", "idle"]);
    }

    #[test]
    fn tool_adapter_runs_a_planted_session() {
        let out = run_commentary(&json!({
            "interval_ms": 1000,
            "frames": [
                {"id": 1, "width": 1920, "height": 1080, "content_hash": "a", "at_ms": 0},
                {"id": 2, "width": 1920, "height": 1080, "content_hash": "b", "at_ms": 1000},
            ],
            "responses": {
                "1": {"text": "a quiet field"},
                "2": {"text": "a boss appears"},
            },
        }))
        .unwrap();
        assert_eq!(out["described"], 2);
        assert_eq!(out["vision_failures"], 0);
        let texts: Vec<&str> = out["utterances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["text"].as_str().unwrap())
            .collect();
        assert_eq!(texts, ["a quiet field", "a boss appears"]);
        assert_eq!(out["utterances"][0]["priority"], "normal");
    }

    // ---------- adversarial ----------

    #[test]
    fn vision_failure_mid_commentary_is_named_counted_and_contained() {
        let mut mode = CommentaryMode::new(
            FlakyCommentator {
                calls: 0,
                fail_on: 2,
            },
            500,
            8,
        )
        .unwrap();
        mode.push_frame(frame(1));
        mode.tick(0).unwrap();
        mode.push_frame(frame(2));
        mode.tick(500).unwrap();
        // The failure is an event, not an error of the mode.
        assert_eq!(mode.vision_failures(), 1);
        assert_eq!(mode.events().len(), 1);
        assert!(matches!(
            mode.events()[0],
            CommentaryEvent::VisionFailed { frame_id: 2, .. }
        ));
        // The mode continues: the next interval describes again.
        mode.push_frame(frame(3));
        mode.tick(1_000).unwrap();
        assert_eq!(mode.described(), 2);
        let texts: Vec<String> = std::iter::from_fn(|| mode.next_utterance())
            .map(|u| u.text)
            .collect();
        assert_eq!(texts, ["frame 1 in view", "frame 3 in view"]);
    }

    #[test]
    fn empty_frame_stream_is_quiet_not_an_error() {
        let mut mode = CommentaryMode::new(
            FixedCommentator {
                text: "never".into(),
            },
            100,
            4,
        )
        .unwrap();
        mode.tick(0).unwrap();
        mode.tick(10_000).unwrap();
        assert_eq!(mode.described(), 0);
        assert!(mode.next_utterance().is_none());
        let out = run_commentary(&json!({
            "interval_ms": 100,
            "frames": [],
            "responses": {},
        }))
        .unwrap();
        assert_eq!(out["described"], 0);
        assert_eq!(out["utterances"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn queue_overflow_drops_oldest_lowest_and_counts() {
        let mut queue = SpeakQueue::new(2).unwrap();
        let say = |text: &str, priority| Utterance {
            text: text.into(),
            emotion: None,
            priority,
        };
        assert_eq!(
            queue.push(say("idle one", Priority::Low)),
            PushOutcome::Queued
        );
        assert_eq!(
            queue.push(say("reply", Priority::High)),
            PushOutcome::Queued
        );
        // Full: the incoming Normal outranks the oldest Low.
        assert_eq!(
            queue.push(say("commentary", Priority::Normal)),
            PushOutcome::Queued
        );
        assert_eq!(queue.drops(), 1);
        // Full of higher priorities: an incoming Low drops itself.
        assert_eq!(
            queue.push(say("idle two", Priority::Low)),
            PushOutcome::Dropped
        );
        assert_eq!(queue.drops(), 2);
        let order: Vec<String> = std::iter::from_fn(|| queue.pop()).map(|u| u.text).collect();
        assert_eq!(order, ["reply", "commentary"]);
    }

    #[test]
    fn malformed_documents_and_time_are_refused_by_name() {
        let err = run_commentary(&json!({"frames": [], "responses": {}})).unwrap_err();
        assert!(err.contains("interval_ms"), "err: {err}");
        let err = run_commentary(&json!({
            "interval_ms": 0, "frames": [], "responses": {},
        }))
        .unwrap_err();
        assert!(err.contains("bound_exceeded"), "err: {err}");
        let err = run_commentary(&json!({
            "interval_ms": 100,
            "frames": [{"id": 1, "width": 640, "height": 480, "at_ms": 0}],
            "responses": {},
        }))
        .unwrap_err();
        assert!(err.contains("content_hash"), "err: {err}");
        let err = run_commentary(&json!({
            "interval_ms": 100,
            "frames": [],
            "responses": {"x": {"text": "hi"}},
        }))
        .unwrap_err();
        assert!(err.contains("frame id"), "err: {err}");

        let mut mode = CommentaryMode::new(FixedCommentator { text: "x".into() }, 100, 4).unwrap();
        mode.tick(500).unwrap();
        let err = mode.tick(499).unwrap_err();
        assert!(matches!(err, CommentaryError::NonMonotonicTime { .. }));
    }
}
