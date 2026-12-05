//! The spec tree: SDF primitives, transforms, and CSG combinators, with
//! JSON parsing, canonical serialization, validation, and the freeze hash
//! (SHA-256 over the canonical JSON bytes).

use crate::json::Value;
use crate::sha256::sha256_hex;
use crate::vec3::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub fn as_str(&self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
            Axis::Z => "z",
        }
    }

    pub fn from_str(s: &str) -> Result<Axis, String> {
        match s {
            "x" => Ok(Axis::X),
            "y" => Ok(Axis::Y),
            "z" => Ok(Axis::Z),
            other => Err(format!("invalid axis '{}'", other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Sphere { r: f64, mat: u32 },
    Box { half: Vec3, mat: u32 },
    RoundedBox { half: Vec3, r: f64, mat: u32 },
    Capsule { a: Vec3, b: Vec3, r: f64, mat: u32 },
    /// Capped cylinder on the segment a..b.
    Cylinder { a: Vec3, b: Vec3, r: f64, mat: u32 },
    /// Axis = +Y, ring in the XZ plane.
    Torus { big_r: f64, small_r: f64, mat: u32 },
    /// Distance = dot(p, n̂) + h; evaluation normalizes n.
    Plane { n: Vec3, h: f64, mat: u32 },
    /// Tapered capsule chain along a polyline spine: the distance is
    /// the minimum over segments of `|p − spine_point(h)| − (ra +
    /// h·(rb − ra))`, with h the clamped projection parameter on the
    /// segment. The zero set is the exact tapered-capsule surface;
    /// the distance values are the standard linear-radius form —
    /// exact for constant radius and on cap / spine-normal planes,
    /// an approximation elsewhere (the radius varies along the spine
    /// direction, which a true distance would have to account for).
    PolylineStroke {
        points: Vec<Vec3>,
        radii: Vec<f64>,
        mat: u32,
    },
    /// Cubic Bézier stroke with end radii r0 (at p0) and r1 (at p3).
    /// The spec is exact; evaluation is a fixed 32-segment polyline
    /// approximation through the curve with the radius lerped
    /// r0→r1 by curve parameter — a stated, deterministic evaluation
    /// parameter, like grid resolution.
    BezierStroke {
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        p3: Vec3,
        r0: f64,
        r1: f64,
        mat: u32,
    },
    /// Revolve the profile about the Y axis: the profile is the
    /// cross-section in the XY plane (x = radial ≥ 0, y = height) and
    /// is evaluated at (sqrt(p.x² + p.z²), p.y, 0). Material comes
    /// from the profile.
    Revolve { profile: Box<Node> },
    /// Domain repetition: per axis with period > 0 the coordinate is
    /// folded into the centred cell, `p' = mod(p + L/2, L) − L/2`;
    /// a period component of 0 disables repetition on that axis.
    /// Exact when the child is contained in its cell; a child that
    /// crosses a cell boundary can overestimate the distance near
    /// the cell faces (the standard domain-fold caveat). Material
    /// comes from the child.
    Repeat { period: Vec3, child: Box<Node> },
    /// Limited repetition (iq): copies of the child sit at
    /// idx·spacing for idx in 0..count−1 per axis (the child is
    /// authored at the origin copy); per axis with count > 1,
    /// `idx = clamp(round(p/L), 0, count−1)` and `p' = p − idx·L`.
    /// Axes with count == 1 pass through. Material from the child.
    Array {
        count: (u32, u32, u32),
        spacing: Vec3,
        child: Box<Node>,
    },
    Translate { by: Vec3, child: Box<Node> },
    /// Radians, right-hand rule; evaluation applies the inverse rotation to p.
    Rotate { axis: Vec3, angle: f64, child: Box<Node> },
    /// Uniform scale, s > 0; eval = eval(child, p/s) * s.
    Scale { s: f64, child: Box<Node> },
    /// Symmetry operator: evaluates the child at the folded point
    /// (that axis' coordinate replaced by its absolute value).
    Mirror { axis: Axis, child: Box<Node> },
    Union { a: Box<Node>, b: Box<Node> },
    Intersect { a: Box<Node>, b: Box<Node> },
    /// a − b.
    Subtract { a: Box<Node>, b: Box<Node> },
    SmoothUnion { k: f64, a: Box<Node>, b: Box<Node> },
    SmoothIntersect { k: f64, a: Box<Node>, b: Box<Node> },
    SmoothSubtract { k: f64, a: Box<Node>, b: Box<Node> },
}

// ---- builder helpers (the enum variants are the API; these are sugar) ----

impl Node {
    pub fn sphere(r: f64, mat: u32) -> Node {
        Node::Sphere { r, mat }
    }
    pub fn box3(half: Vec3, mat: u32) -> Node {
        Node::Box { half, mat }
    }
    pub fn rounded_box(half: Vec3, r: f64, mat: u32) -> Node {
        Node::RoundedBox { half, r, mat }
    }
    pub fn capsule(a: Vec3, b: Vec3, r: f64, mat: u32) -> Node {
        Node::Capsule { a, b, r, mat }
    }
    pub fn cylinder(a: Vec3, b: Vec3, r: f64, mat: u32) -> Node {
        Node::Cylinder { a, b, r, mat }
    }
    pub fn torus(big_r: f64, small_r: f64, mat: u32) -> Node {
        Node::Torus {
            big_r,
            small_r,
            mat,
        }
    }
    pub fn plane(n: Vec3, h: f64, mat: u32) -> Node {
        Node::Plane { n, h, mat }
    }
    pub fn polyline_stroke(points: Vec<Vec3>, radii: Vec<f64>, mat: u32) -> Node {
        Node::PolylineStroke { points, radii, mat }
    }
    pub fn bezier_stroke(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, r0: f64, r1: f64, mat: u32) -> Node {
        Node::BezierStroke {
            p0,
            p1,
            p2,
            p3,
            r0,
            r1,
            mat,
        }
    }
    pub fn revolve(profile: Node) -> Node {
        Node::Revolve {
            profile: Box::new(profile),
        }
    }
    pub fn repeat(period: Vec3, child: Node) -> Node {
        Node::Repeat {
            period,
            child: Box::new(child),
        }
    }
    pub fn array(count: (u32, u32, u32), spacing: Vec3, child: Node) -> Node {
        Node::Array {
            count,
            spacing,
            child: Box::new(child),
        }
    }
    pub fn translate(by: Vec3, child: Node) -> Node {
        Node::Translate {
            by,
            child: Box::new(child),
        }
    }
    pub fn union(a: Node, b: Node) -> Node {
        Node::Union {
            a: Box::new(a),
            b: Box::new(b),
        }
    }
    pub fn subtract(a: Node, b: Node) -> Node {
        Node::Subtract {
            a: Box::new(a),
            b: Box::new(b),
        }
    }
}

// ---- JSON reading ----

fn req<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    v.get(key)
        .ok_or_else(|| format!("missing field '{}'", key))
}

fn req_f64(v: &Value, key: &str) -> Result<f64, String> {
    req(v, key)?
        .as_f64()
        .ok_or_else(|| format!("field '{}' must be a number", key))
}

fn req_mat(v: &Value, key: &str) -> Result<u32, String> {
    let n = req_f64(v, key)?;
    if n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
        return Err(format!("field '{}' must be a non-negative integer", key));
    }
    Ok(n as u32)
}

fn req_vec3(v: &Value, key: &str) -> Result<Vec3, String> {
    match req(v, key)? {
        Value::Array(items) if items.len() == 3 => {
            let mut c = [0.0f64; 3];
            for (i, item) in items.iter().enumerate() {
                c[i] = item
                    .as_f64()
                    .ok_or_else(|| format!("field '{}' must be [x, y, z] numbers", key))?;
            }
            Ok(Vec3::new(c[0], c[1], c[2]))
        }
        _ => Err(format!("field '{}' must be a [x, y, z] array", key)),
    }
}

fn req_child(v: &Value, key: &str) -> Result<Box<Node>, String> {
    Ok(Box::new(Node::from_json(req(v, key)?)?))
}

fn req_points(v: &Value, key: &str) -> Result<Vec<Vec3>, String> {
    match req(v, key)? {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Array(c) if c.len() == 3 => {
                        let mut xyz = [0.0f64; 3];
                        for (i, n) in c.iter().enumerate() {
                            xyz[i] = n.as_f64().ok_or_else(|| {
                                format!("field '{}' must be an array of [x, y, z] points", key)
                            })?;
                        }
                        out.push(Vec3::new(xyz[0], xyz[1], xyz[2]));
                    }
                    _ => {
                        return Err(format!(
                            "field '{}' must be an array of [x, y, z] points",
                            key
                        ))
                    }
                }
            }
            Ok(out)
        }
        _ => Err(format!(
            "field '{}' must be an array of [x, y, z] points",
            key
        )),
    }
}

