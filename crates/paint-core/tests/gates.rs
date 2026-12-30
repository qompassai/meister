//! Gates for paint-core: validation first, adversarial second.

use paint_core::{
    Value, build_spec, dump, freeze_hash, set_opacity, set_peak, set_seed, set_weight,
    standard_brushes, validate,
};

fn fixture() -> Value {
    build_spec(
        "charcoal",
        7,
        [10, 20, 30, 255],
        [6.0, 40.0],
        [58.0, 20.0],
        [64, 64],
    )
    .unwrap()
}

// ---------------- validation ----------------

#[test]
fn check_and_dump_valid_spec() {
    let spec = fixture();
    validate(&spec).unwrap();
    let summary = dump(&spec).unwrap();
    assert_eq!(summary["ops"][0]["brush"], "charcoal");
    assert_eq!(summary["ops"][0]["pieces"], 1);
    assert_eq!(summary["freeze_hash"], freeze_hash(&spec));
}

#[test]
fn brushes_table_has_eleven_rows() {
    let rows = standard_brushes();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 11);
    let charcoal = rows.iter().find(|b| b["name"] == "charcoal").unwrap();
    assert_eq!(charcoal["weight"], 0.35);
    assert_eq!(charcoal["scatter"], 1.5);
    assert_eq!(charcoal["spacing"], 0.03);
    let spray = rows.iter().find(|b| b["name"] == "spray").unwrap();
    assert_eq!(spray["type"], "spray");
    assert_eq!(spray["scatter"], 6.0);
    assert_eq!(spray["spacing"], 0.5);
}

#[test]
fn canonical_round_trip_byte_identical() {
    let spec = fixture();
    let bytes = paint_core::canonical_bytes(&spec);
    let back: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(paint_core::canonical_bytes(&back), bytes);
    assert_eq!(freeze_hash(&back), freeze_hash(&spec));
    assert_eq!(freeze_hash(&spec).len(), 64);
}

#[test]
fn edits_apply_and_change_hash() {
    let spec = fixture();
    let heavier = set_weight(&spec, 0, 0.9).unwrap();
    assert_eq!(heavier["ops"][0]["brush"]["weight"], 0.9);
    assert_ne!(freeze_hash(&heavier), freeze_hash(&spec));
    let reseeded = set_seed(&spec, 0, 1234).unwrap();
    assert_eq!(reseeded["ops"][0]["seed"], 1234);
    let peaked = set_peak(&spec, 0, 0.5).unwrap();
    assert_eq!(peaked["ops"][0]["pressure"]["peak"], 0.5);
    let faded = set_opacity(&spec, 0, 0.25).unwrap();
    assert_eq!(faded["ops"][0]["brush"]["opacity"], 0.25);
    // The original is untouched by every successful edit too.
    assert_eq!(spec["ops"][0]["brush"]["weight"], 0.35);
}

// ---------------- adversarial ----------------

#[test]
fn adv_refused_edits_mutate_nothing() {
    let spec = fixture();
    let before = paint_core::canonical_bytes(&spec);
    assert!(set_weight(&spec, 0, -1.0).is_err());
    assert!(set_weight(&spec, 0, f64::NAN).is_err());
    assert!(set_opacity(&spec, 0, 1.5).is_err());
    assert!(set_peak(&spec, 0, 2.0).is_err());
    assert!(
        set_weight(&spec, 9, 1.0).is_err(),
        "missing op index must refuse"
    );
    assert_eq!(
        paint_core::canonical_bytes(&spec),
        before,
        "refused edits must mutate nothing"
    );
}

#[test]
fn adv_out_of_range_curve_refused() {
    let mut spec = fixture();
    let mut table = vec![0.5f64; 257];
    table[3] = 7.0;
    spec["ops"][0]["pressure"] = serde_json::json!({ "model": "custom", "table": table });
    let e = validate(&spec).unwrap_err();
    assert!(e.to_string().contains("PRESSURE-CURVE"), "got {e}");
    // A short table refuses too.
    spec["ops"][0]["pressure"] = serde_json::json!({ "model": "custom", "table": [0.5, 0.5] });
    assert!(validate(&spec).is_err());
}

#[test]
fn adv_bad_format_and_shape_refused() {
    let mut spec = fixture();
    spec["format"] = serde_json::json!("lumen-paint/2");
    assert!(validate(&spec).unwrap_err().to_string().contains("FORMAT"));
    let mut spec = fixture();
    spec["ops"][0]["brush"]["type"] = serde_json::json!("airbrush");
    assert!(validate(&spec).is_err());
    let mut spec = fixture();
    spec["canvas"]["width"] = serde_json::json!(0);
    assert!(validate(&spec).is_err());
    // set-peak on a non-bump model refuses.
    let mut spec = fixture();
    spec["ops"][0]["pressure"] = serde_json::json!({ "model": "linear", "min": 0.0, "max": 1.0 });
    validate(&spec).unwrap();
    assert!(set_peak(&spec, 0, 0.5).is_err());
}

#[test]
fn adv_step_cap_refused() {
    let mut spec = fixture();
    spec["ops"][0]["brush"]["spacing"] = serde_json::json!(1e-9);
    spec["ops"][0]["pieces"] = serde_json::json!([
        { "kind": "line", "from": [0.0, 0.0], "to": [8000.0, 0.0], "pressure": 1.0 }
    ]);
    let e = validate(&spec).unwrap_err();
    assert!(e.to_string().contains("STEP-CAP"), "got {e}");
}
