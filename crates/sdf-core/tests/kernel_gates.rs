//! T1 kernel gates (PART-A-PLAN §5, T1): analytic distance tables, CSG
//! cases, transform cases, hash fixed point, SHA-256 KATs, validation
//! rejects, and the planted-error control (a mutant eval run through the
//! same battery must fail it).

use sdf_core::eval::eval;
use sdf_core::sha256::sha256_hex;
use sdf_core::spec::{Axis, Node};
use sdf_core::vec3::Vec3;

const TOL: f64 = 1e-9;

struct Case {
    node: Node,
    p: Vec3,
    expected: f64,
}

fn c(node: Node, x: f64, y: f64, z: f64, expected: f64) -> Case {
    Case {
        node,
        p: Vec3::new(x, y, z),
        expected,
    }
}

/// The distance battery: every case's distance must match the
/// hand-computed expectation within 1e-9. Returns Err listing all
/// mismatches, so a mutant eval can be run through the same battery.
fn battery(eval_fn: &dyn Fn(&Node, Vec3) -> (f64, u32), cases: &[Case]) -> Result<(), String> {
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let (d, _) = eval_fn(&case.node, case.p);
        if (d - case.expected).abs() > TOL {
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

fn primitive_cases() -> Vec<Case> {
    let sphere = Node::sphere(2.0, 1);
    let bx = Node::box3(Vec3::new(1.0, 2.0, 3.0), 1);
    let rb = Node::rounded_box(Vec3::new(1.0, 1.0, 1.0), 0.25, 1);
    let cap = Node::capsule(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), 0.5, 1);
    let cyl = Node::cylinder(Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.5, 1);
    let tor = Node::torus(2.0, 0.5, 1);
    let pl = Node::plane(Vec3::new(0.0, 1.0, 0.0), 0.5, 1);
    let pl2 = Node::plane(Vec3::new(0.0, 2.0, 0.0), 0.5, 1); // unnormalized n
    vec![
        // sphere r=2
        c(sphere.clone(), 3.0, 0.0, 0.0, 1.0),
        c(sphere.clone(), 0.0, 0.0, 0.0, -2.0),
        c(sphere.clone(), 2.0, 0.0, 0.0, 0.0),
        c(sphere.clone(), 0.0, -2.0, 0.0, 0.0),
        c(sphere.clone(), 0.0, 0.0, -5.0, 3.0),
        // box half (1,2,3)
        c(bx.clone(), 1.0, 2.0, 3.0, 0.0),
        c(bx.clone(), 2.0, 2.0, 3.0, 1.0),
        c(bx.clone(), 0.0, 0.0, 0.0, -1.0),
        c(bx.clone(), 0.0, 0.0, 4.0, 1.0),
        c(bx.clone(), 0.0, 3.0, 0.0, 1.0),
        c(bx.clone(), 2.0, 3.0, 4.0, 3.0f64.sqrt()),
        c(bx.clone(), 0.5, 0.0, 0.0, -0.5),
        // rounded box half (1,1,1), r=0.25
        c(rb.clone(), 1.0, 0.0, 0.0, 0.0),
        c(rb.clone(), 0.0, 0.0, 0.0, -1.0),
        c(rb.clone(), 1.25, 0.0, 0.0, 0.25),
        c(rb.clone(), 1.0, 1.0, 1.0, 3.0f64.sqrt() * 0.25 - 0.25),
        c(rb.clone(), 0.75, 0.75, 0.75, -0.25),
        // capsule a=(0,0,0) b=(0,2,0) r=0.5
        c(cap.clone(), 0.0, 1.0, 0.0, -0.5),
        c(cap.clone(), 0.0, 3.0, 0.0, 0.5),
        c(cap.clone(), 0.5, 1.0, 0.0, 0.0),
        c(cap.clone(), 0.0, -1.0, 0.0, 0.5),
        c(cap.clone(), 1.0, 1.0, 0.0, 0.5),
        c(cap.clone(), 0.0, 2.5, 0.0, 0.0),
        // capped cylinder a=(0,-1,0) b=(0,1,0) r=0.5
        c(cyl.clone(), 0.0, 0.0, 0.0, -0.5),
        c(cyl.clone(), 0.5, 0.0, 0.0, 0.0),
        c(cyl.clone(), 1.0, 0.0, 0.0, 0.5),
        c(cyl.clone(), 0.0, 1.5, 0.0, 0.5),
        c(cyl.clone(), 0.0, 2.0, 0.0, 1.0),
        c(cyl.clone(), 0.5, 1.0, 0.0, 0.0),
        c(cyl.clone(), 0.0, -1.0, 0.0, 0.0), // cap centre: on the surface
        // torus big 2, small 0.5
        c(tor.clone(), 2.0, 0.0, 0.0, -0.5),
        c(tor.clone(), 0.0, 0.0, 0.0, 1.5),
        c(tor.clone(), 2.5, 0.0, 0.0, 0.0),
        c(tor.clone(), 2.0, 0.5, 0.0, 0.0),
        c(tor.clone(), 0.0, 0.0, 2.0, -0.5),
        c(tor.clone(), 0.0, 3.0, 0.0, 13.0f64.sqrt() - 0.5),
        // plane n=(0,1,0), h=0.5
        c(pl.clone(), 0.0, 0.0, 0.0, 0.5),
        c(pl.clone(), 0.0, -0.5, 0.0, 0.0),
        c(pl.clone(), 0.0, 1.0, 0.0, 1.5),
        c(pl.clone(), 5.0, -0.5, -3.0, 0.0),
        // plane with unnormalized normal must agree
        c(pl2.clone(), 0.0, 0.0, 0.0, 0.5),
        c(pl2.clone(), 0.0, -0.5, 0.0, 0.0),
    ]
}

fn csg_cases() -> Vec<Case> {
    // A: sphere r=1 at origin (mat 1). B: sphere r=1 at (1.5,0,0) (mat 2).
    let a = Node::sphere(1.0, 1);
    let b = Node::translate(Vec3::new(1.5, 0.0, 0.0), Node::sphere(1.0, 2));
    let uni = Node::union(a.clone(), b.clone());
    let inter = Node::Intersect {
        a: Box::new(a.clone()),
        b: Box::new(b.clone()),
    };
    let sub = Node::subtract(a.clone(), b.clone());
    vec![
        // union: min(da, db)
        c(uni.clone(), 2.5, 0.0, 0.0, 0.0),   // da=1.5, db=0
        c(uni.clone(), 0.75, 0.0, 0.0, -0.25), // da=db=-0.25
        c(uni.clone(), -2.0, 0.0, 0.0, 1.0),  // da=1, db=2.5
        c(uni.clone(), 0.0, 0.0, 0.0, -1.0),
        // intersect: max(da, db)
        c(inter.clone(), 0.75, 0.0, 0.0, -0.25),
        c(inter.clone(), 2.5, 0.0, 0.0, 1.5),
        c(inter.clone(), 0.0, 0.0, 0.0, 0.5), // da=-1, db=0.5
        // subtract a-b: max(da, -db)
        c(sub.clone(), 0.0, 0.0, 0.0, -0.5), // da=-1, db=0.5 -> max(-1, -0.5)
        c(sub.clone(), 2.5, 0.0, 0.0, 1.5),  // da=1.5, -db=0
        c(sub.clone(), -2.0, 0.0, 0.0, 1.0), // da=1, -db=-2.5
    ]
}

fn transform_cases() -> Vec<Case> {
    let moved = Node::translate(Vec3::new(3.0, 0.0, 0.0), Node::sphere(2.0, 1));
    // Box half (1,2,3) rotated 90 deg about Y: x/z extents swap.
    let rot = Node::Rotate {
        axis: Vec3::new(0.0, 1.0, 0.0),
        angle: std::f64::consts::FRAC_PI_2,
        child: Box::new(Node::box3(Vec3::new(1.0, 2.0, 3.0), 1)),
    };
    let scaled = Node::Scale {
        s: 2.0,
        child: Box::new(Node::sphere(1.0, 1)),
    };
    let mirrored = Node::Mirror {
        axis: Axis::X,
        child: Box::new(Node::translate(
            Vec3::new(2.0, 0.0, 0.0),
            Node::sphere(1.0, 1),
        )),
    };
    vec![
        c(moved.clone(), 5.0, 0.0, 0.0, 0.0),
        c(moved.clone(), 3.0, 0.0, 0.0, -2.0),
        c(moved.clone(), 0.0, 0.0, 0.0, 1.0),
        // rotated box: (4,0,0) -> child point (0,0,4) -> distance 1
        c(rot.clone(), 4.0, 0.0, 0.0, 1.0),
        // (0,0,2) -> child point (-2,0,0)... distance: q=(1,-2,-3) -> 1
        c(rot.clone(), 0.0, 0.0, 2.0, 1.0),
        // centre stays centre: distance = -min(half) = -1
        c(rot.clone(), 0.0, 0.0, 0.0, -1.0),
        // scale 2 of unit sphere = radius-2 sphere distances
        c(scaled.clone(), 4.0, 0.0, 0.0, 2.0),
        c(scaled.clone(), 1.0, 0.0, 0.0, -1.0),
        c(scaled.clone(), 2.0, 0.0, 0.0, 0.0),
        // mirror: sphere at (+2,0,0) mirrored about X is symmetric
        c(mirrored.clone(), 3.0, 0.0, 0.0, 0.0),
        c(mirrored.clone(), -3.0, 0.0, 0.0, 0.0),
        c(mirrored.clone(), 2.0, 0.0, 0.0, -1.0),
        c(mirrored.clone(), -2.0, 0.0, 0.0, -1.0),
    ]
}

fn all_cases() -> Vec<Case> {
    let mut v = primitive_cases();
    v.extend(csg_cases());
    v.extend(transform_cases());
    v
}

// Gate 1 + 2 + 3: the full battery passes under the real eval.
#[test]
fn gate_battery_real_eval() {
    let cases = all_cases();
    battery(&eval, &cases).unwrap_or_else(|e| panic!("battery failed:\n{}", e));
}

// Gate 6 (planted-error control): a mutant capsule eval with the segment
// clamp removed, run through the SAME battery, must FAIL it.
fn mutant_eval(node: &Node, p: Vec3) -> (f64, u32) {
    if let Node::Capsule { a, b, r, mat } = node {
        let pa = p.sub(*a);
        let ba = b.sub(*a);
        let h = pa.dot(ba) / ba.dot(ba); // PLANTED ERROR: clamp removed
        return (pa.sub(ba.scale(h)).length() - r, *mat);
    }
    eval(node, p)
}

#[test]
fn gate_planted_error_control() {
    let cases = all_cases();
    assert!(battery(&eval, &cases).is_ok(), "real eval must pass");
    let res = battery(&mutant_eval, &cases);
    assert!(
        res.is_err(),
        "planted-error control FAILED: mutant eval passed the battery"
    );
}

// Gate 2 (continued): smooth-union midpoint vs the polynomial smin
// computed independently here.
#[test]
fn gate_smooth_union_midpoint() {
    let k = 0.5;
    let node = Node::SmoothUnion {
        k,
        a: Box::new(Node::sphere(1.0, 1)),
        b: Box::new(Node::translate(Vec3::new(2.0, 0.0, 0.0), Node::sphere(1.0, 2))),
    };
    // At the midpoint (1,0,0): da = db = 0.
    let da = 0.0f64;
    let db = 0.0f64;
    let h = (0.5 + 0.5 * (db - da) / k).clamp(0.0, 1.0);
    let expected = (db * (1.0 - h) + da * h) - k * h * (1.0 - h);
    assert_eq!(expected, -0.125);
    let (d, _) = eval(&node, Vec3::new(1.0, 0.0, 0.0));
    assert!((d - expected).abs() <= TOL, "expected {} got {}", expected, d);

    // Smooth intersect / subtract at hand-computed points.
    // Two unit spheres, centres (0,0,0) and (2,0,0), k = 0.5, at (1,0,0):
    // smax(0, 0) = -smin(0, 0) = +0.125.
    let si = Node::SmoothIntersect {
        k,
        a: Box::new(Node::sphere(1.0, 1)),
        b: Box::new(Node::translate(Vec3::new(2.0, 0.0, 0.0), Node::sphere(1.0, 2))),
    };
    let (d, _) = eval(&si, Vec3::new(1.0, 0.0, 0.0));
    assert!((d - 0.125).abs() <= TOL, "smooth_intersect: got {}", d);
    // SmoothSubtract = smax(da, -db) = smax(0, 0) = 0.125 at the midpoint.
    let ss = Node::SmoothSubtract {
        k,
        a: Box::new(Node::sphere(1.0, 1)),
        b: Box::new(Node::translate(Vec3::new(2.0, 0.0, 0.0), Node::sphere(1.0, 2))),
    };
    let (d, _) = eval(&ss, Vec3::new(1.0, 0.0, 0.0));
    assert!((d - 0.125).abs() <= TOL, "smooth_subtract: got {}", d);
}

// Material propagation rules.
#[test]
fn gate_material_rules() {
    let a = Node::sphere(1.0, 7);
    let b = Node::translate(Vec3::new(1.5, 0.0, 0.0), Node::sphere(1.0, 9));
    // Union at (2.5,0,0): db=0 < da=1.5 -> b's mat.
    let (_, m) = eval(&Node::union(a.clone(), b.clone()), Vec3::new(2.5, 0.0, 0.0));
    assert_eq!(m, 9);
    // Union tie at (0.75,0,0) -> a's mat.
    let (_, m) = eval(&Node::union(a.clone(), b.clone()), Vec3::new(0.75, 0.0, 0.0));
    assert_eq!(m, 7);
    // Intersect at origin: db=0.5 is the max -> b's mat.
    let inter = Node::Intersect {
        a: Box::new(a.clone()),
        b: Box::new(b.clone()),
    };
    let (_, m) = eval(&inter, Vec3::new(0.0, 0.0, 0.0));
    assert_eq!(m, 9);
    // Subtract always takes a's mat.
    let (_, m) = eval(&Node::subtract(a.clone(), b.clone()), Vec3::new(2.5, 0.0, 0.0));
    assert_eq!(m, 7);
}

// Gradient / normal sanity.
#[test]
fn gate_gradient_normal() {
    let s = Node::sphere(2.0, 1);
    let n = sdf_core::normal(&s, Vec3::new(2.0, 0.0, 0.0));
    assert!((n.x - 1.0).abs() < 1e-6 && n.y.abs() < 1e-6 && n.z.abs() < 1e-6);
    // Zero gradient at the centre falls back to (0,1,0).
    let n = sdf_core::normal(&s, Vec3::new(0.0, 0.0, 0.0));
    assert_eq!(n, Vec3::new(0.0, 1.0, 0.0));
}

// Gate 4: hash fixed point over a nested spec exercising every variant.
#[test]
fn gate_hash_fixed_point() {
    let text = include_str!("nested_spec.json");
    let node = Node::from_json_str(text).unwrap();
    node.validate().unwrap();
    let canon1 = node.to_canonical_json();
    let node2 = Node::from_json_str(&canon1).unwrap();
    let canon2 = node2.to_canonical_json();
    assert_eq!(canon1, canon2, "canonical form is not a fixed point");
    assert_eq!(node, node2, "round-tripped tree differs");
    assert_eq!(node.freeze_hash(), node2.freeze_hash());
    // A one-parameter change must change the hash.
    let alt_text = text.replacen("\"r\":1.5", "\"r\":1.6", 1);
    assert_ne!(alt_text, text);
    let alt = Node::from_json_str(&alt_text).unwrap();
    assert_ne!(node.freeze_hash(), alt.freeze_hash());
    println!("nested spec freeze hash: {}", node.freeze_hash());
}

// Gate 5: SHA-256 known-answer tests.
#[test]
fn gate_sha256_kats() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

// Gate 7: validation rejects.
#[test]
fn gate_validation_rejects() {
    // NaN radius.
    assert!(Node::sphere(f64::NAN, 1).validate().is_err());
    // Infinite radius.
    assert!(Node::sphere(f64::INFINITY, 1).validate().is_err());
    // Negative radius.
    assert!(Node::sphere(-1.0, 1).validate().is_err());
    // Negative smooth k.
    let bad_k = Node::SmoothUnion {
        k: -0.5,
        a: Box::new(Node::sphere(1.0, 1)),
        b: Box::new(Node::sphere(1.0, 1)),
    };
    assert!(bad_k.validate().is_err());
    // Capsule with a == b.
    assert!(Node::capsule(
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
        0.5,
        1
    )
    .validate()
    .is_err());
    // Zero plane normal.
    assert!(Node::plane(Vec3::new(0.0, 0.0, 0.0), 0.0, 1).validate().is_err());
    // Zero rotate axis, non-positive scale, bad torus, oversized rounded-box r.
    let bad_axis = Node::Rotate {
        axis: Vec3::new(0.0, 0.0, 0.0),
        angle: 1.0,
        child: Box::new(Node::sphere(1.0, 1)),
    };
    assert!(bad_axis.validate().is_err());
    let bad_scale = Node::Scale {
        s: 0.0,
        child: Box::new(Node::sphere(1.0, 1)),
    };
    assert!(bad_scale.validate().is_err());
    assert!(Node::torus(0.5, 0.5, 1).validate().is_err());
    assert!(Node::rounded_box(Vec3::new(1.0, 1.0, 1.0), 1.5, 1)
        .validate()
        .is_err());
    // A valid nested spec passes.
    let ok = Node::from_json_str(include_str!("nested_spec.json")).unwrap();
    assert!(ok.validate().is_ok());
}
