//! T5 strokes & generators gates (PART-A-PLAN §5-T5): polyline =
//! capsule equivalence, taper, Bézier subdivision behaviour, revolve
//! = torus, repeat / array vs brute force, hash fixed point + the T1
//! freeze-hash regression, mesher integration, validation rejects,
//! and the planted-error control (a taper-ignoring mutant run
//! through the same battery must fail the taper cases).

use sdf_core::census::gate_census;
use sdf_core::eval::eval;
use sdf_core::mesh::{mesh, MeshParams};
use sdf_core::spec::Node;
use sdf_core::vec3::Vec3;

struct Case {
    node: Node,
    p: Vec3,
    expected: f64,
    tol: f64,
}

fn c(node: Node, x: f64, y: f64, z: f64, expected: f64, tol: f64) -> Case {
    Case {
        node,
        p: Vec3::new(x, y, z),
        expected,
        tol,
    }
}

/// The stroke battery: every case's distance must match the
/// hand-computed expectation within its tolerance. Returns Err
/// listing all mismatches, so a mutant eval can be run through the
/// same battery.
fn battery(eval_fn: &dyn Fn(&Node, Vec3) -> (f64, u32), cases: &[Case]) -> Result<(), String> {
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let (d, _) = eval_fn(&case.node, case.p);
        if (d - case.expected).abs() > case.tol {
            failures.push(format!(
                "case {}: p=({}, {}, {}) expected {} got {}",
                i, case.p.x, case.p.y, case.p.z, case.expected, d
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Gate 1a: a 2-point equal-radii polyline stroke is the T1 capsule
/// (same table as kernel_gates' capsule cases).
fn capsule_cases() -> Vec<Case> {
    let s = Node::polyline_stroke(vec![v(0.0, 0.0, 0.0), v(0.0, 2.0, 0.0)], vec![0.5, 0.5], 1);
    vec![
        c(s.clone(), 0.0, 1.0, 0.0, -0.5, 1e-9),
        c(s.clone(), 0.0, 3.0, 0.0, 0.5, 1e-9),
        c(s.clone(), 0.5, 1.0, 0.0, 0.0, 1e-9),
        c(s.clone(), 0.0, -1.0, 0.0, 0.5, 1e-9),
        c(s.clone(), 1.0, 1.0, 0.0, 0.5, 1e-9),
        c(s.clone(), 0.0, 2.5, 0.0, 0.0, 1e-9),
    ]
}

/// Gate 1b: L-shaped 3-point stroke, radii all 0.5. Spine:
/// (0,0,0) -> (2,0,0) -> (2,2,0).
fn l_shape_cases() -> Vec<Case> {
    let s = Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(2.0, 2.0, 0.0)],
        vec![0.5, 0.5, 0.5],
        1,
    );
    vec![
        c(s.clone(), 1.0, 0.0, 0.0, -0.5, 1e-9), // on segment 1 spine
        c(s.clone(), 1.0, 0.5, 0.0, 0.0, 1e-9),  // 0.5 from segment 1
        c(s.clone(), 2.0, 1.0, 0.0, -0.5, 1e-9), // on segment 2 spine
        c(s.clone(), 2.0, 0.0, 0.0, -0.5, 1e-9), // the corner point itself
        // Corner-equidistant: both segments clamp to the corner
        // (2,0,0); distance sqrt(0.5) - 0.5.
        c(s.clone(), 2.5, -0.5, 0.0, 0.5f64.sqrt() - 0.5, 1e-9),
        c(s.clone(), 3.0, 1.0, 0.0, 0.5, 1e-9), // 1.0 from segment 2
        c(s.clone(), 2.5, 0.5, 0.0, 0.0, 1e-9),  // 0.5 from segment 2
        c(s.clone(), -1.0, 0.0, 0.0, 0.5, 1e-9), // 1.0 past the start cap
    ]
}

/// Gate 2: taper 0.5 -> 0.1 over the unit segment (0,0,0)->(1,0,0);
/// r(h) = 0.5 - 0.4h.
fn taper_cases() -> Vec<Case> {
    let s = Node::polyline_stroke(vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)], vec![0.5, 0.1], 1);
    vec![
        c(s.clone(), 0.5, 0.0, 0.0, -0.3, 1e-9), // on-spine midpoint: -r(0.5)
        c(s.clone(), 0.0, 0.8, 0.0, 0.3, 1e-9),  // h=0: 0.8 - 0.5
        c(s.clone(), 0.5, 0.6, 0.0, 0.3, 1e-9),  // h=0.5: 0.6 - 0.3
        c(s.clone(), 1.0, 0.4, 0.0, 0.3, 1e-9),  // h=1: 0.4 - 0.1
        c(s.clone(), 0.5, 0.3, 0.0, 0.0, 1e-9),  // on the tapered surface
        c(s.clone(), 0.25, 0.5, 0.0, 0.1, 1e-9), // h=0.25: 0.5 - 0.4
    ]
}

