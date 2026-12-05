//! T5b `.mcsg` reader gates (PART-A-SPIKE §3): HSurface census
//! against the feasibility report's hand count, synthetic
//! calibration gates pinning the `s` = full-size convention,
//! boolean/blend folding, round-trip determinism, and the
//! planted-error controls (malformed → Err not panic; chr-only →
//! Err naming the shape; mixed mappable + unmappable → Ok with
//! the unmapped stroke recorded loudly).

use sdf_core::eval::eval;
use sdf_core::mcsg::{map_document, parse_document, McsgDoc};
use sdf_core::spec::Node;
use sdf_core::vec3::Vec3;
use std::collections::HashMap;

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn doc(text: &str) -> McsgDoc {
    parse_document(text).expect("test document parses")
}

fn map(text: &str) -> sdf_core::mcsg::MapOutcome {
    map_document(&doc(text)).expect("test document maps")
}

/// Compare a mapped spec against a hand-built kernel tree at
/// sample points (distance and material), tolerance 1e-9.
fn assert_same_field(spec: &Node, hand: &Node, points: &[Vec3]) {
    for p in points {
        let (d1, m1) = eval(spec, *p);
        let (d2, m2) = eval(hand, *p);
        assert!(
            (d1 - d2).abs() <= 1e-9 && m1 == m2,
            "at {:?}: mapped ({}, {}) vs hand-built ({}, {})",
            p,
            d1,
            m1,
            d2,
            m2
        );
    }
}

const SAMPLE_POINTS: &[Vec3] = &[
    Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    Vec3 { x: 1.0, y: 0.0, z: 0.0 },
    Vec3 { x: 0.0, y: 2.0, z: 0.0 },
    Vec3 { x: 0.0, y: 0.0, z: 3.0 },
    Vec3 { x: 0.5, y: -0.5, z: 0.25 },
    Vec3 { x: -2.0, y: 1.0, z: -1.0 },
    Vec3 { x: 3.0, y: 3.0, z: 3.0 },
    Vec3 { x: 0.3, y: 0.4, z: -2.0 },
];

// ---------------------------------------------------------------------------
// Gate 1: HSurface census (feasibility report's hand count)
// ---------------------------------------------------------------------------

#[test]
fn gate_hsurface_census() {
    let text = include_str!("fixtures/HSurface.mcsg");
    let parsed = doc(text);
    assert_eq!(parsed.groups.len(), 1, "HSurface has exactly 1 group");
    assert_eq!(parsed.stroke_count(), 55, "HSurface has 55 strokes");
    let mut census: HashMap<&str, usize> = HashMap::new();
    for stroke in &parsed.groups[0] {
        *census.entry(stroke.shape()).or_insert(0) += 1;
    }
    let expected: HashMap<&str, usize> = [
        ("cylinder", 22),
        ("line", 14),
        ("polygon", 8),
        ("bezier", 5),
        ("sphere", 4),
        ("jt", 1),
        ("cube", 1),
    ]
    .into_iter()
    .collect();
    assert_eq!(census, expected, "per-shape census must match the hand count");
    // The 2022 file's other sections are skipped, by name.
    assert_eq!(parsed.skipped_sections, vec!["object", "palette"]);
    println!("HSurface unknown keys tolerated: {}", parsed.unknown_keys);

    // The whole document maps (it has mappable geometry), loudly.
    let outcome = map_document(&parsed).expect("HSurface maps");
    println!(
        "HSurface import: strokes={} mapped={} unmapped={}",
        parsed.stroke_count(),
        outcome.mapped,
        outcome.unmapped.len()
    );
    for (shape, reason) in &outcome.unmapped {
        println!("  unmapped {}: {}", shape, reason);
    }
    assert!(outcome.mapped > 0);
    assert_eq!(outcome.mapped + outcome.unmapped.len(), 55);
}

