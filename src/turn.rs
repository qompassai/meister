//! Companion turn pipeline and avatar drive backends (Group 7):
//! the AIRI shell mechanisms (VTuber grill item 9, meister leg),
//! re-derived in meister's idiom.
//!
//! Census basis: meister hosts no live avatar renderer, no LLM,
//! and no speech synthesis — those are lumen / rose / torori
//! surfaces. What meister does host is character surfaces it
//! authors, transforms, and dispatches: `avatar` (avatar-to-avatar
//! transfer), `osf` (face-parameter takes in `estate-faceparams/1`
//! shape), the sprite registry, and the `param_inject` emitter
//! (item 1), which freezes a drive profile a produced game ships.
//! Both mechanisms below therefore land as a pure document
//! transform in the shape of `avatar` / `osf`: no store, no record,
//! nothing written.
//!
//! (a) Driver abstraction: one [`CharacterCore`] — a name plus a
//! parameter vector in `estate-faceparams/1` shape — driven
//! through the single [`DriveBackend`] interface. Backends are
//! swappable behind that interface; the core never names a
//! backend and does not change when the backend does. Three
//! backends ship: `live2d` (Cubism parameter ids, direct),
//! `vrm` (expression/blendshape names, mapped, unmapped ids
//! reported by name), and `sprite` (a still-expression selection,
//! the tachie mode). A backend is a parameter-frame translator
//! for a downstream renderer, not a renderer: meister emits the
//! frame, the engine of record renders it.
//!
//! (b) Turn pipeline: hearing → thinking → speaking as a typed
//! event stream ([`TurnMachine`]). Each stage advances only in
//! order; an out-of-order advance is refused by name
//! (`out_of_order_stage`). Subscribers receive every event as it
//! is recorded; a subscriber that errors is dropped by name and
//! the turn continues — a disconnect is contained, never a hang
//! or a panic. A backend that errors at the speaking stage ends
//! the turn with a recorded `drive_failed` event and a named
//! `backend_failed` refusal; stages already recorded stand.
//! The pipeline stages caller-supplied text: hearing and thinking
//! are the caller's legs (ASR / LLM in a live shell), speaking is
//! the drive leg meister owns. No hearing, reasoning, or speech
//! engine is built here — that is the honest boundary of this
//! tree, named in the leg account's residual line.
//!
//! The tool adapter [`replay_turn`] replays one authored turn
//! document through the machine and one named backend, returning
//! the recorded event stream and the emitted frame — the
//! `meister_replay_check` shape applied to companion turns.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Value, json};

/// One character's drive state: a name plus the parameter vector
/// in `estate-faceparams/1` shape (parameter id → value).
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterCore {
    name: String,
    params: BTreeMap<String, f64>,
}

