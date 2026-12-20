//! Phase-1 gates for `cinematic-core` (SPEC §9): twin-run
//! byte-identity, freeze recompute, every `CINE-*` refusal reached
//! by a named case (the planted controls), eval determinism, and
//! segment behaviour with hand-computed expected values.

use cinematic_core::{
    canonical_hash, evaluate, freeze_document, manifest_document, serialize_canonical, validate,
};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("fixture readable");
    serde_json::from_str(&text).expect("fixture parses")
}

fn parity() -> Value {
    fixture("parity-shot.json")
}

fn code_of(doc: &Value) -> &'static str {
    validate(doc).expect_err("document must refuse").code
}

/// Minimal valid working shot: one setup, keys at frames 0 and 10
/// moving position x 0 -> 10 and fov 40 -> 50, one cut at 0.
fn base_doc(mode: &str) -> Value {
    json!({
        "format": "cinematic-shot/1",
        "title": "test shot (mechanism only)",
        "rate": {"num": 24, "den": 1},
        "frames": {"start": 0, "end": 48},
        "source": {
            "kind": "clip",
            "format": "torogao-motion-clip/2",
            "freeze": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "document": {
                "format": "torogao-motion-clip/2",
                "fixture": true,
                "rig": "synthetic-fixture-rig/0",
                "freeze": {"hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
            }
        },
        "setups": {
            "only": {"keys": [
                {"frame": 0, "position": [0.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0], "fov_deg": 40.0, "tangent": mode},
                {"frame": 10, "position": [10.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0], "fov_deg": 50.0, "tangent": mode}
            ]}
        },
        "cuts": [{"frame": 0, "setup": "only"}],
        "sound_slots": [],
        "render": {"width": 640, "height": 640, "contract": "phone-mp4/1"}
    })
}

// --- Twin-run and freeze gates -------------------------------------

#[test]
fn twin_freeze_is_byte_identical() {
    let a = freeze_document(&parity()).expect("parity freezes");
    let b = freeze_document(&parity()).expect("parity freezes");
    assert_eq!(serialize_canonical(&a), serialize_canonical(&b));
}

#[test]
fn frozen_hash_recomputes() {
    let frozen = freeze_document(&parity()).expect("parity freezes");
    let declared = frozen["freeze"]["hash"].as_str().expect("hash present");
    assert_eq!(declared, canonical_hash(&frozen));
    validate(&frozen).expect("frozen document validates");
}

#[test]
fn freeze_is_idempotent_on_a_frozen_document() {
    let once = freeze_document(&parity()).expect("freezes");
    let twice = freeze_document(&once).expect("refreezes");
    assert_eq!(serialize_canonical(&once), serialize_canonical(&twice));
}

#[test]
fn manifest_twin_run_is_byte_identical() {
    let a = manifest_document(&parity()).expect("manifest builds");
    let b = manifest_document(&parity()).expect("manifest builds");
    assert_eq!(serialize_canonical(&a), serialize_canonical(&b));
    assert_eq!(a["entries"].as_array().expect("entries").len(), 48);
    // The manifest hash also recomputes over its canonical form.
    assert_eq!(
        a["freeze"]["hash"].as_str().expect("hash"),
        canonical_hash(&a)
    );
}

#[test]
fn manifest_references_source_by_kind_and_freeze_only() {
    let m = manifest_document(&parity()).expect("manifest builds");
    assert_eq!(m["source"]["kind"], json!("clip"));
    assert_eq!(
        m["source"]["freeze"],
        json!("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );
    assert!(m["source"].get("document").is_none());
}

// --- Planted controls and every CINE-* refusal ---------------------

#[test]
fn control_fov_trips_camera_fov() {
    assert_eq!(code_of(&fixture("control-fov.json")), "CINE-CAMERA-FOV");
}

#[test]
fn control_slot_trips_slot_state() {
    assert_eq!(code_of(&fixture("control-slot.json")), "CINE-SLOT-STATE");
}

#[test]
fn refusal_format() {
    let mut doc = parity();
    doc["format"] = json!("cinematic-shot/2");
    assert_eq!(code_of(&doc), "CINE-FORMAT");
}

#[test]
fn refusal_range() {
    let mut doc = base_doc("linear");
    doc["frames"] = json!({"start": 10, "end": 10});
    assert_eq!(code_of(&doc), "CINE-RANGE");
    let mut over = base_doc("linear");
    over["frames"] = json!({"start": 0, "end": 36001});
    // Keys/cuts fall outside first? No: range is checked before them.
    assert_eq!(code_of(&over), "CINE-RANGE");
}

#[test]
fn refusal_source_kind() {
    let mut doc = base_doc("linear");
    doc["source"]["format"] = json!("torogao-paired-scene/1");
    assert_eq!(code_of(&doc), "CINE-SOURCE-KIND");
}

#[test]
fn refusal_source_format() {
    let mut doc = base_doc("linear");
    doc["source"]["document"]["format"] = json!("some-other-format/9");
    assert_eq!(code_of(&doc), "CINE-SOURCE-FORMAT");
}

#[test]
fn hard_decimal_leaf_survives_freeze_reparse_recheck() {
    // Regression for Defect D2 (2026-12-02): a 17-significant-digit
    // decimal leaf in the embedded source document (the class found
    // in the real paired scene's clip channels) must survive
    // freeze -> serialise -> reparse -> re-check. Without
    // serde_json's `float_roundtrip` feature the default parser
    // lands 1 ulp away on reparse and the frozen document refuses
    // CINE-FREEZE-MISMATCH.
    let mut doc = base_doc("linear");
    doc["source"]["document"]["probe"] = json!(-4.4638367792237764e-08);
    let frozen = freeze_document(&doc).expect("freezes");
    let text = serialize_canonical(&frozen);
    assert!(
        text.contains("-4.4638367792237764e-8") || text.contains("-4.4638367792237764e-08"),
        "serialised leaf keeps its hard decimal form: {text}"
    );
    let reparsed: Value = serde_json::from_str(&text).expect("frozen document reparses");
    assert_eq!(canonical_hash(&reparsed), canonical_hash(&frozen));
    validate(&reparsed).expect("reparsed frozen document re-checks");
}

#[test]
fn source_freeze_sha256_only_passes() {
    // Regression for Defect D1 (2026-12-02): a source document
    // whose freeze block carries `sha256` only (the
    // torogao-paired-scene/1 shape) passes the source check.
    let mut doc = base_doc("linear");
    let hash = doc["source"]["document"]["freeze"]["hash"]
        .as_str()
        .expect("hash present")
        .to_string();
    doc["source"]["document"]["freeze"] = json!({"sha256": hash});
    validate(&doc).expect("sha256-only source freeze passes");
    // Both present and agreeing also passes.
    let mut both = doc.clone();
    let hash2 = both["source"]["freeze"]
        .as_str()
        .expect("declared")
        .to_string();
    both["source"]["document"]["freeze"] = json!({"hash": hash2, "sha256": hash2});
    validate(&both).expect("agreeing hash+sha256 passes");
    // Both present but disagreeing refuses by name.
    let mut disagree = both.clone();
    disagree["source"]["document"]["freeze"]["sha256"] = json!("0".repeat(64));
    assert_eq!(code_of(&disagree), "CINE-SOURCE-FREEZE");
}

#[test]
fn refusal_source_freeze() {
    let mut doc = base_doc("linear");
    doc["source"]["document"]["freeze"]["hash"] = json!("0".repeat(64));
    assert_eq!(code_of(&doc), "CINE-SOURCE-FREEZE");
}

#[test]
fn refusal_camera_volume() {
    let mut doc = base_doc("linear");
    doc["setups"]["only"]["keys"][0]["position"] = json!([51.0, 0.0, 0.0]);
    assert_eq!(code_of(&doc), "CINE-CAMERA-VOLUME");
}

#[test]
fn refusal_camera_frame() {
    let mut doc = base_doc("linear");
    doc["setups"]["only"]["keys"][1]["frame"] = json!(48);
    assert_eq!(code_of(&doc), "CINE-CAMERA-FRAME");
    let mut dup = base_doc("linear");
    dup["setups"]["only"]["keys"][1]["frame"] = json!(0);
    assert_eq!(code_of(&dup), "CINE-CAMERA-FRAME");
}

#[test]
fn refusal_cut_setup() {
    let mut doc = base_doc("linear");
    doc["cuts"][0]["setup"] = json!("no-such-setup");
    assert_eq!(code_of(&doc), "CINE-CUT-SETUP");
    // First cut not at frames.start.
    let mut late = parity();
    late["cuts"][0]["frame"] = json!(1);
    assert_eq!(code_of(&late), "CINE-CUT-SETUP");
}

#[test]
fn refusal_slot_category() {
    let mut doc = base_doc("linear");
    doc["sound_slots"] = json!([{
        "name": "s", "frames": {"start": 0, "end": 10},
        "category": "SX-99", "expression_state": null, "mode": "loop"
    }]);
    assert_eq!(code_of(&doc), "CINE-SLOT-CATEGORY");
}

#[test]
fn refusal_slot_state_required() {
    let mut doc = base_doc("linear");
    doc["sound_slots"] = json!([{
        "name": "s", "frames": {"start": 0, "end": 10},
        "category": "SX-03", "expression_state": null, "mode": "one-shot"
    }]);
    assert_eq!(code_of(&doc), "CINE-SLOT-STATE-REQUIRED");
}

#[test]
fn refusal_slot_frame() {
    let mut doc = base_doc("linear");
    doc["sound_slots"] = json!([{
        "name": "s", "frames": {"start": 40, "end": 49},
        "category": "SX-12", "expression_state": null, "mode": "loop"
    }]);
    assert_eq!(code_of(&doc), "CINE-SLOT-FRAME");
}

#[test]
fn refusal_slot_name() {
    let mut doc = base_doc("linear");
    let slot = json!({
        "name": "s", "frames": {"start": 0, "end": 10},
        "category": "SX-12", "expression_state": null, "mode": "loop"
    });
    doc["sound_slots"] = json!([slot.clone(), slot]);
    assert_eq!(code_of(&doc), "CINE-SLOT-NAME");
}

#[test]
fn refusal_render() {
    let mut doc = base_doc("linear");
    doc["render"]["width"] = json!(641);
    assert_eq!(code_of(&doc), "CINE-RENDER");
}

#[test]
fn refusal_freeze_mismatch() {
    let mut frozen = freeze_document(&parity()).expect("freezes");
    frozen["title"] = json!("tampered after freeze");
    assert_eq!(code_of(&frozen), "CINE-FREEZE-MISMATCH");
}

#[test]
fn refusal_limit() {
    let mut doc = base_doc("linear");
    let setup = doc["setups"]["only"].clone();
    let mut setups = serde_json::Map::new();
    for i in 0..17 {
        setups.insert(format!("s{i:02}"), setup.clone());
    }
    doc["setups"] = Value::Object(setups);
    assert_eq!(code_of(&doc), "CINE-LIMIT");
}

// --- Evaluation -----------------------------------------------------

#[test]
fn eval_is_deterministic() {
    let doc = parity();
    let a = evaluate(&doc, 30).expect("evaluates");
    let b = evaluate(&doc, 30).expect("evaluates");
    assert_eq!(a, b);
    assert_eq!(a.setup, "close-move");
    let frozen = freeze_document(&doc).expect("freezes");
    assert_eq!(a, evaluate(&frozen, 30).expect("evaluates frozen"));
}

#[test]
fn eval_out_of_range_refuses_range() {
    let doc = base_doc("linear");
    assert_eq!(
        evaluate(&doc, 48).expect_err("out of range").code,
        "CINE-RANGE"
    );
}

#[test]
fn linear_segment_midpoint_is_hand_computed() {
    // Keys: x 0 -> 10, fov 40 -> 50 over frames 0..10, linear.
    // Frame 5 is the exact midpoint: x = 5, fov = 45.
    let doc = base_doc("linear");
    let state = evaluate(&doc, 5).expect("evaluates");
    assert_eq!(state.position, [5.0, 0.0, 0.0]);
    assert_eq!(state.fov_deg, 45.0);
    // Endpoints reproduce the keys exactly.
    assert_eq!(evaluate(&doc, 0).expect("evaluates").position[0], 0.0);
    assert_eq!(evaluate(&doc, 10).expect("evaluates").position[0], 10.0);
}

#[test]
fn step_segment_holds_until_the_next_key() {
    let doc = base_doc("step");
    assert_eq!(evaluate(&doc, 0).expect("evaluates").position[0], 0.0);
    assert_eq!(evaluate(&doc, 5).expect("evaluates").position[0], 0.0);
    assert_eq!(evaluate(&doc, 9).expect("evaluates").position[0], 0.0);
    assert_eq!(evaluate(&doc, 10).expect("evaluates").position[0], 10.0);
    assert_eq!(evaluate(&doc, 5).expect("evaluates").fov_deg, 40.0);
}

#[test]
fn smooth_segment_hits_keys_and_hand_computed_midpoint() {
    // Three keys x = 0, 10, 20 at frames 0, 10, 20 (smooth).
    // Catmull-Rom derivative at every key is (20-0)/20 = 1/frame
    // (one-sided at the endpoints, also 1), so segment 0 is the
    // Hermite with m0 = m1 = 1: at u = 0.5 it is exactly 5.
    let mut doc = base_doc("smooth");
    doc["setups"]["only"]["keys"] = json!([
        {"frame": 0, "position": [0.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0], "fov_deg": 40.0, "tangent": "smooth"},
        {"frame": 10, "position": [10.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0], "fov_deg": 40.0, "tangent": "smooth"},
        {"frame": 20, "position": [20.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0], "fov_deg": 40.0, "tangent": "smooth"}
    ]);
    assert_eq!(evaluate(&doc, 10).expect("evaluates").position[0], 10.0);
    let mid = evaluate(&doc, 5).expect("evaluates").position[0];
    assert!((mid - 5.0).abs() < 1e-9, "smooth midpoint {mid} != 5");
    // The frozen form evaluates identically to the working form.
    let frozen = freeze_document(&doc).expect("freezes");
    assert_eq!(
        evaluate(&frozen, 5).expect("evaluates frozen"),
        evaluate(&doc, 5).expect("evaluates")
    );
}

#[test]
fn camera_holds_nearest_key_outside_the_key_span() {
    let mut doc = base_doc("linear");
    doc["setups"]["only"]["keys"][0]["frame"] = json!(4);
    doc["setups"]["only"]["keys"][0]["position"] = json!([2.0, 0.0, 0.0]);
    // Before the first key (frame 0 < 4): hold the first key.
    assert_eq!(evaluate(&doc, 0).expect("evaluates").position[0], 2.0);
    // After the last key (frame 20 > 10): hold the last key.
    assert_eq!(evaluate(&doc, 20).expect("evaluates").position[0], 10.0);
}

#[test]
fn cut_switches_the_active_setup() {
    let doc = parity();
    assert_eq!(evaluate(&doc, 0).expect("evaluates").setup, "wide-push");
    assert_eq!(evaluate(&doc, 23).expect("evaluates").setup, "wide-push");
    assert_eq!(evaluate(&doc, 24).expect("evaluates").setup, "close-move");
}