// Gate 1b: every usable zoo fixture on this seat parses or is
// named. The zoo seats live on primo; when they are absent the
// test reports that and passes (the HSurface gate above is the
// hard sample gate).
#[test]
fn gate_zoo_parse_census() {
    let home = std::env::var("HOME").unwrap_or_default();
    let roots = [
        format!("{}/.local/share/pax/mcsg-research-20261205/samples", home),
        format!("{}/.local/share/pax/magicacsg-zoo-20261205/zoo/mcsg", home),
    ];
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().map_or(false, |e| e == "mcsg") {
                    out.push(path);
                }
            }
        }
    }
    for root in &roots {
        walk(std::path::Path::new(root), &mut files);
    }
    files.sort();
    if files.is_empty() {
        println!("zoo seats absent on this machine — no zoo fixtures to parse");
        return;
    }
    let mut parsed_ok = 0usize;
    for file in &files {
        let text = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("cannot read {:?}: {}", file, e));
        match parse_document(&text) {
            Ok(d) => {
                parsed_ok += 1;
                println!("zoo ok: {:?} ({} strokes)", file, d.stroke_count());
            }
            Err(e) => println!("zoo FAIL: {:?}: {}", file, e),
        }
    }
    println!("zoo census: parsed {}/{}", parsed_ok, files.len());
}

// ---------------------------------------------------------------------------
// Gate 2: synthetic calibration — s = full size per axis
// ---------------------------------------------------------------------------

#[test]
fn gate_synthetic_cube_sphere_cylinder() {
    // Cube: s = "2 4 6" → half extents (1, 2, 3).
    let out = map(
        r#""csg" : [ [ { "type": "cube" "rgb": "10 20 30"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 4 6" } ] ]"#,
    );
    assert_eq!(out.mapped, 1);
    assert_same_field(&out.spec, &Node::box3(v(1.0, 2.0, 3.0), 1), SAMPLE_POINTS);

    // Sphere: s = "4 4 4" → radius 2 (full size = diameter).
    let out = map(
        r#""csg" : [ [ { "type": "sphere" "rgb": "10 20 30"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "4 4 4" } ] ]"#,
    );
    assert_same_field(&out.spec, &Node::sphere(2.0, 1), SAMPLE_POINTS);

    // Cylinder: s = "2 2 6" → radius 1, height 6 along local Z.
    let out = map(
        r#""csg" : [ [ { "type": "cylinder" "rgb": "10 20 30"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 6" } ] ]"#,
    );
    assert_same_field(
        &out.spec,
        &Node::cylinder(v(0.0, 0.0, -3.0), v(0.0, 0.0, 3.0), 1.0, 1),
        SAMPLE_POINTS,
    );
}

#[test]
fn gate_synthetic_rotation_and_translation() {
    // Cube s = "2 1 1" rotated +90° about Z (row-major matrix) and
    // translated by (10, 0, 0): the mapped field must equal the
    // hand-built Translate ∘ Rotate ∘ Box tree. This pins both the
    // row-major reading of `r` and the wrapper direction.
    let out = map(
        r#""csg" : [ [ { "type": "cube" "rgb": "10 20 30"
        "r": "0 -1 0 1 0 0 0 0 1" "t": "10 0 0" "s": "2 1 1" } ] ]"#,
    );
    let hand = Node::translate(
        v(10.0, 0.0, 0.0),
        Node::Rotate {
            axis: v(0.0, 0.0, 1.0),
            angle: std::f64::consts::FRAC_PI_2,
            child: Box::new(Node::box3(v(1.0, 0.5, 0.5), 1)),
        },
    );
    let points: Vec<Vec3> = SAMPLE_POINTS
        .iter()
        .map(|p| v(p.x + 10.0, p.y, p.z))
        .collect();
    assert_same_field(&out.spec, &hand, &points);
    // Analytic spot checks: world half extents are (0.5, 1, 0.5)
    // about (10, 0, 0).
    let (d, _) = eval(&out.spec, v(10.0, 1.5, 0.0));
    assert!((d - 0.5).abs() <= 1e-9, "rotated cube at +y: {}", d);
    let (d, _) = eval(&out.spec, v(11.5, 0.0, 0.0));
    assert!((d - 1.0).abs() <= 1e-9, "rotated cube at +x: {}", d);
}