impl CharacterCore {
    pub fn new(name: &str, params: BTreeMap<String, f64>) -> Result<Self, TurnError> {
        if name.trim().is_empty() {
            return Err(TurnError::BadArgs(
                "character name must not be empty".into(),
            ));
        }
        for (id, value) in &params {
            if !value.is_finite() {
                return Err(TurnError::BadArgs(format!(
                    "parameter {id}: value must be finite"
                )));
            }
        }
        Ok(Self {
            name: name.to_string(),
            params,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn params(&self) -> &BTreeMap<String, f64> {
        &self.params
    }
}

/// The one drive interface. A backend translates the core's
/// parameter vector into its own frame shape; it never mutates
/// the core.
pub trait DriveBackend {
    fn backend_id(&self) -> &str;
    fn drive(&mut self, core: &CharacterCore) -> Result<Value, TurnError>;
}

fn params_json(params: &BTreeMap<String, f64>) -> Value {
    let mut map = serde_json::Map::new();
    for (id, value) in params {
        map.insert(id.clone(), json!(value));
    }
    Value::Object(map)
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

/// Live2D backend: the Cubism parameter ids pass through direct —
/// the vector is already in that vocabulary.
pub struct Live2dBackend;

impl DriveBackend for Live2dBackend {
    fn backend_id(&self) -> &str {
        "live2d"
    }
    fn drive(&mut self, core: &CharacterCore) -> Result<Value, TurnError> {
        Ok(json!({
            "format": "live2d-params/1",
            "backend": "live2d",
            "character": core.name(),
            "params": params_json(core.params()),
        }))
    }
}

/// VRM backend: standard ids mapped onto expression/blendshape
/// names. Eye openness inverts (openness 1 → blink 0); ids with
/// no VRM counterpart are reported in `unmapped`, never dropped
/// silently.
pub struct VrmBackend;

/// (standard id, vrm name, invert) — the whole mapping table.
const VRM_MAP: [(&str, &str, bool); 5] = [
    ("ParamEyeLOpen", "blinkLeft", true),
    ("ParamEyeROpen", "blinkRight", true),
    ("ParamMouthOpenY", "aa", false),
    ("ParamMouthForm", "oh", false),
    ("ParamCheek", "happy", false),
];

impl DriveBackend for VrmBackend {
    fn backend_id(&self) -> &str {
        "vrm"
    }
    fn drive(&mut self, core: &CharacterCore) -> Result<Value, TurnError> {
        let mut expressions = serde_json::Map::new();
        let mut unmapped = Vec::new();
        for (id, value) in core.params() {
            match VRM_MAP.iter().find(|(std_id, _, _)| std_id == id) {
                Some((_, vrm_name, invert)) => {
                    let mapped = if *invert { 1.0 - value } else { *value };
                    expressions.insert(vrm_name.to_string(), json!(clamp01(mapped)));
                }
                None => unmapped.push(id.clone()),
            }
        }
        Ok(json!({
            "format": "vrm-expressions/1",
            "backend": "vrm",
            "character": core.name(),
            "expressions": Value::Object(expressions),
            "unmapped": unmapped,
        }))
    }
}

/// Sprite backend (the still / tachie mode): the parameter vector
/// selects one still expression. Speaking outranks blink, blink
/// outranks neutral — the priority order is the whole rule.
pub struct SpriteBackend;

impl DriveBackend for SpriteBackend {
    fn backend_id(&self) -> &str {
        "sprite"
    }
    fn drive(&mut self, core: &CharacterCore) -> Result<Value, TurnError> {
        let get = |id: &str| core.params().get(id).copied();
        let expression = if get("ParamMouthOpenY").is_some_and(|v| v > 0.5) {
            "speaking"
        } else if get("ParamEyeLOpen").is_some_and(|v| v < 0.2)
            && get("ParamEyeROpen").is_some_and(|v| v < 0.2)
        {
            "blink"
        } else {
            "neutral"
        };
        Ok(json!({
            "format": "sprite-expression/1",
            "backend": "sprite",
            "character": core.name(),
            "expression": expression,
        }))
    }
}

/// A backend by its wire name; `None` for an unknown name.
pub fn backend_by_name(name: &str) -> Option<Box<dyn DriveBackend>> {
    match name {
        "live2d" => Some(Box::new(Live2dBackend)),
        "vrm" => Some(Box::new(VrmBackend)),
        "sprite" => Some(Box::new(SpriteBackend)),
        _ => None,
    }
}

/// The three turn stages, in the only order the machine accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Hearing,
    Thinking,
    Speaking,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Hearing => "hearing",
            Stage::Thinking => "thinking",
            Stage::Speaking => "speaking",
        }
    }
    fn next(self) -> Option<Stage> {
        match self {
            Stage::Hearing => Some(Stage::Thinking),
            Stage::Thinking => Some(Stage::Speaking),
            Stage::Speaking => None,
        }
    }
}

/// One recorded event in the turn stream.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnEvent {
    Heard { text: String },
    Thought { reply: String },
    Spoke { backend: String, frame: Value },
    DriveFailed { backend: String, message: String },
}