/// Gate 3 (values): collinear evenly spaced control points are the
/// straight segment (0,0,0)->(3,0,0); with r0 == r1 == 0.5 the
/// Bézier stroke matches the capsule values (32-segment subdivision
/// of a straight line is the line itself).
fn bezier_cases() -> Vec<Case> {
    let s = Node::bezier_stroke(
        v(0.0, 0.0, 0.0),
        v(1.0, 0.0, 0.0),
        v(2.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        0.5,
        0.5,
        1,
    );
    vec![
        c(s.clone(), 1.5, 0.0, 0.0, -0.5, 1e-6),
        c(s.clone(), 3.0, 0.0, 0.0, -0.5, 1e-6),
        c(s.clone(), 1.5, 0.5, 0.0, 0.0, 1e-6),
        c(s.clone(), 4.0, 0.0, 0.0, 0.5, 1e-6),
        c(s.clone(), 0.0, 0.0, 1.0, 0.5, 1e-6),
        // Endpoint cap: at p0 the distance is -r0.
        c(s.clone(), 0.0, 0.0, 0.0, -0.5, 1e-6),
        // Outward axis past p0: (r0 + 0.25) out -> 0.25.
        c(s.clone(), -0.75, 0.0, 0.0, 0.25, 1e-6),
    ]
}

fn stroke_cases() -> Vec<Case> {
    let mut v = capsule_cases();
    v.extend(l_shape_cases());
    v.extend(taper_cases());
    v.extend(bezier_cases());
    v
}

#[test]
fn gate_stroke_battery_real_eval() {
    battery(&eval, &stroke_cases()).unwrap_or_else(|e| panic!("battery failed:\n{}", e));
}

// Gate 1 (direct): the 2-point stroke equals the T1 capsule node
// eval at arbitrary points, not just the table.
#[test]
fn gate_polyline_equals_capsule_direct() {
    let stroke = Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(0.0, 2.0, 0.0)],
        vec![0.5, 0.5],
        1,
    );
    let capsule = Node::capsule(v(0.0, 0.0, 0.0), v(0.0, 2.0, 0.0), 0.5, 1);
    for p in [
        v(0.3, 0.7, -0.2),
        v(-1.0, 2.9, 0.4),
        v(0.0, 0.0, 0.0),
        v(2.0, -1.0, 1.0),
    ] {
        let (ds, _) = eval(&stroke, p);
        let (dc, _) = eval(&capsule, p);
        assert!((ds - dc).abs() <= 1e-9, "at {:?}: stroke {} vs capsule {}", p, ds, dc);
    }
}

