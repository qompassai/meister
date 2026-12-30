//! Gates for meister's autorig surface: validation, inspection
//! and editing over a hand-authored lumen-autorig-report/1
//! fixture with known values. Half validation / half adversarial.

use autorig_core::*;

const FIXTURE: &str = r#"{
  "format": "lumen-autorig-report/1",
  "model": "Fixture",
  "canvas": [200, 160],
  "classifications": [
    {"layer": "face", "slot": "face", "variant": null, "group": "head", "group_guessed": false, "depth": 1.0, "physics": null, "fade": null, "split": false, "warning": null},
    {"layer": "front hair", "slot": "front hair", "variant": null, "group": "head", "group_guessed": false, "depth": 1.2, "physics": "hair", "fade": null, "split": false, "warning": null},
    {"layer": "sparkle", "slot": null, "variant": null, "group": "head", "group_guessed": true, "depth": 1.0, "physics": null, "fade": null, "split": false, "warning": "unknown layer 'sparkle' reported, not placed in a slot"}
  ],
  "parts": [
    {"id": "face", "slot": "face", "side": null, "group": "head", "depth": 1.0, "vertices": 120, "painted_cells": 30, "kept_cells": 30},
    {"id": "front_hair", "slot": "front hair", "side": null, "group": "head", "depth": 1.2, "vertices": 200, "painted_cells": 44, "kept_cells": 44}
  ],
  "anchors": {
    "face_box": [60, 50, 140, 130], "face_centroid": [100.0, 90.0],
    "eyes": [{"side": "L", "box_px": [75, 80, 95, 92], "iris_centroid": [86.0, 86.0], "closed_line_y": 87.44}],
    "mouth_box": [92, 112, 108, 120], "mouth_centroid": [100.0, 116.0],
    "neck_pivot": [100.0, 142.75], "body_pivot": [100.0, 160.0],
    "face_scale": 0.243243, "fallbacks": ["closed_line_from_eye_box_62_L"]
  },
  "strands": [
    {"part": "front_hair", "slot": "front hair", "root": [65.0, 12.0], "tip": [65.0, 60.0], "length_px": 48.0,
     "path": [[65.0, 12.0, 0.0], [65.0, 36.0, 0.5], [65.0, 60.0, 1.0]]}
  ],
  "outlines": [],
  "warnings": ["unknown layer 'sparkle' reported, not placed in a slot"],
  "total_vertices": 320,
  "spec_sha256": "00"
}"#;

#[test]
fn validation_check_and_inspect() {
    let doc = parse_report(FIXTURE).unwrap();
    assert_eq!(slots(&doc).len(), 3);
    assert_eq!(strands(&doc).len(), 1);
    let a = anchors(&doc).unwrap();
    assert_eq!(a["face_box"], serde_json::json!([60, 50, 140, 130]));
    assert_eq!(a["fallbacks"][0], "closed_line_from_eye_box_62_L");
    // Freeze hash is stable across a re-parse.
    let again = parse_report(FIXTURE).unwrap();
    assert_eq!(freeze_hash(&doc), freeze_hash(&again));
    assert_eq!(freeze_hash(&doc).len(), 64);
}

#[test]
fn validation_edits_apply() {
    let mut doc = parse_report(FIXTURE).unwrap();
    set_anchor(&mut doc, "iris_L", 87.5, 85.0).unwrap();
    assert_eq!(
        anchors(&doc).unwrap()["eyes"][0]["iris_centroid"],
        serde_json::json!([87.5, 85.0])
    );
    set_slot_depth(&mut doc, "front hair", 1.25).unwrap();
    assert_eq!(slots(&doc)[1]["depth"], serde_json::json!(1.25));
    assert_eq!(
        doc["parts"][1]["depth"],
        serde_json::json!(1.25),
        "parts carry the edit too"
    );
    validate(&doc).unwrap();
}

#[test]
fn adv_wrong_format_and_hidden_unknown_refused() {
    assert!(parse_report("{}").is_err());
    // An unknown layer whose warning was stripped: the surface
    // refuses a report that hides an unplaced layer.
    let hidden = FIXTURE.replace(
        "\"warning\": \"unknown layer 'sparkle' reported, not placed in a slot\"",
        "\"warning\": null",
    );
    assert!(parse_report(&hidden).is_err());
}

#[test]
fn adv_over_cap_and_bad_strand_refused() {
    let over = FIXTURE.replace("\"total_vertices\": 320", "\"total_vertices\": 70000");
    assert!(parse_report(&over).is_err(), "over the 65,000 vertex cap");
    let bad_u = FIXTURE.replace("[65.0, 36.0, 0.5]", "[65.0, 36.0, 1.5]");
    assert!(
        parse_report(&bad_u).is_err(),
        "along-parameter outside [0, 1]"
    );
}

#[test]
fn adv_refused_edits_mutate_nothing() {
    let mut doc = parse_report(FIXTURE).unwrap();
    let before = freeze_hash(&doc);
    assert!(set_anchor(&mut doc, "ear_tip", 1.0, 2.0).is_err());
    assert!(set_anchor(&mut doc, "face_centroid", -1.0, 2.0).is_err());
    assert!(set_slot_depth(&mut doc, "front hair", 2.5).is_err());
    assert!(set_slot_depth(&mut doc, "no_such_slot", 1.0).is_err());
    assert_eq!(
        freeze_hash(&doc),
        before,
        "refused edits changed the document"
    );
}