impl TurnEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            TurnEvent::Heard { .. } => "heard",
            TurnEvent::Thought { .. } => "thought",
            TurnEvent::Spoke { .. } => "spoke",
            TurnEvent::DriveFailed { .. } => "drive_failed",
        }
    }
    pub fn stage(&self) -> Stage {
        match self {
            TurnEvent::Heard { .. } => Stage::Hearing,
            TurnEvent::Thought { .. } => Stage::Thinking,
            TurnEvent::Spoke { .. } | TurnEvent::DriveFailed { .. } => Stage::Speaking,
        }
    }
    pub fn to_json(&self) -> Value {
        let stage = self.stage().name();
        let kind = self.kind();
        match self {
            TurnEvent::Heard { text } => json!({"stage": stage, "kind": kind, "text": text}),
            TurnEvent::Thought { reply } => {
                json!({"stage": stage, "kind": kind, "reply": reply})
            }
            TurnEvent::Spoke { backend, frame } => {
                json!({"stage": stage, "kind": kind, "backend": backend, "frame": frame})
            }
            TurnEvent::DriveFailed { backend, message } => {
                json!({"stage": stage, "kind": kind, "backend": backend, "message": message})
            }
        }
    }
}

/// A named refusal. Every failure of the pipeline or a backend is
/// one of these; nothing panics and nothing hangs.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnError {
    OutOfOrder { expected: Stage, got: Stage },
    BackendFailed { backend: String, message: String },
    UnknownBackend(String),
    BadArgs(String),
    TurnClosed,
    EmptyText { stage: Stage },
}

impl TurnError {
    pub fn code(&self) -> &'static str {
        match self {
            TurnError::OutOfOrder { .. } => "out_of_order_stage",
            TurnError::BackendFailed { .. } => "backend_failed",
            TurnError::UnknownBackend(_) => "unknown_backend",
            TurnError::BadArgs(_) => "bad_args",
            TurnError::TurnClosed => "turn_closed",
            TurnError::EmptyText { .. } => "empty_text",
        }
    }
}

impl fmt::Display for TurnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.code();
        match self {
            TurnError::OutOfOrder { expected, got } => write!(
                f,
                "{code}: expected {}, got {}",
                expected.name(),
                got.name()
            ),
            TurnError::BackendFailed { backend, message } => {
                write!(f, "{code}: backend {backend}: {message}")
            }
            TurnError::UnknownBackend(name) => {
                write!(f, "{code}: {name:?} (backends are live2d, vrm, sprite)")
            }
            TurnError::BadArgs(message) => write!(f, "{code}: {message}"),
            TurnError::TurnClosed => write!(f, "{code}: the turn has already ended"),
            TurnError::EmptyText { stage } => {
                write!(f, "{code}: {} text must not be empty", stage.name())
            }
        }
    }
}

impl std::error::Error for TurnError {}

/// One subscriber: a name and a sink. A sink that returns `Err`
/// has disconnected; the machine drops it by name and continues.
pub struct Subscriber {
    name: String,
    sink: Box<dyn FnMut(&TurnEvent) -> Result<(), String>>,
}

impl Subscriber {
    pub fn new(name: &str, sink: impl FnMut(&TurnEvent) -> Result<(), String> + 'static) -> Self {
        Self {
            name: name.to_string(),
            sink: Box::new(sink),
        }
    }
}

/// The staged turn machine. Stages advance hearing → thinking →
/// speaking, exactly once each, in order; the turn closes after
/// speaking (success or drive failure).
pub struct TurnMachine {
    next: Option<Stage>,
    closed: bool,
    events: Vec<TurnEvent>,
    subscribers: Vec<Subscriber>,
    dropped_subscribers: Vec<String>,
}

impl Default for TurnMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnMachine {
    pub fn new() -> Self {
        Self {
            next: Some(Stage::Hearing),
            closed: false,
            events: Vec::new(),
            subscribers: Vec::new(),
            dropped_subscribers: Vec::new(),
        }
    }

    pub fn subscribe(&mut self, subscriber: Subscriber) {
        self.subscribers.push(subscriber);
    }

    pub fn events(&self) -> &[TurnEvent] {
        &self.events
    }

    pub fn dropped_subscribers(&self) -> &[String] {
        &self.dropped_subscribers
    }

    fn expect(&self, stage: Stage) -> Result<(), TurnError> {
        if self.closed {
            return Err(TurnError::TurnClosed);
        }
        match self.next {
            Some(expected) if expected == stage => Ok(()),
            Some(expected) => Err(TurnError::OutOfOrder {
                expected,
                got: stage,
            }),
            None => Err(TurnError::TurnClosed),
        }
    }