// Gate 3 (symmetry): mirrored control points (mirror x -> -x swaps
// p0<->p3, p1<->p2) with r0 == r1 give equal distances at mirrored
// sample points.
#[test]
fn gate_bezier_symmetry() {
    let s = Node::bezier_stroke(
        v(-1.0, 0.0, 0.0),
        v(-1.0, 1.0, 0.0),
        v(1.0, 1.0, 0.0),
        v(1.0, 0.0, 0.0),
        0.4,
        0.4,
        1,
    );
    for p in [
        v(0.3, 0.8, 0.2),
        v(0.7, 0.2, -0.5),
        v(0.9, 1.1, 0.0),
        v(0.1, -0.4, 0.7),
    ] {
        let (d1, _) = eval(&s, p);
        let (d2, _) = eval(&s, v(-p.x, p.y, p.z));
        assert!(
            (d1 - d2).abs() <= 1e-9,
            "mirror mismatch at {:?}: {} vs {}",
            p,
            d1,
            d2
        );
    }
}

// Gate 4: revolve of a sphere r=0.5 translated to (2,0,0) is the
// torus big_r=2, small_r=0.5 (T1 torus table, tolerance 1e-9).
#[test]
fn gate_revolve_equals_torus() {
    let revolved = Node::revolve(Node::translate(v(2.0, 0.0, 0.0), Node::sphere(0.5, 1)));
    let torus = Node::torus(2.0, 0.5, 1);
    let table = [
        (v(2.0, 0.0, 0.0), -0.5),
        (v(0.0, 0.0, 0.0), 1.5),
        (v(2.5, 0.0, 0.0), 0.0),
        (v(2.0, 0.5, 0.0), 0.0),
        (v(0.0, 0.0, 2.0), -0.5),
        (v(0.0, 3.0, 0.0), 13.0f64.sqrt() - 0.5),
    ];
    for (p, expected) in table {
        let (d, _) = eval(&revolved, p);
        assert!(
            (d - expected).abs() <= 1e-9,
            "revolve at {:?}: expected {} got {}",
            p,
            expected,
            d
        );
        let (dt, _) = eval(&torus, p);
        assert!((d - dt).abs() <= 1e-9, "revolve vs torus at {:?}", p);
    }
}

// Gate 5: repeat (sphere r=0.3, period (2,0,0)) equals the
// brute-force min over 27 explicitly translated copies (centres
// x = 2i for i in -13..=13; the y/z period components are 0, so the
// copies differ only in x).
#[test]
fn gate_repeat_vs_brute_force() {
    let node = Node::repeat(v(2.0, 0.0, 0.0), Node::sphere(0.3, 1));
    let brute = |p: Vec3| -> f64 {
        let mut best = f64::INFINITY;
        for i in -13..=13 {
            let centre = v(2.0 * i as f64, 0.0, 0.0);
            best = best.min(p.sub(centre).length() - 0.3);
        }
        best
    };
    for p in [
        v(0.0, 0.0, 0.0),
        v(0.5, 0.0, 0.0),
        v(1.0, 0.0, 0.0),
        v(2.3, 0.0, 0.0),
        v(3.9, 0.4, 0.0),
        v(-1.0, 0.0, 0.0),
        v(-2.5, 0.0, 0.0),
        v(-3.7, 0.0, 0.5),
        v(0.2, 1.0, 0.0),
        v(5.5, -0.8, 0.3),
    ] {
        let (d, _) = eval(&node, p);
        let b = brute(p);
        assert!(
            (d - b).abs() <= 1e-9,
            "repeat at {:?}: fold {} vs brute {}",
            p,
            d,
            b
        );
    }
    // The named midpoint case: halfway between two copies.
    let (d, _) = eval(&node, v(1.0, 0.0, 0.0));
    assert!((d - 0.7).abs() <= 1e-9, "midpoint: got {}", d);
}

