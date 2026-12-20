//! Exact SDF evaluation (Inigo Quilez's analytic formulas), material
//! propagation, and numeric gradients.
//!
//! Material rules:
//! - union: material of the smaller distance (ties → a);
//! - intersect: material of the larger distance (ties → a);
//! - subtract: a's material;
//! - smooth ops: the polynomial blend factor h is computed for (a, b);
//!   the dominant operand (the h ≥ 0.5 side) supplies the material —
//!   for SmoothSubtract the operands are (a, −b), so h ≥ 0.5 means the
//!   minuend a dominates, otherwise the subtracted shape b dominates.

use crate::spec::{Axis, Node};
use crate::vec3::Vec3;

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Polynomial smooth-min blend factor for (a, b):
/// h = clamp(0.5 + 0.5*(b−a)/k, 0, 1); h near 1 means a dominates.
fn smin_h(a: f64, b: f64, k: f64) -> f64 {
    clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0)
}

/// Polynomial smin: mix(b, a, h) − k*h*(1−h).
fn smin(a: f64, b: f64, k: f64) -> f64 {
    let h = smin_h(a, b, k);
    mix(b, a, h) - k * h * (1.0 - h)
}

/// Polynomial smax: −smin(−a, −b, k).
fn smax(a: f64, b: f64, k: f64) -> f64 {
    -smin(-a, -b, k)
}

/// Rotate `p` by `angle` radians about the unit axis `k` (Rodrigues).
fn rodrigues(p: Vec3, k: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    p.scale(c)
        .add(k.cross(p).scale(s))
        .add(k.scale(k.dot(p) * (1.0 - c)))
}

/// Tapered-polyline distance: the minimum over segments of
/// `|p − spine_point(h)| − (ra + h·(rb − ra))`, h the clamped
/// projection parameter. See the `PolylineStroke` variant doc for the
/// exactness statement of this linear-radius form.
fn polyline_distance(points: &[Vec3], radii: &[f64], p: Vec3) -> f64 {
    let mut best = f64::INFINITY;
    for i in 0..points.len() - 1 {
        let a = points[i];
        let ba = points[i + 1].sub(a);
        let pa = p.sub(a);
        let h = clamp(pa.dot(ba) / ba.dot(ba), 0.0, 1.0);
        let d = pa.sub(ba.scale(h)).length() - mix(radii[i], radii[i + 1], h);
        if d < best {
            best = d;
        }
    }
    best
}

/// Cubic Bézier point at parameter t (Bernstein form).
fn bezier_point(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let u = 1.0 - t;
    p0.scale(u * u * u)
        .add(p1.scale(3.0 * u * u * t))
        .add(p2.scale(3.0 * u * t * t))
        .add(p3.scale(t * t * t))
}

/// Repeat fold for one axis: `mod(c + L/2, L) − L/2` with a
/// Euclidean (non-negative) modulus, so negative coordinates fold
/// exactly and deterministically. L == 0 disables the fold.
fn fold_axis(c: f64, l: f64) -> f64 {
    if l > 0.0 {
        (c + 0.5 * l).rem_euclid(l) - 0.5 * l
    } else {
        c
    }
}

/// Array fold for one axis (iq limited repetition): with count > 1,
/// `idx = clamp(round(c/L), 0, count−1)` and the result is
/// `c − idx·L`; count == 1 passes the coordinate through.
fn array_axis(c: f64, count: u32, l: f64) -> f64 {
    if count > 1 {
        let idx = (c / l).round().clamp(0.0, (count - 1) as f64);
        c - idx * l
    } else {
        c
    }
}

/// Shared box tail: given q = |p| − half (componentwise), the exact box
/// distance is |max(q, 0)| + min(max(q.x, q.y, q.z), 0).
fn box_tail(q: Vec3) -> f64 {
    let outside = q.comp_max(Vec3::zero()).length();
    let inside = q.x.max(q.y).max(q.z).min(0.0);
    outside + inside
}