    fn record(&mut self, event: TurnEvent) {
        self.events.push(event.clone());
        let mut i = 0;
        while i < self.subscribers.len() {
            if (self.subscribers[i].sink)(&event).is_err() {
                let dropped = self.subscribers.remove(i);
                self.dropped_subscribers.push(dropped.name);
            } else {
                i += 1;
            }
        }
    }

    fn advance(&mut self, stage: Stage) {
        self.next = stage.next();
        if self.next.is_none() {
            self.closed = true;
        }
    }

    pub fn hear(&mut self, text: &str) -> Result<(), TurnError> {
        self.expect(Stage::Hearing)?;
        if text.trim().is_empty() {
            return Err(TurnError::EmptyText {
                stage: Stage::Hearing,
            });
        }
        self.record(TurnEvent::Heard {
            text: text.to_string(),
        });
        self.advance(Stage::Hearing);
        Ok(())
    }

    pub fn think(&mut self, reply: &str) -> Result<(), TurnError> {
        self.expect(Stage::Thinking)?;
        if reply.trim().is_empty() {
            return Err(TurnError::EmptyText {
                stage: Stage::Thinking,
            });
        }
        self.record(TurnEvent::Thought {
            reply: reply.to_string(),
        });
        self.advance(Stage::Thinking);
        Ok(())
    }

    /// The speaking stage: drive the core through the backend.
    /// A backend error is contained — recorded as `drive_failed`,
    /// returned as `backend_failed`, and the turn closes with the
    /// earlier stages' events intact.
    pub fn speak(
        &mut self,
        backend: &mut dyn DriveBackend,
        core: &CharacterCore,
    ) -> Result<Value, TurnError> {
        self.expect(Stage::Speaking)?;
        let backend_id = backend.backend_id().to_string();
        match backend.drive(core) {
            Ok(frame) => {
                self.record(TurnEvent::Spoke {
                    backend: backend_id,
                    frame: frame.clone(),
                });
                self.advance(Stage::Speaking);
                Ok(frame)
            }
            Err(err) => {
                let message = err.to_string();
                self.record(TurnEvent::DriveFailed {
                    backend: backend_id.clone(),
                    message: message.clone(),
                });
                self.closed = true;
                self.next = None;
                Err(TurnError::BackendFailed {
                    backend: backend_id,
                    message,
                })
            }
        }
    }
}

fn core_from_json(value: &Value) -> Result<CharacterCore, TurnError> {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| TurnError::BadArgs("character.name: expected a string".into()))?;
    let params_obj = value
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(|| TurnError::BadArgs("character.params: expected an object".into()))?;
    let mut params = BTreeMap::new();
    for (id, raw) in params_obj {
        let number = raw.as_f64().ok_or_else(|| {
            TurnError::BadArgs(format!("character.params.{id}: expected a number"))
        })?;
        params.insert(id.clone(), number);
    }
    CharacterCore::new(name, params)
}

/// Tool adapter (`meister_turn_replay`, Group 7 / assets), shaped
/// like `avatar::transfer` / `osf::decode_take`: one document in —
/// `{backend, character, events}` — the recorded event stream and
/// the speaking stage's frame out. Events replay in document
/// order, so an out-of-order document is refused by name.
pub fn replay_turn(args: &Value) -> Result<Value, String> {
    replay_turn_typed(args).map_err(|e| e.to_string())
}

