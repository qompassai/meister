//! The document surface, gated on the shared conformance fixture
//! (`tests/fixtures/avatar_pair.json`). The same fixture bytes and
//! the same expectations run in meister's and ardor's adapter tests:
//! one core, one document, one set of numbers, three homes.
//!
//! Expectations are hand-derived from SPEC.md semantics:
//! - roots pair by path; `Body` pairs by path; `Hips` pairs by the
//!   unique-name fallback (`Armature/Hips` -> `Rig/Hips`).
//! - `Junk` (target-only, not rig-protected) is removed.
//! - `Anim`, `Armature`, `Cap` are created (report sorts the paths).
//! - transforms copy at every matched/created node (root, Hips,
//!   Body, Anim, Armature, Cap): 6. `Rig` is unmatched, untouched.
//! - components copy: Body's paired skinned renderer, Cap's created
//!   mesh renderer (created node, no source-base geometry on its
//!   source node), Anim's created animator: 3.
//! - renderer pass touches Body and Cap: 2. Blendshape weights copy
//!   by name into the target mesh's [Blink, Smile] order: [20, 80].
//! - the Hips path remap is non-identity, so controller adaptation
//!   fires: the wave clip is cloned first (binding remapped to
//!   `Rig/Hips`), then the FX controller.
//! - armature scales 1 vs 100 trip the scale diagnosis at ratio 100.

use avatar_transfer_core::document::{DocumentError, run_transfer_document};
use serde_json::{Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/avatar_pair.json"))
        .expect("the conformance fixture parses")
}

fn node_by_name<'a>(avatar: &'a Value, name: &str) -> &'a Value {
    avatar["nodes"]
        .as_array()
        .expect("nodes array")
        .iter()
        .find(|n| n["name"] == json!(name))
        .expect("node present")
}

#[test]
fn document_transfer_matches_the_shared_expectations() {
    let out = run_transfer_document(&fixture()).expect("the fixture transfers");
    let report = &out["report"];

    assert_eq!(report["transforms_copied"], json!(6));
    assert_eq!(report["components_copied"], json!(3));
    assert_eq!(report["components_removed"], json!(0));
    assert_eq!(report["renderers_updated"], json!(2));
    assert_eq!(report["blendshape_weights_copied"], json!(2));
    assert_eq!(report["missing_removed"], json!(0));
    assert_eq!(report["missing_counted"], json!(0));
    assert_eq!(report["created_nodes"], json!(["Anim", "Armature", "Cap"]));
    assert_eq!(report["deleted_nodes"], json!(["Junk"]));
    assert_eq!(
        report["produced_assets"],
        json!([
            "Assets/AvatarDataTransfer/TgtAvatar/wave_ADT.anim",
            "Assets/AvatarDataTransfer/TgtAvatar/FX_ADT.controller"
        ])
    );
    assert_eq!(
        report["scale_diagnosis"],
        json!({ "source_scale_x": 1.0, "target_scale_x": 100.0, "ratio": 100.0 })
    );

    let target = &out["target"];
    // Junk is tombstoned in the arena.
    assert_eq!(target["nodes"][4], Value::Null);
    // Body: weights copied by name into [Blink, Smile] order;
    // materials taken from the source renderer.
    let body = node_by_name(target, "Body");
    assert_eq!(body["components"][0]["blend_weights"], json!([20.0, 80.0]));
    assert_eq!(body["components"][0]["materials"], json!([7]));
    // Hips rides the name fallback: its transform is the source's.
    let hips = node_by_name(target, "Hips");
    assert_eq!(hips["position"], json!([0.0, 1.0, 0.0]));
    // Cap was created with its mesh renderer and materials.
    let cap = node_by_name(target, "Cap");
    assert_eq!(cap["components"][0]["kind"], json!("mesh_renderer"));
    assert_eq!(cap["components"][0]["materials"], json!([9]));
    // Anim's animator now points at the adapted controller clone.
    let anim = node_by_name(target, "Anim");
    assert_eq!(anim["components"][0]["controller"], json!(1));

    let assets = &out["assets"];
    assert_eq!(assets["controllers"].as_array().map(Vec::len), Some(2));
    assert_eq!(assets["clips"].as_array().map(Vec::len), Some(2));
    assert_eq!(assets["controllers"][1]["name"], json!("FX_ADT"));
    let adapted_clip = &assets["clips"][1];
    assert_eq!(adapted_clip["name"], json!("wave_ADT"));
    assert_eq!(adapted_clip["bindings"][0]["path"], json!("Rig/Hips"));
    assert_eq!(adapted_clip["bindings"][1]["path"], json!("Cap"));
}

#[test]
fn document_round_trips_through_the_binding() {
    // Parse and re-render without transferring: the arena, assets,
    // and values survive the round trip byte-for-value.
    let doc = fixture();
    let assets = avatar_transfer_core::document::assets_from_json(&doc["assets"]).unwrap();
    assert_eq!(
        avatar_transfer_core::document::assets_to_json(&assets),
        doc["assets"]
    );
    let source = avatar_transfer_core::document::avatar_from_json(&doc["source"]).unwrap();
    assert_eq!(
        avatar_transfer_core::document::avatar_to_json(&source),
        doc["source"]
    );
}

#[test]
fn malformed_documents_are_refused_by_name() {
    // Unknown keys are refused, never silently defaulted.
    let mut doc = fixture();
    doc["source"]["nodes"][0]["bogus"] = json!(1);
    let err = run_transfer_document(&doc).unwrap_err();
    assert!(
        matches!(err, DocumentError(ref m) if m.contains("unknown key")),
        "unexpected error: {err}"
    );

    // A root that names no live node is refused.
    let mut doc = fixture();
    doc["target"]["root"] = json!(99);
    assert!(run_transfer_document(&doc).is_err());

    // A missing half of the pair is refused.
    let mut doc = fixture();
    doc.as_object_mut().unwrap().remove("source");
    assert!(run_transfer_document(&doc).is_err());
}
