//! T2 mesher gates (PART-A-PLAN §5, T2): sphere/box volume and area
//! convergence, watertight 2-manifold census, Euler characteristic,
//! cavity, twin-run byte identity, gradient normals, UV sanity, and
//! the planted-error control (a flipped-winding mutant run through
//! the same census gate must fail it).

use sdf_core::census::{self, gate_census};
use sdf_core::mesh::{mesh, Mesh, MeshParams};
use sdf_core::sha256::sha256_hex;
use sdf_core::spec::Node;
use sdf_core::vec3::Vec3;
use std::f64::consts::PI;

fn params(half: f64, n: usize) -> MeshParams {
    MeshParams::default_for(
        Vec3::new(-half, -half, -half),
        Vec3::new(half, half, half),
        n,
    )
}

fn rel_err(measured: f64, analytic: f64) -> f64 {
    (measured - analytic).abs() / analytic
}

// Gate 1: sphere volume/area convergence. Measured on primo
// (2026-12-05, release build) — see T2-REPORT.md for the table.
// Bands are set from those measurements with headroom, and the 32^3
// error must be strictly smaller than the 16^3 error for both.
#[test]
fn gate_sphere_convergence() {
    let sphere = Node::sphere(1.0, 1);
    let v_exact = 4.0 * PI / 3.0;
    let a_exact = 4.0 * PI;
    let m16 = mesh(&sphere, &params(1.5, 16));
    let m32 = mesh(&sphere, &params(1.5, 32));
    let (v16, a16) = (census::signed_volume(&m16), census::surface_area(&m16));
    let (v32, a32) = (census::signed_volume(&m32), census::surface_area(&m32));
    println!(
        "sphere 16^3: volume {} (rel err {:.6}), area {} (rel err {:.6})",
        v16,
        rel_err(v16, v_exact),
        a16,
        rel_err(a16, a_exact)
    );
    println!(
        "sphere 32^3: volume {} (rel err {:.6}), area {} (rel err {:.6})",
        v32,
        rel_err(v32, v_exact),
        a32,
        rel_err(a32, a_exact)
    );
    assert!(
        rel_err(v32, v_exact) < rel_err(v16, v_exact),
        "volume error must shrink with resolution"
    );
    assert!(
        rel_err(a32, a_exact) < rel_err(a16, a_exact),
        "area error must shrink with resolution"
    );
    // Bands as measured (T2-REPORT.md): volume rel err 1.38% at 16^3
    // and 0.35% at 32^3; area 0.65% at 16^3 and 0.16% at 32^3. The
    // bands below are the brief's targets (~2% / ~0.5% for volume)
    // with headroom over the measurements for area.
    assert!(rel_err(v16, v_exact) < 0.02, "16^3 volume band");
    assert!(rel_err(v32, v_exact) < 0.005, "32^3 volume band");
    assert!(rel_err(a16, a_exact) < 0.015, "16^3 area band");
    assert!(rel_err(a32, a_exact) < 0.005, "32^3 area band");
}

// Gate 2: box volume. Surface nets rounds the box's sharp corners, so
// the band is looser than the sphere's; the centroid must sit at the
// origin within one cell.
#[test]
fn gate_box_volume() {
    let bx = Node::box3(Vec3::new(0.5, 0.75, 1.0), 1);
    let p = MeshParams::default_for(
        Vec3::new(-1.5, -1.5, -1.5),
        Vec3::new(1.5, 1.5, 1.5),
        32,
    );
    let m = mesh(&bx, &p);
    let v = census::signed_volume(&m);
    // Analytic volume: 8 * 0.5 * 0.75 * 1.0 = 3.0. (The T2 brief
    // states 6.0 for this product; that is an arithmetic slip in the
    // brief — 8 * 0.375 = 3.0 — flagged in T2-REPORT.md.)
    println!("box: volume {} (analytic 3.0, rel err {:.6})", v, rel_err(v, 3.0));
    // Measured rel err ~1.1% (corner rounding); band 3%.
    assert!(rel_err(v, 3.0) < 0.03, "box volume band");
    let mut centroid = Vec3::zero();
    for pos in &m.positions {
        centroid = centroid.add(*pos);
    }
    centroid = centroid.scale(1.0 / m.positions.len() as f64);
    let cell = 3.0 / 32.0;
    assert!(
        centroid.length() < cell,
        "centroid {:?} must be within one cell ({}) of the origin",
        centroid,
        cell
    );
    gate_census(&m).unwrap();
}

// Gate 3: manifold / watertight census and Euler characteristic for
// the sphere (genus 0 -> 2) and the torus (genus 1 -> 0).
#[test]
fn gate_manifold_sphere_torus() {
    let sphere = Node::sphere(1.0, 1);
    let m = mesh(&sphere, &params(1.5, 32));
    let report = gate_census(&m).unwrap();
    assert_eq!(report.boundary_edges, 0);
    assert_eq!(report.nonmanifold_edges, 0);
    assert!(report.winding_ok);
    assert_eq!(census::euler(&m), 2, "sphere euler");

    let torus = Node::torus(2.0, 0.5, 1);
    let m = mesh(&torus, &params(3.0, 48));
    let report = gate_census(&m).unwrap();
    assert_eq!(report.boundary_edges, 0);
    assert_eq!(report.nonmanifold_edges, 0);
    assert!(report.winding_ok);
    assert_eq!(census::euler(&m), 0, "torus euler");
    // Torus volume/area cross-check: V = 2 pi^2 R r^2, A = 4 pi^2 R r.
    let v_exact = 2.0 * PI * PI * 2.0 * 0.25;
    let a_exact = 4.0 * PI * PI * 2.0 * 0.5;
    println!(
        "torus 48^3: volume {} (rel err {:.6}), area {} (rel err {:.6})",
        report.volume,
        rel_err(report.volume, v_exact),
        report.area,
        rel_err(report.area, a_exact)
    );
    // Measured: volume rel err 0.89%, area 0.17% at 48^3.
    assert!(rel_err(report.volume, v_exact) < 0.02);
    assert!(rel_err(report.area, a_exact) < 0.01);
}