fn replay_turn_typed(args: &Value) -> Result<Value, TurnError> {
    let backend_name = args
        .get("backend")
        .and_then(Value::as_str)
        .ok_or_else(|| TurnError::BadArgs("backend: expected a string".into()))?;
    let mut backend = backend_by_name(backend_name)
        .ok_or_else(|| TurnError::UnknownBackend(backend_name.into()))?;
    let character = args
        .get("character")
        .ok_or_else(|| TurnError::BadArgs("character: expected an object".into()))?;
    let core = core_from_json(character)?;
    let events = args
        .get("events")
        .and_then(Value::as_array)
        .ok_or_else(|| TurnError::BadArgs("events: expected an array".into()))?;
    let mut machine = TurnMachine::new();
    // The recorded stream the tool returns is what a subscriber
    // actually receives, collected through the subscriber path
    // itself — not a second read of the machine's own record.
    let recorded: std::rc::Rc<std::cell::RefCell<Vec<Value>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink_recorded = std::rc::Rc::clone(&recorded);
    machine.subscribe(Subscriber::new("record", move |event| {
        sink_recorded.borrow_mut().push(event.to_json());
        Ok(())
    }));
    let mut frame = Value::Null;
    for (index, event) in events.iter().enumerate() {
        let stage = event.get("stage").and_then(Value::as_str).ok_or_else(|| {
            TurnError::BadArgs(format!("events[{index}].stage: expected a string"))
        })?;
        match stage {
            "hearing" => machine.hear(event_text(event, index, "text")?)?,
            "thinking" => machine.think(event_text(event, index, "text")?)?,
            "speaking" => {
                frame = machine.speak(backend.as_mut(), &core)?;
            }
            other => {
                return Err(TurnError::BadArgs(format!(
                    "events[{index}].stage: unknown stage {other:?} (stages are hearing, thinking, speaking)"
                )));
            }
        }
    }
    if recorded.borrow().len() != machine.events().len() {
        return Err(TurnError::BadArgs(
            "recorded stream disagrees with the machine record".into(),
        ));
    }
    Ok(json!({
        "backend": backend_name,
        "frame": frame,
        "events": recorded.borrow().clone(),
        "dropped_subscribers": machine.dropped_subscribers(),
    }))
}