fn req_f64_array(v: &Value, key: &str) -> Result<Vec<f64>, String> {
    match req(v, key)? {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(
                    item.as_f64()
                        .ok_or_else(|| format!("field '{}' must be an array of numbers", key))?,
                );
            }
            Ok(out)
        }
        _ => Err(format!("field '{}' must be an array of numbers", key)),
    }
}

fn req_count(v: &Value, key: &str) -> Result<(u32, u32, u32), String> {
    match req(v, key)? {
        Value::Array(items) if items.len() == 3 => {
            let mut c = [0u32; 3];
            for (i, item) in items.iter().enumerate() {
                let n = item
                    .as_f64()
                    .ok_or_else(|| format!("field '{}' must be [nx, ny, nz] integers", key))?;
                if n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                    return Err(format!(
                        "field '{}' must be [nx, ny, nz] non-negative integers",
                        key
                    ));
                }
                c[i] = n as u32;
            }
            Ok((c[0], c[1], c[2]))
        }
        _ => Err(format!("field '{}' must be a [nx, ny, nz] array", key)),
    }
}

impl Node {
    pub fn from_json(v: &Value) -> Result<Node, String> {
        let ty = v
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or_else(|| "node is missing string field 'type'".to_string())?;
        let node = match ty {
            "sphere" => Node::Sphere {
                r: req_f64(v, "r")?,
                mat: req_mat(v, "mat")?,
            },
            "box" => Node::Box {
                half: req_vec3(v, "half")?,
                mat: req_mat(v, "mat")?,
            },
            "rounded_box" => Node::RoundedBox {
                half: req_vec3(v, "half")?,
                r: req_f64(v, "r")?,
                mat: req_mat(v, "mat")?,
            },
            "capsule" => Node::Capsule {
                a: req_vec3(v, "a")?,
                b: req_vec3(v, "b")?,
                r: req_f64(v, "r")?,
                mat: req_mat(v, "mat")?,
            },
            "cylinder" => Node::Cylinder {
                a: req_vec3(v, "a")?,
                b: req_vec3(v, "b")?,
                r: req_f64(v, "r")?,
                mat: req_mat(v, "mat")?,
            },
            "torus" => Node::Torus {
                big_r: req_f64(v, "big_r")?,
                small_r: req_f64(v, "small_r")?,
                mat: req_mat(v, "mat")?,
            },
            "plane" => Node::Plane {
                n: req_vec3(v, "n")?,
                h: req_f64(v, "h")?,
                mat: req_mat(v, "mat")?,
            },
            "polyline_stroke" => Node::PolylineStroke {
                points: req_points(v, "points")?,
                radii: req_f64_array(v, "radii")?,
                mat: req_mat(v, "mat")?,
            },
            "bezier_stroke" => Node::BezierStroke {
                p0: req_vec3(v, "p0")?,
                p1: req_vec3(v, "p1")?,
                p2: req_vec3(v, "p2")?,
                p3: req_vec3(v, "p3")?,
                r0: req_f64(v, "r0")?,
                r1: req_f64(v, "r1")?,
                mat: req_mat(v, "mat")?,
            },
            "revolve" => Node::Revolve {
                profile: req_child(v, "profile")?,
            },
            "repeat" => Node::Repeat {
                period: req_vec3(v, "period")?,
                child: req_child(v, "child")?,
            },
            "array" => Node::Array {
                count: req_count(v, "count")?,
                spacing: req_vec3(v, "spacing")?,
                child: req_child(v, "child")?,
            },
            "translate" => Node::Translate {
                by: req_vec3(v, "by")?,
                child: req_child(v, "child")?,
            },
            "rotate" => Node::Rotate {
                axis: req_vec3(v, "axis")?,
                angle: req_f64(v, "angle")?,
                child: req_child(v, "child")?,
            },
            "scale" => Node::Scale {
                s: req_f64(v, "s")?,
                child: req_child(v, "child")?,
            },
            "mirror" => Node::Mirror {
                axis: Axis::from_str(
                    req(v, "axis")?
                        .as_str()
                        .ok_or_else(|| "field 'axis' must be a string".to_string())?,
                )?,
                child: req_child(v, "child")?,
            },
            "union" => Node::Union {
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            "intersect" => Node::Intersect {
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            "subtract" => Node::Subtract {
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            "smooth_union" => Node::SmoothUnion {
                k: req_f64(v, "k")?,
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            "smooth_intersect" => Node::SmoothIntersect {
                k: req_f64(v, "k")?,
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            "smooth_subtract" => Node::SmoothSubtract {
                k: req_f64(v, "k")?,
                a: req_child(v, "a")?,
                b: req_child(v, "b")?,
            },
            other => return Err(format!("unknown node type '{}'", other)),
        };
        Ok(node)
    }

    /// Parse a spec from JSON text.
    pub fn from_json_str(text: &str) -> Result<Node, String> {
        Node::from_json(&crate::json::parse(text)?)
    }

    // ---- canonical JSON writing (fixed field order per variant) ----

    fn to_value(&self) -> Value {
        fn num(n: f64) -> Value {
            Value::Number(n)
        }
        fn mat(m: u32) -> Value {
            Value::Number(m as f64)
        }
        fn vec(v: Vec3) -> Value {
            Value::Array(vec![num(v.x), num(v.y), num(v.z)])
        }
        fn obj(pairs: Vec<(&str, Value)>) -> Value {
            Value::Object(
                pairs
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
            )
        }
        fn ty(s: &str) -> (&str, Value) {
            ("type", Value::String(s.to_string()))
        }
        match self {
            Node::Sphere { r, mat: m } => obj(vec![ty("sphere"), ("r", num(*r)), ("mat", mat(*m))]),
            Node::Box { half, mat: m } => {
                obj(vec![ty("box"), ("half", vec(*half)), ("mat", mat(*m))])
            }
            Node::RoundedBox { half, r, mat: m } => obj(vec![
                ty("rounded_box"),
                ("half", vec(*half)),
                ("r", num(*r)),
                ("mat", mat(*m)),
            ]),
            Node::Capsule { a, b, r, mat: m } => obj(vec![
                ty("capsule"),
                ("a", vec(*a)),
                ("b", vec(*b)),
                ("r", num(*r)),
                ("mat", mat(*m)),
            ]),
            Node::Cylinder { a, b, r, mat: m } => obj(vec![
                ty("cylinder"),
                ("a", vec(*a)),
                ("b", vec(*b)),
                ("r", num(*r)),
                ("mat", mat(*m)),
            ]),
            Node::Torus {
                big_r,
                small_r,
                mat: m,
            } => obj(vec![
                ty("torus"),
                ("big_r", num(*big_r)),
                ("small_r", num(*small_r)),
                ("mat", mat(*m)),
            ]),
            Node::Plane { n, h, mat: m } => obj(vec![
                ty("plane"),
                ("n", vec(*n)),
                ("h", num(*h)),
                ("mat", mat(*m)),
            ]),
            Node::PolylineStroke {
                points,
                radii,
                mat: m,
            } => obj(vec![
                ty("polyline_stroke"),
                (
                    "points",
                    Value::Array(points.iter().map(|p| vec(*p)).collect()),
                ),
                (
                    "radii",
                    Value::Array(radii.iter().map(|r| num(*r)).collect()),
                ),
                ("mat", mat(*m)),
            ]),
            Node::BezierStroke {
                p0,
                p1,
                p2,
                p3,
                r0,
                r1,
                mat: m,
            } => obj(vec![
                ty("bezier_stroke"),
                ("p0", vec(*p0)),
                ("p1", vec(*p1)),
                ("p2", vec(*p2)),
                ("p3", vec(*p3)),
                ("r0", num(*r0)),
                ("r1", num(*r1)),
                ("mat", mat(*m)),
            ]),
            Node::Revolve { profile } => obj(vec![
                ty("revolve"),
                ("profile", profile.to_value()),
            ]),
            Node::Repeat { period, child } => obj(vec![
                ty("repeat"),
                ("period", vec(*period)),
                ("child", child.to_value()),
            ]),
            Node::Array {
                count,
                spacing,
                child,
            } => obj(vec![
                ty("array"),
                (
                    "count",
                    Value::Array(vec![
                        num(count.0 as f64),
                        num(count.1 as f64),
                        num(count.2 as f64),
                    ]),
                ),
                ("spacing", vec(*spacing)),
                ("child", child.to_value()),
            ]),
            Node::Translate { by, child } => obj(vec![
                ty("translate"),
                ("by", vec(*by)),
                ("child", child.to_value()),
            ]),
            Node::Rotate {
                axis,
                angle,
                child,
            } => obj(vec![
                ty("rotate"),
                ("axis", vec(*axis)),
                ("angle", num(*angle)),
                ("child", child.to_value()),
            ]),
            Node::Scale { s, child } => obj(vec![
                ty("scale"),
                ("s", num(*s)),
                ("child", child.to_value()),
            ]),
            Node::Mirror { axis, child } => obj(vec![
                ty("mirror"),
                ("axis", Value::String(axis.as_str().to_string())),
                ("child", child.to_value()),
            ]),
            Node::Union { a, b } => obj(vec![
                ty("union"),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
            Node::Intersect { a, b } => obj(vec![
                ty("intersect"),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
            Node::Subtract { a, b } => obj(vec![
                ty("subtract"),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
            Node::SmoothUnion { k, a, b } => obj(vec![
                ty("smooth_union"),
                ("k", num(*k)),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
            Node::SmoothIntersect { k, a, b } => obj(vec![
                ty("smooth_intersect"),
                ("k", num(*k)),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
            Node::SmoothSubtract { k, a, b } => obj(vec![
                ty("smooth_subtract"),
                ("k", num(*k)),
                ("a", a.to_value()),
                ("b", b.to_value()),
            ]),
        }
    }

    pub fn to_canonical_json(&self) -> String {
        self.to_value().to_canonical_string()
    }

    /// Freeze hash: SHA-256 hex of the canonical JSON bytes.
    pub fn freeze_hash(&self) -> String {
        sha256_hex(self.to_canonical_json().as_bytes())
    }

    // ---- validation ----

    pub fn validate(&self) -> Result<(), String> {
        fn fin(v: f64, what: &str) -> Result<(), String> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(format!("{} must be finite, got {}", what, v))
            }
        }
        fn fin3(v: Vec3, what: &str) -> Result<(), String> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(format!("{} must have finite components", what))
            }
        }
        match self {
            Node::Sphere { r, .. } => {
                fin(*r, "sphere r")?;
                if *r <= 0.0 {
                    return Err("sphere r must be > 0".to_string());
                }
            }
            Node::Box { half, .. } => {
                fin3(*half, "box half")?;
                if half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
                    return Err("box half components must be > 0".to_string());
                }
            }
            Node::RoundedBox { half, r, .. } => {
                fin3(*half, "rounded box half")?;
                fin(*r, "rounded box r")?;
                if half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
                    return Err("rounded box half components must be > 0".to_string());
                }
                let min_half = half.x.min(half.y).min(half.z);
                if *r < 0.0 || *r > min_half {
                    return Err("rounded box r must satisfy 0 <= r <= min(half)".to_string());
                }
            }
            Node::Capsule { a, b, r, .. } | Node::Cylinder { a, b, r, .. } => {
                fin3(*a, "segment a")?;
                fin3(*b, "segment b")?;
                fin(*r, "segment r")?;
                if *r <= 0.0 {
                    return Err("capsule/cylinder r must be > 0".to_string());
                }
                if *a == *b {
                    return Err("capsule/cylinder endpoints a and b must differ".to_string());
                }
            }
            Node::Torus {
                big_r, small_r, ..
            } => {
                fin(*big_r, "torus big_r")?;
                fin(*small_r, "torus small_r")?;
                if !(*big_r > *small_r && *small_r > 0.0) {
                    return Err("torus must satisfy big_r > small_r > 0".to_string());
                }
            }
            Node::Plane { n, h, .. } => {
                fin3(*n, "plane n")?;
                fin(*h, "plane h")?;
                if n.length_squared() == 0.0 {
                    return Err("plane normal must be non-zero".to_string());
                }
            }
            Node::PolylineStroke { points, radii, .. } => {
                if points.len() < 2 {
                    return Err("polyline_stroke needs at least 2 points".to_string());
                }
                if radii.len() != points.len() {
                    return Err(format!(
                        "polyline_stroke radii length {} must equal points length {}",
                        radii.len(),
                        points.len()
                    ));
                }
                for (i, p) in points.iter().enumerate() {
                    fin3(*p, "polyline_stroke point")?;
                    if i > 0 && *p == points[i - 1] {
                        return Err(format!(
                            "polyline_stroke consecutive points {} and {} must differ",
                            i - 1,
                            i
                        ));
                    }
                }
                for r in radii {
                    fin(*r, "polyline_stroke radius")?;
                    if *r <= 0.0 {
                        return Err("polyline_stroke radii must be > 0".to_string());
                    }
                }
            }
            Node::BezierStroke {
                p0,
                p1,
                p2,
                p3,
                r0,
                r1,
                ..
            } => {
                for (p, what) in [
                    (*p0, "bezier_stroke p0"),
                    (*p1, "bezier_stroke p1"),
                    (*p2, "bezier_stroke p2"),
                    (*p3, "bezier_stroke p3"),
                ] {
                    fin3(p, what)?;
                }
                fin(*r0, "bezier_stroke r0")?;
                fin(*r1, "bezier_stroke r1")?;
                if *r0 <= 0.0 || *r1 <= 0.0 {
                    return Err("bezier_stroke radii must be > 0".to_string());
                }
                if *p0 == *p1 && *p1 == *p2 && *p2 == *p3 {
                    return Err(
                        "bezier_stroke control points must not all be coincident".to_string(),
                    );
                }
            }
            Node::Revolve { profile } => profile.validate()?,
            Node::Repeat { period, child } => {
                fin3(*period, "repeat period")?;
                if period.x < 0.0 || period.y < 0.0 || period.z < 0.0 {
                    return Err("repeat period components must be >= 0".to_string());
                }
                if period.x == 0.0 && period.y == 0.0 && period.z == 0.0 {
                    return Err("repeat period must have at least one component > 0".to_string());
                }
                child.validate()?;
            }
            Node::Array {
                count,
                spacing,
                child,
            } => {
                fin3(*spacing, "array spacing")?;
                let counts = [count.0, count.1, count.2];
                let comps = [spacing.x, spacing.y, spacing.z];
                for i in 0..3 {
                    if counts[i] == 0 {
                        return Err("array counts must be >= 1".to_string());
                    }
                    if counts[i] > 1 && comps[i] <= 0.0 {
                        return Err(
                            "array spacing must be > 0 on axes with count > 1".to_string(),
                        );
                    }
                }
                child.validate()?;
            }
            Node::Translate { by, child } => {
                fin3(*by, "translate by")?;
                child.validate()?;
            }
            Node::Rotate {
                axis,
                angle,
                child,
            } => {
                fin3(*axis, "rotate axis")?;
                fin(*angle, "rotate angle")?;
                if axis.length_squared() == 0.0 {
                    return Err("rotate axis must be non-zero".to_string());
                }
                child.validate()?;
            }
            Node::Scale { s, child } => {
                fin(*s, "scale s")?;
                if *s <= 0.0 {
                    return Err("scale s must be > 0".to_string());
                }
                child.validate()?;
            }
            Node::Mirror { child, .. } => child.validate()?,
            Node::Union { a, b } | Node::Intersect { a, b } | Node::Subtract { a, b } => {
                a.validate()?;
                b.validate()?;
            }
            Node::SmoothUnion { k, a, b }
            | Node::SmoothIntersect { k, a, b }
            | Node::SmoothSubtract { k, a, b } => {
                fin(*k, "smooth k")?;
                if *k <= 0.0 {
                    return Err("smooth k must be > 0".to_string());
                }
                a.validate()?;
                b.validate()?;
            }
        }
        Ok(())
    }
}