// Gate 6: array of 3 copies, spacing (2,0,0), child sphere r=0.3,
// equals the brute-force min over the 3 copies — including points
// beyond both ends, which clamp to the end copies.
#[test]
fn gate_array_vs_brute_force() {
    let node = Node::array((3, 1, 1), v(2.0, 0.0, 0.0), Node::sphere(0.3, 1));
    let brute = |p: Vec3| -> f64 {
        let mut best = f64::INFINITY;
        for i in 0..3 {
            let centre = v(2.0 * i as f64, 0.0, 0.0);
            best = best.min(p.sub(centre).length() - 0.3);
        }
        best
    };
    for p in [
        v(0.0, 0.0, 0.0),
        v(2.0, 0.0, 0.0),
        v(4.0, 0.0, 0.0),
        v(1.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        v(4.3, 0.0, 0.0),
        v(5.0, 0.0, 0.0),  // beyond the + end: clamps to copy 2 -> 0.7
        v(-1.0, 0.0, 0.0), // beyond the - end: clamps to copy 0 -> 0.7
        v(0.9, 0.2, 0.0),
        v(6.0, 1.0, -0.5),
    ] {
        let (d, _) = eval(&node, p);
        let b = brute(p);
        assert!((d - b).abs() <= 1e-9, "array at {:?}: fold {} vs brute {}", p, d, b);
    }
    let (d, _) = eval(&node, v(5.0, 0.0, 0.0));
    assert!((d - 0.7).abs() <= 1e-9, "beyond + end: got {}", d);
    let (d, _) = eval(&node, v(-1.0, 0.0, 0.0));
    assert!((d - 0.7).abs() <= 1e-9, "beyond - end: got {}", d);
}

// Gate 7: hash — the T5 nested spec (all five new variants) is a
// canonical round-trip fixed point, and the T1 spec's freeze hash
// regression still holds.
#[test]
fn gate_hash_t5_and_t1_regression() {
    let text = include_str!("strokes_spec.json");
    let node = Node::from_json_str(text).unwrap();
    node.validate().unwrap();
    let canon1 = node.to_canonical_json();
    let node2 = Node::from_json_str(&canon1).unwrap();
    let canon2 = node2.to_canonical_json();
    assert_eq!(canon1, canon2, "canonical form is not a fixed point");
    assert_eq!(node, node2, "round-tripped tree differs");
    assert_eq!(node.freeze_hash(), node2.freeze_hash());
    println!("T5 nested spec freeze hash: {}", node.freeze_hash());

    let t1 = Node::from_json_str(include_str!("nested_spec.json")).unwrap();
    assert_eq!(
        t1.freeze_hash(),
        "76738d09e471dfa8803b633940760065ae674529ba1fcd9ff7fb978648ab42cd",
        "T1 freeze-hash regression"
    );
}

// Gate 8: integration — mesh an L-shaped polyline stroke at 32^3;
// the census gate must pass (boundary = 0, nonmanifold = 0).
#[test]
fn gate_integration_mesh_stroke() {
    let node = Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(1.5, 0.0, 0.0), v(1.5, 1.5, 0.0)],
        vec![0.4, 0.4, 0.4],
        1,
    );
    let params = MeshParams::default_for(v(-0.75, -0.75, -0.75), v(2.25, 2.25, 0.75), 32);
    let m = mesh(&node, &params);
    let report = gate_census(&m).unwrap();
    assert_eq!(report.boundary_edges, 0);
    assert_eq!(report.nonmanifold_edges, 0);
    assert!(report.winding_ok);
    assert_eq!(report.euler, 2, "an L stroke is genus 0");
    println!(
        "stroke mesh 32^3: {} verts, {} tris, volume {:.4}",
        report.verts, report.tris, report.volume
    );
}

// Material semantics: strokes carry their own mat; revolve / repeat
// / array take the child's.
#[test]
fn gate_materials() {
    let s = Node::polyline_stroke(vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)], vec![0.3, 0.3], 5);
    assert_eq!(eval(&s, v(0.5, 0.0, 0.0)).1, 5);
    let b = Node::bezier_stroke(
        v(0.0, 0.0, 0.0),
        v(1.0, 0.0, 0.0),
        v(2.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        0.3,
        0.3,
        6,
    );
    assert_eq!(eval(&b, v(1.5, 0.0, 0.0)).1, 6);
    let r = Node::revolve(Node::translate(v(2.0, 0.0, 0.0), Node::sphere(0.5, 3)));
    assert_eq!(eval(&r, v(2.0, 0.0, 0.0)).1, 3);
    let rep = Node::repeat(v(2.0, 0.0, 0.0), Node::sphere(0.3, 4));
    assert_eq!(eval(&rep, v(0.0, 0.0, 0.0)).1, 4);
    let arr = Node::array((3, 1, 1), v(2.0, 0.0, 0.0), Node::sphere(0.3, 7));
    assert_eq!(eval(&arr, v(4.0, 0.0, 0.0)).1, 7);
}