#[test]
fn gate_synthetic_line_bezier_polygon() {
    // Line: origin + v1, tube radius = line_w / 2 = 1.
    let out = map(
        r#""csg" : [ [ { "type": "line" "rgb": "10 20 30" "line_w": "2"
        "cpn": "2" "v1": "4 0 0"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 0 16" } ] ]"#,
    );
    assert_same_field(
        &out.spec,
        &Node::polyline_stroke(vec![v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0)], vec![1.0, 1.0], 1),
        SAMPLE_POINTS,
    );

    // Bezier: collinear control points, radius = line_w / 2.
    let out = map(
        r#""csg" : [ [ { "type": "bezier" "rgb": "10 20 30" "line_w": "1"
        "cpn": "4" "v1": "1 0 0" "v2": "2 0 0" "v3": "3 0 0"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "1 0 16" } ] ]"#,
    );
    assert_same_field(
        &out.spec,
        &Node::bezier_stroke(
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(2.0, 0.0, 0.0),
            v(3.0, 0.0, 0.0),
            0.5,
            0.5,
            1,
        ),
        SAMPLE_POINTS,
    );

    // Polygon n=4, s = "2 2 2": vertices on the axes at radius 1
    // (a diamond cross-section, apothem cos(π/4)), depth 2.
    let out = map(
        r#""csg" : [ [ { "type": "polygon" "rgb": "10 20 30" "n": "4"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" } ] ]"#,
    );
    assert_eq!(out.mapped, 1);
    let apothem = std::f64::consts::FRAC_1_SQRT_2;
    for (p, expected) in [
        (v(0.0, 0.0, 0.0), -apothem),
        (v(0.5, 0.5, 0.0), 0.0),  // on the edge x + y = 1
        // Past the +x vertex: the kernel's Intersect semantics
        // (max of the exact plane distances) give the supporting-
        // edge distance 1/√2 here — exact inside and in face
        // regions, the standard convex-intersection bound outside
        // a vertex. The prism is an Intersect of Plane nodes, so
        // it inherits exactly the kernel's own convention.
        (v(2.0, 0.0, 0.0), apothem),
        (v(0.0, 0.0, 2.0), 1.0),  // past the +z cap
        (v(0.0, 0.0, 1.0), 0.0),  // on the +z cap
    ] {
        let (d, _) = eval(&out.spec, p);
        assert!(
            (d - expected).abs() <= 1e-9,
            "polygon prism at {:?}: expected {} got {}",
            p,
            expected,
            d
        );
    }
}

// ---------------------------------------------------------------------------
// Gate 3: boolean / blend folding
// ---------------------------------------------------------------------------

#[test]
fn gate_boolean_and_blend_folding() {
    // add sphere r=2, sub sphere r=1 at (1,0,0), no blend → Subtract.
    let out = map(
        r#""csg" : [ [
        { "type": "sphere" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "4 4 4" }
        { "type": "sphere" "mode": "sub" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "1 0 0" "s": "2 2 2" }
        ] ]"#,
    );
    assert!(matches!(out.spec, Node::Subtract { .. }), "expected Subtract, got {:?}", out.spec);
    let hand = Node::subtract(
        Node::sphere(2.0, 1),
        Node::translate(v(1.0, 0.0, 0.0), Node::sphere(1.0, 1)),
    );
    assert_same_field(&out.spec, &hand, SAMPLE_POINTS);

    // Same pair with blend > 0 on the second stroke → smooth ops.
    let out = map(
        r#""csg" : [ [
        { "type": "sphere" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "4 4 4" }
        { "type": "sphere" "mode": "sub" "blend": "0.5" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "1 0 0" "s": "2 2 2" }
        ] ]"#,
    );
    match &out.spec {
        Node::SmoothSubtract { k, .. } => assert!((*k - 0.5).abs() <= 1e-12, "k = blend"),
        other => panic!("expected SmoothSubtract, got {:?}", other),
    }
    let out = map(
        r#""csg" : [ [
        { "type": "sphere" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "4 4 4" }
        { "type": "sphere" "blend": "0.25" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "3 0 0" "s": "2 2 2" }
        ] ]"#,
    );
    match &out.spec {
        Node::SmoothUnion { k, .. } => assert!((*k - 0.25).abs() <= 1e-12, "k = blend"),
        other => panic!("expected SmoothUnion, got {:?}", other),
    }
}

// ---------------------------------------------------------------------------
// Gate 4: round-trip determinism
// ---------------------------------------------------------------------------

#[test]
fn gate_round_trip_determinism() {
    let text = include_str!("fixtures/HSurface.mcsg");
    let a = map_document(&doc(text)).expect("first import");
    let b = map_document(&doc(text)).expect("second import");
    assert_eq!(a.spec.to_canonical_json(), b.spec.to_canonical_json());
    assert_eq!(a.spec.freeze_hash(), b.spec.freeze_hash());
    println!("HSurface mapped freeze hash: {}", a.spec.freeze_hash());
}

// ---------------------------------------------------------------------------
// Gate 5: planted-error controls
// ---------------------------------------------------------------------------

