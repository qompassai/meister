//! Mechanical mesh census: signed volume, surface area, edge-manifold
//! census, Euler characteristic, and winding consistency. Each check
//! is a function returning measured values; `gate_census` aggregates
//! the pass/fail conditions the gate battery asserts (and the
//! planted-error control must fail).

use crate::mesh::Mesh;
use std::collections::BTreeMap;

fn tri(m: &Mesh, t: usize) -> (u32, u32, u32) {
    (
        m.indices[3 * t],
        m.indices[3 * t + 1],
        m.indices[3 * t + 2],
    )
}

/// Signed volume by the divergence theorem: sum over triangles of
/// dot(v0, cross(v1, v2)) / 6. Positive for outward winding.
pub fn signed_volume(m: &Mesh) -> f64 {
    let mut v = 0.0;
    for t in 0..m.indices.len() / 3 {
        let (a, b, c) = tri(m, t);
        let (p0, p1, p2) = (
            m.positions[a as usize],
            m.positions[b as usize],
            m.positions[c as usize],
        );
        v += p0.dot(p1.cross(p2)) / 6.0;
    }
    v
}

/// Total triangle area.
pub fn surface_area(m: &Mesh) -> f64 {
    let mut a = 0.0;
    for t in 0..m.indices.len() / 3 {
        let (i, j, k) = tri(m, t);
        let (p0, p1, p2) = (
            m.positions[i as usize],
            m.positions[j as usize],
            m.positions[k as usize],
        );
        a += p1.sub(p0).cross(p2.sub(p0)).length() / 2.0;
    }
    a
}

/// Undirected edge census: (total distinct edges, boundary edges with
/// incidence 1, non-manifold edges with incidence > 2). A closed
/// 2-manifold has boundary = 0 and non-manifold = 0.
pub fn edge_census(m: &Mesh) -> (usize, usize, usize) {
    let mut counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in 0..m.indices.len() / 3 {
        let (a, b, c) = tri(m, t);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    let total = counts.len();
    let boundary = counts.values().filter(|&&n| n == 1).count();
    let nonmanifold = counts.values().filter(|&&n| n > 2).count();
    (total, boundary, nonmanifold)
}

/// Euler characteristic V − E + F, with E the undirected edge count.
pub fn euler(m: &Mesh) -> i64 {
    let (edges, _, _) = edge_census(m);
    m.positions.len() as i64 - edges as i64 + (m.indices.len() / 3) as i64
}

/// Winding consistency: every directed edge appears exactly once, and
/// its reverse appears exactly once too — the triangle soup is
/// consistently oriented.
pub fn winding_ok(m: &Mesh) -> bool {
    let mut counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in 0..m.indices.len() / 3 {
        let (a, b, c) = tri(m, t);
        for e in [(a, b), (b, c), (c, a)] {
            *counts.entry(e).or_insert(0) += 1;
        }
    }
    counts
        .iter()
        .all(|(&(u, v), &n)| n == 1 && counts.get(&(v, u)) == Some(&1))
}

/// Measured census values for one mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct CensusReport {
    pub verts: usize,
    pub tris: usize,
    pub volume: f64,
    pub area: f64,
    pub euler: i64,
    pub boundary_edges: usize,
    pub nonmanifold_edges: usize,
    pub winding_ok: bool,
}

/// Aggregate gate: a mesh passes iff it is non-empty, has positive
/// signed volume (outward winding), is a closed 2-manifold
/// (no boundary or non-manifold edges), and is consistently wound.
/// Returns the measured report, or an Err naming every failed check.
pub fn gate_census(m: &Mesh) -> Result<CensusReport, String> {
    let (_, boundary, nonmanifold) = edge_census(m);
    let report = CensusReport {
        verts: m.positions.len(),
        tris: m.indices.len() / 3,
        volume: signed_volume(m),
        area: surface_area(m),
        euler: euler(m),
        boundary_edges: boundary,
        nonmanifold_edges: nonmanifold,
        winding_ok: winding_ok(m),
    };
    let mut failures = Vec::new();
    if report.tris == 0 {
        failures.push("mesh has no triangles".to_string());
    }
    if !(report.volume > 0.0) {
        failures.push(format!(
            "signed volume must be > 0 (outward winding), got {}",
            report.volume
        ));
    }
    if report.boundary_edges != 0 {
        failures.push(format!(
            "boundary edges must be 0, got {}",
            report.boundary_edges
        ));
    }
    if report.nonmanifold_edges != 0 {
        failures.push(format!(
            "non-manifold edges must be 0, got {}",
            report.nonmanifold_edges
        ));
    }
    if !report.winding_ok {
        failures.push("winding is inconsistent (directed-edge census)".to_string());
    }
    if failures.is_empty() {
        Ok(report)
    } else {
        Err(failures.join("; "))
    }
}