fn event_text<'a>(event: &'a Value, index: usize, field: &str) -> Result<&'a str, TurnError> {
    event
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| TurnError::BadArgs(format!("events[{index}].{field}: expected a string")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn core() -> CharacterCore {
        let mut params = BTreeMap::new();
        params.insert("ParamAngleX".to_string(), 10.0);
        params.insert("ParamEyeLOpen".to_string(), 0.25);
        params.insert("ParamEyeROpen".to_string(), 1.0);
        params.insert("ParamMouthOpenY".to_string(), 0.5);
        CharacterCore::new("Test Character", params).unwrap()
    }

    struct FailingBackend;
    impl DriveBackend for FailingBackend {
        fn backend_id(&self) -> &str {
            "failing"
        }
        fn drive(&mut self, _core: &CharacterCore) -> Result<Value, TurnError> {
            Err(TurnError::BadArgs("planted drive failure".into()))
        }
    }

    /// (a) Two backends swap behind the one interface; the core
    /// is byte-identical before, between, and after.
    #[test]
    fn backends_swap_behind_one_interface_core_unchanged() {
        let core = core();
        let before = core.clone();
        let mut live2d = Live2dBackend;
        let frame = live2d.drive(&core).unwrap();
        assert_eq!(frame["format"], "live2d-params/1");
        assert_eq!(frame["params"]["ParamEyeLOpen"], 0.25);
        assert_eq!(core, before);
        let mut vrm = VrmBackend;
        let frame = vrm.drive(&core).unwrap();
        assert_eq!(frame["format"], "vrm-expressions/1");
        assert_eq!(frame["expressions"]["blinkLeft"], 0.75);
        assert_eq!(frame["expressions"]["aa"], 0.5);
        assert_eq!(frame["unmapped"], json!(["ParamAngleX"]));
        assert_eq!(core, before);
        let mut sprite = SpriteBackend;
        let frame = sprite.drive(&core).unwrap();
        assert_eq!(frame["expression"], "neutral");
        assert_eq!(core, before);
    }

    /// (b) A planted turn traverses every stage in order; the
    /// event stream is recorded and a subscriber sees the same
    /// stream in the same order.
    #[test]
    fn planted_turn_traverses_every_stage_in_order() {
        let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sink_seen = Rc::clone(&seen);
        let mut machine = TurnMachine::new();
        machine.subscribe(Subscriber::new("recorder", move |event| {
            sink_seen.borrow_mut().push(event.kind().to_string());
            Ok(())
        }));
        machine.hear("hello there").unwrap();
        machine.think("hello! nice to meet you").unwrap();
        let mut backend = Live2dBackend;
        let frame = machine.speak(&mut backend, &core()).unwrap();
        assert_eq!(frame["format"], "live2d-params/1");
        let kinds: Vec<&str> = machine.events().iter().map(TurnEvent::kind).collect();
        assert_eq!(kinds, ["heard", "thought", "spoke"]);
        let stages: Vec<&str> = machine.events().iter().map(|e| e.stage().name()).collect();
        assert_eq!(stages, ["hearing", "thinking", "speaking"]);
        assert_eq!(*seen.borrow(), ["heard", "thought", "spoke"]);
        assert!(machine.dropped_subscribers().is_empty());
    }

    /// Adversarial: a backend erroring mid-turn is contained —
    /// named `backend_failed`, the failure recorded, earlier
    /// stages intact, and the turn closed (no hang, no panic).
    #[test]
    fn backend_error_mid_turn_is_contained_and_named() {
        let mut machine = TurnMachine::new();
        machine.hear("hi").unwrap();
        machine.think("reply").unwrap();
        let mut backend = FailingBackend;
        let err = machine.speak(&mut backend, &core()).unwrap_err();
        assert_eq!(err.code(), "backend_failed");
        assert!(err.to_string().contains("failing"));
        let kinds: Vec<&str> = machine.events().iter().map(TurnEvent::kind).collect();
        assert_eq!(kinds, ["heard", "thought", "drive_failed"]);
        assert_eq!(machine.hear("again").unwrap_err(), TurnError::TurnClosed);
    }

    /// Adversarial: out-of-order stage advances are refused by
    /// name, at every boundary.
    #[test]
    fn out_of_order_stage_is_refused_by_name() {
        let mut machine = TurnMachine::new();
        let err = machine.think("too soon").unwrap_err();
        assert_eq!(err.code(), "out_of_order_stage");
        assert!(err.to_string().contains("expected hearing, got thinking"));
        let mut backend = Live2dBackend;
        let err = machine.speak(&mut backend, &core()).unwrap_err();
        assert_eq!(err.code(), "out_of_order_stage");
        machine.hear("hi").unwrap();
        let err = machine.hear("twice").unwrap_err();
        assert_eq!(err.code(), "out_of_order_stage");
    }

    /// Adversarial: a disconnecting subscriber is dropped by
    /// name and the turn completes for the remaining subscriber.
    #[test]
    fn disconnecting_subscriber_is_dropped_by_name() {
        let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sink_seen = Rc::clone(&seen);
        let mut machine = TurnMachine::new();
        machine.subscribe(Subscriber::new("flaky", |_event| {
            Err("connection closed".to_string())
        }));
        machine.subscribe(Subscriber::new("steady", move |event| {
            sink_seen.borrow_mut().push(event.kind().to_string());
            Ok(())
        }));
        machine.hear("hi").unwrap();
        machine.think("reply").unwrap();
        let mut backend = VrmBackend;
        machine.speak(&mut backend, &core()).unwrap();
        assert_eq!(machine.dropped_subscribers(), ["flaky"]);
        assert_eq!(*seen.borrow(), ["heard", "thought", "spoke"]);
    }

    /// The tool adapter: a planted document turn replays through
    /// the named backend; out-of-order and unknown-backend
    /// documents are refused by name.
    #[test]
    fn replay_turn_document_gates() {
        let doc = json!({
            "backend": "vrm",
            "character": {"name": "Test Character", "params": {"ParamEyeLOpen": 0.25, "ParamMouthOpenY": 0.5}},
            "events": [
                {"stage": "hearing", "text": "hello there"},
                {"stage": "thinking", "text": "hello!"},
                {"stage": "speaking"},
            ],
        });
        let out = replay_turn(&doc).unwrap();
        assert_eq!(out["frame"]["expressions"]["blinkLeft"], 0.75);
        let kinds: Vec<&str> = out["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["heard", "thought", "spoke"]);

        let mut bad = doc.clone();
        bad["events"] = json!([{"stage": "thinking", "text": "too soon"}]);
        let err = replay_turn(&bad).unwrap_err();
        assert!(err.contains("out_of_order_stage"), "got: {err}");

        let mut unknown = doc.clone();
        unknown["backend"] = json!("nope");
        let err = replay_turn(&unknown).unwrap_err();
        assert!(err.contains("unknown_backend"), "got: {err}");
    }
}