/// Evaluate the field at `p`, returning (signed distance, material id).
pub fn eval(node: &Node, p: Vec3) -> (f64, u32) {
    match node {
        Node::Sphere { r, mat } => (p.length() - r, *mat),
        Node::Box { half, mat } => (box_tail(p.abs().sub(*half)), *mat),
        Node::RoundedBox { half, r, mat } => {
            // iq sdRoundBox: q = |p| − (half − r), box tail, minus r.
            let q = p.abs().sub(half.sub(Vec3::new(*r, *r, *r)));
            (box_tail(q) - r, *mat)
        }
        Node::Capsule { a, b, r, mat } => {
            // iq sdCapsule: project p onto the segment a..b.
            let pa = p.sub(*a);
            let ba = b.sub(*a);
            let h = clamp(pa.dot(ba) / ba.dot(ba), 0.0, 1.0);
            (pa.sub(ba.scale(h)).length() - r, *mat)
        }
        Node::Cylinder { a, b, r, mat } => {
            // iq sdCappedCylinder (segment form, baba normalization).
            let ba = b.sub(*a);
            let pa = p.sub(*a);
            let baba = ba.dot(ba);
            let paba = pa.dot(ba);
            let x = pa.scale(baba).sub(ba.scale(paba)).length() - r * baba;
            let y = (paba - baba * 0.5).abs() - baba * 0.5;
            let x2 = x * x;
            let y2 = y * y * baba;
            let d = if x.max(y) < 0.0 {
                -x2.min(y2)
            } else {
                (if x > 0.0 { x2 } else { 0.0 }) + (if y > 0.0 { y2 } else { 0.0 })
            };
            (d.signum() * d.abs().sqrt() / baba, *mat)
        }
        Node::Torus {
            big_r,
            small_r,
            mat,
        } => {
            let q = Vec3::new((p.x * p.x + p.z * p.z).sqrt() - big_r, p.y, 0.0);
            (q.length() - small_r, *mat)
        }
        Node::Plane { n, h, mat } => (p.dot(n.normalize()) + h, *mat),
        Node::PolylineStroke { points, radii, mat } => {
            (polyline_distance(points, radii, p), *mat)
        }
        Node::BezierStroke {
            p0,
            p1,
            p2,
            p3,
            r0,
            r1,
            mat,
        } => {
            // Fixed 32-segment polyline approximation (a stated
            // evaluation parameter): sample the curve at t = i/32,
            // radius lerped r0→r1 by t, then the polyline distance.
            const SEGMENTS: usize = 32;
            let mut points = Vec::with_capacity(SEGMENTS + 1);
            let mut radii = Vec::with_capacity(SEGMENTS + 1);
            for i in 0..=SEGMENTS {
                let t = i as f64 / SEGMENTS as f64;
                points.push(bezier_point(*p0, *p1, *p2, *p3, t));
                radii.push(mix(*r0, *r1, t));
            }
            (polyline_distance(&points, &radii, p), *mat)
        }
        Node::Revolve { profile } => {
            // Profile plane: x = radial distance from the Y axis,
            // y = height.
            let q = Vec3::new((p.x * p.x + p.z * p.z).sqrt(), p.y, 0.0);
            eval(profile, q)
        }
        Node::Repeat { period, child } => {
            let q = Vec3::new(
                fold_axis(p.x, period.x),
                fold_axis(p.y, period.y),
                fold_axis(p.z, period.z),
            );
            eval(child, q)
        }
        Node::Array {
            count,
            spacing,
            child,
        } => {
            let q = Vec3::new(
                array_axis(p.x, count.0, spacing.x),
                array_axis(p.y, count.1, spacing.y),
                array_axis(p.z, count.2, spacing.z),
            );
            eval(child, q)
        }
        Node::Translate { by, child } => eval(child, p.sub(*by)),
        Node::Rotate {
            axis,
            angle,
            child,
        } => {
            // The field is rotated by +angle, so sample the child at p
            // rotated by −angle about the normalized axis.
            let k = axis.normalize();
            eval(child, rodrigues(p, k, -*angle))
        }
        Node::Scale { s, child } => {
            let (d, m) = eval(child, p.scale(1.0 / s));
            (d * s, m)
        }
        Node::Mirror { axis, child } => {
            let q = match axis {
                Axis::X => Vec3::new(p.x.abs(), p.y, p.z),
                Axis::Y => Vec3::new(p.x, p.y.abs(), p.z),
                Axis::Z => Vec3::new(p.x, p.y, p.z.abs()),
            };
            eval(child, q)
        }
        Node::Union { a, b } => {
            let (da, ma) = eval(a, p);
            let (db, mb) = eval(b, p);
            if da <= db {
                (da, ma)
            } else {
                (db, mb)
            }
        }
        Node::Intersect { a, b } => {
            let (da, ma) = eval(a, p);
            let (db, mb) = eval(b, p);
            if da >= db {
                (da, ma)
            } else {
                (db, mb)
            }
        }
        Node::Subtract { a, b } => {
            let (da, ma) = eval(a, p);
            let (db, _) = eval(b, p);
            (da.max(-db), ma)
        }
        Node::SmoothUnion { k, a, b } => {
            let (da, ma) = eval(a, p);
            let (db, mb) = eval(b, p);
            let h = smin_h(da, db, *k);
            (smin(da, db, *k), if h >= 0.5 { ma } else { mb })
        }
        Node::SmoothIntersect { k, a, b } => {
            let (da, ma) = eval(a, p);
            let (db, mb) = eval(b, p);
            // smax(a, b) = −smin(−a, −b): dominance of a in the smax is
            // dominance of −a in the inner smin.
            let h = smin_h(-da, -db, *k);
            (smax(da, db, *k), if h >= 0.5 { ma } else { mb })
        }
        Node::SmoothSubtract { k, a, b } => {
            let (da, ma) = eval(a, p);
            let (db, mb) = eval(b, p);
            // SmoothSubtract = smax(da, −db); dominance as in SmoothIntersect
            // over the operands (da, −db).
            let h = smin_h(-da, db, *k);
            (smax(da, -db, *k), if h >= 0.5 { ma } else { mb })
        }
    }
}

/// Numeric gradient of the distance field at `p`: central differences
/// with a fixed eps = 1e-5 per axis.
pub fn gradient(node: &Node, p: Vec3) -> Vec3 {
    const EPS: f64 = 1e-5;
    let dx = Vec3::new(EPS, 0.0, 0.0);
    let dy = Vec3::new(0.0, EPS, 0.0);
    let dz = Vec3::new(0.0, 0.0, EPS);
    Vec3::new(
        (eval(node, p.add(dx)).0 - eval(node, p.sub(dx)).0) / (2.0 * EPS),
        (eval(node, p.add(dy)).0 - eval(node, p.sub(dy)).0) / (2.0 * EPS),
        (eval(node, p.add(dz)).0 - eval(node, p.sub(dz)).0) / (2.0 * EPS),
    )
}

/// Surface normal at `p`: the normalized gradient. A zero gradient
/// (e.g. exactly at a primitive's centre) falls back to (0, 1, 0).
pub fn normal(node: &Node, p: Vec3) -> Vec3 {
    let g = gradient(node, p);
    if g.length_squared() == 0.0 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        g.normalize()
    }
}