// Gate 9 (planted-error control): a mutant polyline eval that
// ignores taper (radii[0] for every segment), run through the SAME
// battery, must FAIL the taper cases while passing the
// constant-radius cases — and the real eval passes everything.
fn mutant_eval(node: &Node, p: Vec3) -> (f64, u32) {
    if let Node::PolylineStroke { points, radii, mat } = node {
        let flat = vec![radii[0]; radii.len()]; // PLANTED ERROR: taper ignored
        return eval(
            &Node::PolylineStroke {
                points: points.clone(),
                radii: flat,
                mat: *mat,
            },
            p,
        );
    }
    eval(node, p)
}

#[test]
fn gate_planted_error_control() {
    assert!(battery(&eval, &stroke_cases()).is_ok(), "real eval must pass");
    // The mutant still passes the constant-radius cases (the battery
    // is not trivially failing everything)...
    let mut constant = capsule_cases();
    constant.extend(l_shape_cases());
    assert!(
        battery(&mutant_eval, &constant).is_ok(),
        "mutant should still pass the constant-radius cases"
    );
    // ...but it must FAIL the taper cases.
    let res = battery(&mutant_eval, &taper_cases());
    assert!(
        res.is_err(),
        "planted-error control FAILED: taper-ignoring mutant passed the taper battery"
    );
    println!("mutant rejected by taper battery:\n{}", res.unwrap_err());
}

// Gate 10: validation rejects.
#[test]
fn gate_validation_rejects() {
    // 1-point polyline.
    assert!(Node::polyline_stroke(vec![v(0.0, 0.0, 0.0)], vec![0.5], 1)
        .validate()
        .is_err());
    // Radii length mismatch.
    assert!(Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
        vec![0.5],
        1
    )
    .validate()
    .is_err());
    // Zero radius (polyline and Bézier).
    assert!(Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
        vec![0.5, 0.0],
        1
    )
    .validate()
    .is_err());
    assert!(Node::bezier_stroke(
        v(0.0, 0.0, 0.0),
        v(1.0, 0.0, 0.0),
        v(2.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        0.0,
        0.5,
        1
    )
    .validate()
    .is_err());
    // Repeated consecutive polyline point.
    assert!(Node::polyline_stroke(
        vec![v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0)],
        vec![0.5, 0.5],
        1
    )
    .validate()
    .is_err());
    // All-coincident Bézier control points.
    assert!(Node::bezier_stroke(
        v(1.0, 1.0, 1.0),
        v(1.0, 1.0, 1.0),
        v(1.0, 1.0, 1.0),
        v(1.0, 1.0, 1.0),
        0.5,
        0.5,
        1
    )
    .validate()
    .is_err());
    // Repeat with all-zero period.
    assert!(Node::repeat(v(0.0, 0.0, 0.0), Node::sphere(0.3, 1))
        .validate()
        .is_err());
    // Repeat with a negative period component.
    assert!(Node::repeat(v(-2.0, 0.0, 0.0), Node::sphere(0.3, 1))
        .validate()
        .is_err());
    // Array count 0.
    assert!(Node::array((0, 1, 1), v(2.0, 0.0, 0.0), Node::sphere(0.3, 1))
        .validate()
        .is_err());
    // Array spacing 0 on a repeated axis.
    assert!(Node::array((2, 1, 1), v(0.0, 0.0, 0.0), Node::sphere(0.3, 1))
        .validate()
        .is_err());
    // Valid forms pass.
    let ok = Node::from_json_str(include_str!("strokes_spec.json")).unwrap();
    assert!(ok.validate().is_ok());
}