#[test]
fn gate_planted_error_malformed() {
    // (a) Unbalanced brace → Err with position context, not a panic.
    let err = parse_document(r#""csg" : [ [ { "type": "cube" "#)
        .expect_err("unbalanced input must be an Err");
    assert!(err.contains("line"), "error carries position: {}", err);
    // A truncation of the real fixture at any point must also be
    // an Err or an Ok — never a panic.
    let text = include_str!("fixtures/HSurface.mcsg");
    for cut in (0..text.len()).step_by(997) {
        let _ = parse_document(&text[..cut]);
    }
    let _ = parse_document("");
    let _ = parse_document("}{][");
}

#[test]
fn gate_planted_error_chr_only() {
    // (b) A file whose only stroke is a chr glyph → Err (zero
    // mappable geometry), and the message names the shape.
    let parsed = doc(
        r#""csg" : [ [ { "type": "chr" "text": [--[A]--]
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "1 1 1" } ] ]"#,
    );
    let err = map_document(&parsed).expect_err("chr-only document must not map");
    assert!(err.contains("chr"), "error names the shape: {}", err);
    assert!(err.contains("glyph"), "error names the reason: {}", err);
}

#[test]
fn gate_planted_error_mixed_loud_unmapped() {
    // (c) One mappable + one unmappable stroke → Ok, unmapped = 1,
    // reason recorded (loud, not silent).
    let out = map(
        r#""csg" : [ [
        { "type": "cube" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" }
        { "type": "chr" "text": [--[A]--]
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "1 1 1" }
        ] ]"#,
    );
    assert_eq!(out.mapped, 1);
    assert_eq!(out.unmapped.len(), 1);
    assert_eq!(out.unmapped[0].0, "chr");
    assert!(out.unmapped[0].1.contains("glyph"), "reason: {}", out.unmapped[0].1);

    // A `rep` stroke is likewise loud, never folded.
    let out = map(
        r#""csg" : [ [
        { "type": "cube" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" }
        { "type": "sphere" "mode": "rep" "rgb": "200 0 0"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" }
        ] ]"#,
    );
    assert_eq!(out.mapped, 1);
    assert_eq!(out.unmapped.len(), 1);
    assert!(out.unmapped[0].1.contains("rep"), "reason: {}", out.unmapped[0].1);

    // A non-uniform sphere is an ellipsoid → unmapped, named.
    let out = map(
        r#""csg" : [ [
        { "type": "cube" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" }
        { "type": "sphere" "rgb": "200 0 0"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 4 2" }
        ] ]"#,
    );
    assert_eq!(out.unmapped.len(), 1);
    assert!(
        out.unmapped[0].1.contains("ellipsoid"),
        "reason: {}",
        out.unmapped[0].1
    );
}

// ---------------------------------------------------------------------------
// Supporting gates: unknown keys/sections, material ids
// ---------------------------------------------------------------------------

#[test]
fn gate_unknown_keys_and_sections_tolerated() {
    let parsed = doc(
        r#""meta" : { "version": "730" }
        "weird" : { "anything": "goes" }
        "csg" : [ [ { "type": "cube" "rgb": "10 20 30" "frobnicate": "yes"
        "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" } ] ]"#,
    );
    assert_eq!(parsed.unknown_keys, 1, "the unknown stroke key is counted");
    assert!(parsed.skipped_sections.contains(&"weird".to_string()));
    assert!(parsed.skipped_sections.contains(&"meta".to_string()));
    let out = map_document(&parsed).expect("document still maps");
    assert_eq!(out.mapped, 1);
}

#[test]
fn gate_material_ids_first_appearance() {
    // Distinct rgb values get ids 1, 2 in first-appearance order;
    // a repeat reuses its id.
    let out = map(
        r#""csg" : [ [
        { "type": "sphere" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "0 0 0" "s": "2 2 2" }
        { "type": "sphere" "rgb": "200 100 50"
          "r": "1 0 0 0 1 0 0 0 1" "t": "10 0 0" "s": "2 2 2" }
        { "type": "sphere" "rgb": "10 20 30"
          "r": "1 0 0 0 1 0 0 0 1" "t": "20 0 0" "s": "2 2 2" }
        ] ]"#,
    );
    assert_eq!(eval(&out.spec, v(0.0, 0.0, 0.0)).1, 1);
    assert_eq!(eval(&out.spec, v(10.0, 0.0, 0.0)).1, 2);
    assert_eq!(eval(&out.spec, v(20.0, 0.0, 0.0)).1, 1);
}