// Gate 4: cavity — sphere r=1.5 minus sphere r=1.0. Two disjoint
// shells, both closed; volume is the shell volume.
#[test]
fn gate_cavity() {
    let node = Node::subtract(Node::sphere(1.5, 1), Node::sphere(1.0, 2));
    let m = mesh(&node, &params(2.0, 32));
    let report = gate_census(&m).unwrap();
    assert_eq!(report.boundary_edges, 0);
    assert_eq!(report.nonmanifold_edges, 0);
    assert!(report.winding_ok);
    // Two genus-0 shells: euler = 2 + 2.
    assert_eq!(census::euler(&m), 4, "cavity euler (two shells)");
    let v_exact = 4.0 * PI / 3.0 * (1.5f64.powi(3) - 1.0);
    println!(
        "cavity: volume {} (analytic {}, rel err {:.6})",
        report.volume,
        v_exact,
        rel_err(report.volume, v_exact)
    );
    assert!(rel_err(report.volume, v_exact) < 0.005, "cavity volume band");
}

/// Canonical byte dump of a mesh for the twin-run hash: positions,
/// normals, uvs, mats, indices, all little-endian, in stored order.
fn mesh_bytes(m: &Mesh) -> Vec<u8> {
    let mut out = Vec::new();
    for p in &m.positions {
        for c in [p.x, p.y, p.z] {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for n in &m.normals {
        for c in [n.x, n.y, n.z] {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for (u, v) in &m.uvs {
        out.extend_from_slice(&u.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    for mat in &m.mats {
        out.extend_from_slice(&mat.to_le_bytes());
    }
    for idx in &m.indices {
        out.extend_from_slice(&idx.to_le_bytes());
    }
    out
}

// Gate 5: twin-run byte identity.
#[test]
fn gate_twin_run_byte_identity() {
    let node = Node::subtract(Node::sphere(1.5, 1), Node::sphere(1.0, 2));
    let p = params(2.0, 24);
    let a = mesh(&node, &p);
    let b = mesh(&node, &p);
    assert_eq!(a.positions, b.positions);
    assert_eq!(a.normals, b.normals);
    assert_eq!(a.uvs, b.uvs);
    assert_eq!(a.mats, b.mats);
    assert_eq!(a.indices, b.indices);
    assert_eq!(sha256_hex(&mesh_bytes(&a)), sha256_hex(&mesh_bytes(&b)));
}

// Gate 6: sphere vertex normals align with the normalized positions.
#[test]
fn gate_sphere_normals() {
    let sphere = Node::sphere(1.0, 1);
    let m = mesh(&sphere, &params(1.5, 16));
    assert!(!m.positions.is_empty());
    for (p, n) in m.positions.iter().zip(m.normals.iter()) {
        let dot = n.dot(p.normalize());
        assert!(dot > 0.999, "normal {:?} vs position {:?}: dot {}", n, p, dot);
    }
}

// Gate 8: UV sanity — all UVs finite (determinism is gate 5).
#[test]
fn gate_uv_sanity() {
    let sphere = Node::sphere(1.0, 1);
    let mut p = params(1.5, 16);
    p.uv_scale = 0.5;
    let m = mesh(&sphere, &p);
    assert_eq!(m.uvs.len(), m.positions.len());
    for (u, v) in &m.uvs {
        assert!(u.is_finite() && v.is_finite(), "non-finite uv ({}, {})", u, v);
    }
}

// Gate 7 (planted-error control): a mutant mesher with flipped
// triangle winding, run through the SAME census gate, must FAIL it
// while the real mesher passes.
fn mutant_mesh_flipped_winding(node: &Node, p: &MeshParams) -> Mesh {
    let mut m = mesh(node, p);
    for t in 0..m.indices.len() / 3 {
        m.indices.swap(3 * t + 1, 3 * t + 2); // PLANTED ERROR: flipped winding
    }
    m
}

#[test]
fn gate_planted_error_control() {
    let sphere = Node::sphere(1.0, 1);
    let p = params(1.5, 16);
    let real = mesh(&sphere, &p);
    assert!(gate_census(&real).is_ok(), "real mesher must pass the census gate");
    let mutant = mutant_mesh_flipped_winding(&sphere, &p);
    // The mutant's signed volume is the negation of the real one.
    assert!(census::signed_volume(&mutant) < 0.0);
    let res = gate_census(&mutant);
    assert!(
        res.is_err(),
        "planted-error control FAILED: flipped-winding mutant passed the census gate"
    );
    println!("mutant rejected by census gate: {}", res.unwrap_err());
}
