//! `.mcsg` interchange reader (Tranche T5b) — **donor interchange
//! only**: this reader exists so that files the Owner authors in
//! MagicaCSG under a commercial (beta) licence can be read by the
//! estate evaluator. It is **not** a route around the demo's
//! noncommercial licence — nothing modelled under the demo licence
//! ships, regardless of what tool reads the file.
//!
//! The format is transparent plain text (verdict (a) of
//! `part-a-mcsg-feasibility.md`): quoted keys, `{ }` objects,
//! `[ ]` arrays, no commas between members, `//` line comments,
//! `[--[ … ]--]` bracketed literals. The grammar reference of
//! record is the estate `dotmcsg` crate's FORMAT.md (used as a
//! reference only; this reader is hand-rolled in-crate, zero
//! external dependencies, in the same style as the rest of
//! sdf-core). This module parses a document into ordered stroke
//! groups and maps the strokes onto the kernel tree ([`Node`]).
//!
//! Calibration conventions (see T5B-REPORT.md for the evidence per
//! item; anything not pinned by evidence is marked there as
//! CALIBRATION-UNVERIFIED):
//!
//! - `s` is the shape's **full size** per axis (half-extents are
//!   `s / 2`). Pinned by internal consistency: a `jt` stroke's
//!   `s.x` equals its `line_w` (a width) exactly, and path
//!   strokes' `s` equals half the control-polygon extent.
//! - `blend` is the polynomial smooth-min radius `k` in world
//!   units, as written (FORMAT.md: written as an absolute `%.2f`;
//!   values scale with the file's geometry).
//! - `r` is a row-major 3×3 rotation; the world transform is
//!   `p ↦ t + R · local`. The wrapper is `Translate(t) ∘
//!   Rotate(axis-angle of R)` (plus `Mirror` folds inside, from
//!   the `mx`/`my`/`mz` flags or the `m` mirror mask).
//! - Path strokes (`line`/`line3`/`bezier`/`bezier3`): control
//!   points are `v1..v{cpn-1}` in world-unit offsets from the
//!   stroke origin, with an implicit first point at the origin;
//!   the tube radius is `line_w / 2`. `s` on a path stroke is a
//!   derived bounding field, not geometry, and is ignored.
//! - `polygon`/`bpoly`/`circle` are 2D profiles extruded along
//!   local Z with depth `s.z`; a `polygon` without `n` defaults
//!   to 6 sides (CALIBRATION-UNVERIFIED).
//! - `rgb` → material id by first-appearance order of distinct
//!   RGB triples among *mapped* strokes, starting at 1; a stroke
//!   with no (parseable) `rgb` gets material 0.
//!
//! Unmapped is loud, never silent: any stroke whose semantics do
//! not fit the kernel (non-uniform sphere = ellipsoid, `rep`
//! strokes, `chr`/`svg`/nested-`csg` shapes, cone/hole/shell
//! modifiers, …) is returned in [`MapOutcome::unmapped`] with a
//! named reason. A document with zero mappable geometry strokes
//! is an `Err`.

use crate::spec::{Axis, Node};
use crate::vec3::Vec3;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Parsed model
// ---------------------------------------------------------------------------

/// One `.mcsg` stroke: the raw `type` token plus every member as a
/// key → string map (insertion order preserved; first occurrence
/// of a repeated key wins). Non-string member values (objects,
/// arrays) cannot be represented in the map; they are counted as
/// unknown keys at parse time and dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct McsgStroke {
    pub attrs: Vec<(String, String)>,
}

impl McsgStroke {
    /// Raw member value by key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The shape token (`type` member); `""` when absent.
    pub fn shape(&self) -> &str {
        self.get("type").unwrap_or("")
    }

    /// The boolean mode token: `add` (default), `sub`, `inter`,
    /// `rep`, or any other token as written.
    pub fn mode(&self) -> &str {
        self.get("mode").unwrap_or("add")
    }

    /// The profile operation token: `extrude` (default), `revolve`,
    /// `torus`, `helix`, `sweep`, or any other token as written.
    pub fn op(&self) -> &str {
        self.get("op").unwrap_or("extrude")
    }

    /// The soft-min blend radius, 0 when absent. A malformed value
    /// is an `Err` naming the stroke's shape and the bad text.
    pub fn blend(&self) -> Result<f64, String> {
        match self.get("blend") {
            None => Ok(0.0),
            Some(text) => text
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("stroke '{}': bad blend value '{}'", self.shape(), text)),
        }
    }

    /// The stroke colour as `[R, G, B]` bytes (a 4th alpha byte,
    /// when present, is ignored). `None` when absent or malformed.
    pub fn rgb(&self) -> Option<[u8; 3]> {
        let text = self.get("rgb")?;
        let mut parts = text.split_whitespace();
        let mut out = [0u8; 3];
        for slot in out.iter_mut() {
            *slot = parts.next()?.parse::<u8>().ok()?;
        }
        Some(out)
    }

    /// Exactly `N` whitespace-separated floats from member `key`:
    /// `Ok(None)` when the member is absent, `Err` (with context)
    /// when it is malformed or has the wrong count.
    pub fn floats<const N: usize>(&self, key: &str) -> Result<Option<[f64; N]>, String> {
        let Some(text) = self.get(key) else {
            return Ok(None);
        };
        let mut out = [0.0f64; N];
        let mut count = 0usize;
        for part in text.split_whitespace() {
            if count >= N {
                return Err(format!(
                    "stroke '{}': key '{}' expects {} numbers, found more in '{}'",
                    self.shape(),
                    key,
                    N,
                    text
                ));
            }
            out[count] = part.parse::<f64>().map_err(|_| {
                format!(
                    "stroke '{}': key '{}' has a bad number in '{}'",
                    self.shape(),
                    key,
                    text
                )
            })?;
            count += 1;
        }
        if count != N {
            return Err(format!(
                "stroke '{}': key '{}' expects {} numbers, found {} in '{}'",
                self.shape(),
                key,
                N,
                count,
                text
            ));
        }
        Ok(Some(out))
    }

    /// The rotation matrix `r` (9 floats, row-major), when present.
    pub fn rotation(&self) -> Result<Option<[f64; 9]>, String> {
        self.floats::<9>("r")
    }

    /// The translation `t` (3 floats), when present.
    pub fn translation(&self) -> Result<Option<[f64; 3]>, String> {
        self.floats::<3>("t")
    }

    /// The size `s` (3 floats, full size per axis), when present.
    pub fn scale(&self) -> Result<Option<[f64; 3]>, String> {
        self.floats::<3>("s")
    }
}

/// A parsed `.mcsg` document: the `csg` stroke groups in order,
/// plus parse bookkeeping (unknown keys tolerated and counted,
/// non-`csg` sections skipped and named).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McsgDoc {
    pub groups: Vec<Vec<McsgStroke>>,
    /// Members whose key is not in the known-key set, plus stroke
    /// members with non-string values, across all strokes.
    pub unknown_keys: usize,
    /// Top-level section names in the order seen.
    pub sections: Vec<String>,
    /// Sections other than `csg` (parsed generically, skipped).
    pub skipped_sections: Vec<String>,
}

impl McsgDoc {
    /// Total strokes across all groups.
    pub fn stroke_count(&self) -> usize {
        self.groups.iter().map(|g| g.len()).sum()
    }
}

// ---------------------------------------------------------------------------
// Tokenizer / parser (grammar after dotmcsg's FORMAT.md)
// ---------------------------------------------------------------------------

/// Generic value tree for sections we do not model.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Literal(String),
    Object(Vec<(String, Value)>),
    Array(Vec<Value>),
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str) -> Cursor<'a> {
        Cursor {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn location(&self) -> (usize, usize) {
        let consumed = &self.bytes[..self.pos.min(self.bytes.len())];
        let line = consumed.iter().filter(|&&b| b == b'\n').count() + 1;
        let col = consumed
            .iter()
            .rev()
            .position(|&b| b == b'\n')
            .map_or(consumed.len(), |i| i)
            + 1;
        (line, col)
    }

    fn err<T>(&self, message: &str) -> Result<T, String> {
        let (line, col) = self.location();
        Err(format!(
            "mcsg parse error at line {}, column {}: {}",
            line, col, message
        ))
    }

    /// Skip whitespace, `//` line comments, and — as a tolerance
    /// beyond the documented grammar (some writers emit them) —
    /// commas.
    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r' | b'\n' | b',') => self.pos += 1,
                Some(b'/') if self.bytes.get(self.pos + 1) == Some(&b'/') => {
                    match self.bytes[self.pos..].iter().position(|&b| b == b'\n') {
                        Some(off) => self.pos += off + 1,
                        None => self.pos = self.bytes.len(),
                    }
                }
                _ => return,
            }
        }
    }

    fn expect(&mut self, byte: u8, message: &str) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            self.err(message)
        }
    }

    /// A quoted string; the format has no escapes, so `"` ends it.
    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"', "expected '\"'")?;
        let start = self.pos;
        match self.bytes[start..].iter().position(|&b| b == b'"') {
            Some(off) => {
                self.pos = start + off + 1;
                String::from_utf8(self.bytes[start..start + off].to_vec())
                    .map_err(|_| "mcsg parse error: string is not valid UTF-8".to_string())
            }
            None => self.err("unterminated string"),
        }
    }

    fn parse_literal(&mut self) -> Result<String, String> {
        if !self.bytes[self.pos..].starts_with(b"[--[") {
            return self.err("expected '[--['");
        }
        self.pos += 4;
        let start = self.pos;
        let hay = &self.bytes[start..];
        let mut found = None;
        if hay.len() >= 4 {
            for i in 0..=hay.len() - 4 {
                if &hay[i..i + 4] == b"]--]" {
                    found = Some(i);
                    break;
                }
            }
        }
        match found {
            Some(off) => {
                self.pos = start + off + 4;
                String::from_utf8(hay[..off].to_vec())
                    .map_err(|_| "mcsg parse error: literal is not valid UTF-8".to_string())
            }
            None => self.err("unterminated bracketed literal"),
        }
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        self.skip_trivia();
        match self.peek() {
            Some(b'"') => Ok(Value::Str(self.parse_string()?)),
            Some(b'{') => self.parse_object(),
            Some(b'[') if self.bytes[self.pos..].starts_with(b"[--[") => {
                Ok(Value::Literal(self.parse_literal()?))
            }
            Some(b'[') => self.parse_array(),
            Some(other) => self.err(&format!(
                "expected a value, found {:?}",
                other as char
            )),
            None => self.err("expected a value, found end of input"),
        }
    }

    fn parse_object(&mut self) -> Result<Value, String> {
        self.expect(b'{', "expected '{'")?;
        let mut members = Vec::new();
        loop {
            self.skip_trivia();
            match self.peek() {
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(members));
                }
                Some(b'"') => {
                    let key = self.parse_string()?;
                    self.skip_trivia();
                    self.expect(b':', "expected ':' after an object key")?;
                    let value = self.parse_value()?;
                    members.push((key, value));
                }
                Some(other) => {
                    return self.err(&format!(
                        "expected a key or '}}', found {:?}",
                        other as char
                    ))
                }
                None => return self.err("unterminated object"),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Value, String> {
        self.expect(b'[', "expected '['")?;
        let mut values = Vec::new();
        loop {
            self.skip_trivia();
            match self.peek() {
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(values));
                }
                Some(_) => values.push(self.parse_value()?),
                None => return self.err("unterminated array"),
            }
        }
    }
}

/// Keys named by FORMAT.md or observed in real files. Anything
/// else in a stroke is tolerated and counted as unknown.
fn is_known_key(key: &str) -> bool {
    matches!(
        key,
        "type"
            | "mode"
            | "subtype"
            | "op"
            | "name"
            | "rgb"
            | "mtl"
            | "blend"
            | "m"
            | "lm"
            | "mx"
            | "my"
            | "mz"
            | "half"
            | "hidden"
            | "r"
            | "t"
            | "s"
            | "n"
            | "star%"
            | "bevel%"
            | "bevel"
            | "bevel_v"
            | "round%"
            | "round"
            | "round_v"
            | "hole%"
            | "hole"
            | "hole_v"
            | "shell%"
            | "shell"
            | "shell_v"
            | "cone%"
            | "cone"
            | "cone_v"
            | "cone_iso"
            | "cone_ell"
            | "power"
            | "top_v%"
            | "top_w%"
            | "edge_chamfer%"
            | "curved"
            | "line_t"
            | "line_w"
            | "poly"
            | "sid"
            | "sub_n"
            | "closed"
            | "d2"
            | "pass"
            | "overridden"
            | "rotx90"
            | "blend_mirror"
            | "blend_array"
            | "blend_chamfer"
            | "blend_groove"
            | "blend_offset"
            | "blend_soft"
            | "groove_h"
            | "mod"
            | "array"
            | "array_sp"
            | "radial"
            | "radial_r"
            | "radial_span"
            | "v_n"
            | "v"
            | "v_s"
            | "v_q"
            | "v_color"
            | "v_r"
            | "v_c"
            | "v_3d"
            | "path_size_con"
            | "path_auto"
            | "path_loop"
            | "path_d"
            | "path_h"
            | "path_w"
            | "path_c"
            | "path_dim"
            | "helix_n"
            | "helix_s"
            | "helix_z"
            | "rev_r"
            | "rev_span"
            | "rev_rot"
            | "text"
            | "cpn"
            | "cp3d"
    ) || (key.len() >= 2
        && key.starts_with('v')
        && key[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Parse `.mcsg` source text into a document. Errors are
/// `Err(String)` with line/column context — never a panic.
pub fn parse_document(text: &str) -> Result<McsgDoc, String> {
    let mut cursor = Cursor::new(text);
    let mut doc = McsgDoc::default();
    loop {
        cursor.skip_trivia();
        if cursor.at_end() {
            break;
        }
        let name = cursor.parse_string()?;
        cursor.skip_trivia();
        cursor.expect(b':', "expected ':' after a section key")?;
        let value = cursor.parse_value()?;
        doc.sections.push(name.clone());
        if name == "csg" {
            let groups = value
                .as_array()
                .ok_or_else(|| "mcsg: section 'csg' must be an array of groups".to_string())?;
            for group in groups {
                let strokes = group.as_array().ok_or_else(|| {
                    "mcsg: 'csg' groups must be arrays of stroke objects".to_string()
                })?;
                let mut out = Vec::with_capacity(strokes.len());
                for stroke in strokes {
                    let members = stroke.as_object().ok_or_else(|| {
                        "mcsg: 'csg' strokes must be objects".to_string()
                    })?;
                    let mut attrs: Vec<(String, String)> = Vec::new();
                    for (key, val) in members {
                        match val {
                            Value::Str(s) => {
                                if !is_known_key(key) {
                                    doc.unknown_keys += 1;
                                }
                                if attrs.iter().all(|(k, _)| k != key) {
                                    attrs.push((key.clone(), s.clone()));
                                }
                            }
                            Value::Literal(s) => {
                                if !is_known_key(key) {
                                    doc.unknown_keys += 1;
                                }
                                if attrs.iter().all(|(k, _)| k != key) {
                                    attrs.push((key.clone(), s.clone()));
                                }
                            }
                            Value::Object(_) | Value::Array(_) => {
                                // Not representable in the key→string
                                // map: tolerated, counted as unknown.
                                doc.unknown_keys += 1;
                            }
                        }
                    }
                    out.push(McsgStroke { attrs });
                }
                doc.groups.push(out);
            }
        } else {
            doc.skipped_sections.push(name);
        }
    }
    Ok(doc)
}

impl Value {
    fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(members) => Some(members),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Semantic mapping onto the kernel tree
// ---------------------------------------------------------------------------

/// The result of mapping a document: the folded kernel tree, how
/// many strokes mapped, and every stroke that did not — with a
/// named reason, in document order.
#[derive(Clone, Debug)]
pub struct MapOutcome {
    pub spec: Node,
    pub mapped: usize,
    pub unmapped: Vec<(String, String)>,
}

/// A mapping failure for one stroke: the reason it is unmapped.
type Unmapped = String;

fn unmapped<T>(reason: impl Into<String>) -> Result<T, Unmapped> {
    Err(reason.into())
}

/// A `%`-suffixed unit-interval modifier, when present and
/// non-zero (e.g. `hole%`: "0.45"). Malformed text counts as
/// present with value 0 — the modifier key's presence is what
/// changes the shape's topology, so presence is the loud signal.
fn pct_present(stroke: &McsgStroke, key: &str) -> bool {
    match stroke.get(key) {
        None => false,
        Some(text) => text.trim().parse::<f64>().map_or(true, |v| v != 0.0),
    }
}

fn pct_value(stroke: &McsgStroke, key: &str) -> f64 {
    stroke
        .get(key)
        .and_then(|text| text.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The stroke's `s` as a Vec3 (full size per axis), or the reason
/// the stroke cannot be sized.
fn size_of(stroke: &McsgStroke) -> Result<Vec3, Unmapped> {
    match stroke.scale() {
        Ok(Some(s)) => Ok(Vec3::new(s[0], s[1], s[2])),
        Ok(None) => unmapped("missing 's' (size)"),
        Err(e) => unmapped(e),
    }
}

/// Two size components are "equal" for the uniform/circular checks
/// at the file's own precision (values are written to ~6 decimals).
fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}

/// Convert a row-major 3×3 rotation matrix to (axis, angle) for
/// the kernel's `Rotate` node. `Ok(None)` for the identity.
/// Non-orthonormal or reflecting matrices are unmapped: the
/// kernel has no general linear transform, by design.
fn matrix_to_axis_angle(r: &[f64; 9]) -> Result<Option<(Vec3, f64)>, Unmapped> {
    // Columns of R (row-major storage): c_i = (r[i], r[3+i], r[6+i]).
    let cols = [
        Vec3::new(r[0], r[3], r[6]),
        Vec3::new(r[1], r[4], r[7]),
        Vec3::new(r[2], r[5], r[8]),
    ];
    for c in cols {
        if (c.length() - 1.0).abs() > 1e-3 {
            return unmapped("rotation matrix 'r' is not orthonormal (scaled rotation)");
        }
    }
    let det = cols[0].dot(cols[1].cross(cols[2]));
    if det < 0.0 {
        return unmapped(
            "rotation matrix 'r' has negative determinant (reflection); use the mirror keys instead",
        );
    }
    let trace = r[0] + r[4] + r[8];
    let cos = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0);
    let angle = cos.acos();
    if angle < 1e-9 {
        return Ok(None);
    }
    let axis = if angle > std::f64::consts::PI - 1e-6 {
        // Near π: recover the axis from the diagonal.
        let mut a = Vec3::new(
            (r[0] + 1.0).max(0.0).sqrt() / 2.0,
            (r[4] + 1.0).max(0.0).sqrt() / 2.0,
            (r[8] + 1.0).max(0.0).sqrt() / 2.0,
        );
        // Signs from the off-diagonals.
        if r[1] + r[3] < 0.0 {
            a.y = -a.y;
        }
        if r[2] + r[6] < 0.0 {
            a.z = -a.z;
        }
        if a.length_squared() == 0.0 {
            return unmapped("rotation matrix 'r': cannot recover axis near π");
        }
        a.normalize()
    } else {
        let s = 2.0 * angle.sin();
        Vec3::new(r[7] - r[5], r[2] - r[6], r[3] - r[1]).scale(1.0 / s)
    };
    Ok(Some((axis, angle)))
}

/// Wrap a stroke's local node in its mirror / rotation /
/// translation placement. Mirror folds sit innermost (they act in
/// the stroke's local frame), then rotation, then translation:
/// `world = t + R · mirror(local)`.
fn apply_transform(stroke: &McsgStroke, mut node: Node) -> Result<Node, Unmapped> {
    // Mirror flags: old-format mx/my/mz ("1") and the `m` mask
    // (bit 0 X, bit 1 Y, bit 2 Z, per FORMAT.md).
    let mut mask: u32 = match stroke.get("m") {
        None => 0,
        Some(text) => text
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("stroke '{}': bad 'm' mask '{}'", stroke.shape(), text))?,
    };
    for (i, key) in ["mx", "my", "mz"].iter().enumerate() {
        if stroke.get(key).map_or(false, |v| v.trim() != "0") {
            mask |= 1 << i;
        }
    }
    if stroke.get("lm").map_or(false, |v| v.trim() != "0") {
        return unmapped("symmetry mask 'lm' is set; its semantics are not pinned by the evidence");
    }
    for (bit, axis) in [(1u32, Axis::X), (2, Axis::Y), (4, Axis::Z)] {
        if mask & bit != 0 {
            node = Node::Mirror {
                axis,
                child: Box::new(node),
            };
        }
    }
    if let Some(r) = stroke.rotation().map_err(|e| e)? {
        if let Some((axis, angle)) = matrix_to_axis_angle(&r)? {
            node = Node::Rotate {
                axis,
                angle,
                child: Box::new(node),
            };
        }
    }
    if let Some(t) = stroke.translation().map_err(|e| e)? {
        let by = Vec3::new(t[0], t[1], t[2]);
        if by != Vec3::zero() {
            node = Node::Translate {
                by,
                child: Box::new(node),
            };
        }
    }
    Ok(node)
}

/// The control points of a path stroke: the implicit origin plus
/// `v1..v{cpn-1}` (`cpn` = control-point count including the
/// origin). When `cpn` is absent the count is inferred from the
/// `v` keys present.
fn path_points(stroke: &McsgStroke) -> Result<Vec<Vec3>, Unmapped> {
    let mut points = vec![Vec3::zero()];
    let mut idx = 1usize;
    loop {
        let key = format!("v{}", idx);
        match stroke.floats::<3>(&key) {
            Ok(Some(p)) => {
                points.push(Vec3::new(p[0], p[1], p[2]));
                idx += 1;
            }
            Ok(None) => break,
            Err(e) => return unmapped(e),
        }
    }
    if let Some(text) = stroke.get("cpn") {
        if let Ok(cpn) = text.trim().parse::<usize>() {
            if cpn != points.len() {
                return unmapped(format!(
                    "control-point count 'cpn' is {} but {} points are present (origin + v1..)",
                    cpn,
                    points.len()
                ));
            }
        }
    }
    if points.len() < 2 {
        return unmapped("path stroke has no control points (v1.. absent)");
    }
    for w in points.windows(2) {
        if w[0] == w[1] {
            return unmapped("path stroke has coincident consecutive control points");
        }
    }
    Ok(points)
}

fn line_width_radius(stroke: &McsgStroke) -> Result<f64, Unmapped> {
    match stroke.get("line_w") {
        None => unmapped("path stroke is missing 'line_w' (tube width)"),
        Some(text) => {
            let w: f64 = text
                .trim()
                .parse()
                .map_err(|_| format!("bad 'line_w' value '{}'", text))?;
            if w <= 0.0 {
                unmapped("'line_w' must be > 0")
            } else {
                Ok(w / 2.0)
            }
        }
    }
}

/// A regular-polygon prism (or an explicit convex polygon prism)
/// as an intersection of half-space planes: exact for convex
/// cross-sections. `verts` are the cross-section vertices in the
/// local XY plane, either winding; `depth` is the full extrusion
/// depth along local Z.
fn polygon_prism(verts: &[Vec3], depth: f64, mat: u32) -> Result<Node, Unmapped> {
    if verts.len() < 3 {
        return unmapped("polygon profile has fewer than 3 vertices");
    }
    if depth <= 0.0 {
        return unmapped("polygon extrusion depth (s.z) must be > 0");
    }
    // Signed area → winding; edge outward normals follow from it.
    let mut area2 = 0.0;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    if area2 == 0.0 {
        return unmapped("polygon profile is degenerate (zero area)");
    }
    let sign = if area2 > 0.0 { 1.0 } else { -1.0 };
    let mut node: Option<Node> = None;
    let mut fold = |n: Vec3, h: f64, node: &mut Option<Node>| {
        let plane = Node::Plane { n, h, mat };
        *node = Some(match node.take() {
            None => plane,
            Some(acc) => Node::Intersect {
                a: Box::new(acc),
                b: Box::new(plane),
            },
        });
    };
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        let e = b.sub(a);
        // Outward normal of the directed edge (winding-corrected).
        let n2 = Vec3::new(e.y * sign, -e.x * sign, 0.0);
        if n2.length_squared() == 0.0 {
            return unmapped("polygon profile has a zero-length edge");
        }
        let n = n2.normalize();
        // Convexity: every other vertex must lie inside this edge's
        // half-space. A non-convex profile cannot be a plane
        // intersection — refuse it loudly rather than approximate.
        for (j, v) in verts.iter().enumerate() {
            if j != i && j != (i + 1) % verts.len() && v.sub(a).dot(n) > 1e-9 {
                return unmapped(
                    "polygon profile is non-convex; the kernel has no polygon-prism node",
                );
            }
        }
        fold(n, -a.dot(n), &mut node);
    }
    // Extrusion caps.
    fold(Vec3::new(0.0, 0.0, 1.0), -depth / 2.0, &mut node);
    fold(Vec3::new(0.0, 0.0, -1.0), -depth / 2.0, &mut node);
    Ok(node.expect("at least the cap planes were folded"))
}

/// Map one stroke's local (untransformed) geometry. `Err(reason)`
/// means unmapped — the reason is recorded, never swallowed.
fn map_local(stroke: &McsgStroke, mat: u32) -> Result<Node, Unmapped> {
    let shape = stroke.shape();
    // Modifiers that change the shape's topology class: the kernel
    // has no holed or shelled primitives, so these are loud.
    if pct_present(stroke, "hole%") || pct_present(stroke, "hole") {
        return unmapped(format!(
            "shape '{}' carries a hole modifier (hole%); the kernel has no holed primitives",
            shape
        ));
    }
    if pct_present(stroke, "shell%") || pct_present(stroke, "shell") {
        return unmapped(format!(
            "shape '{}' carries a shell modifier (shell%); the kernel has no shelled primitives",
            shape
        ));
    }
    match shape {
        "cube" => {
            let s = size_of(stroke)?;
            if s.x <= 0.0 || s.y <= 0.0 || s.z <= 0.0 {
                return unmapped("cube 's' components must be > 0");
            }
            let half = s.scale(0.5);
            let pct = pct_value(stroke, "bevel%").max(pct_value(stroke, "round%"));
            if pct > 0.0 {
                let min_half = half.x.min(half.y).min(half.z);
                Ok(Node::RoundedBox {
                    half,
                    r: (pct * min_half).min(min_half),
                    mat,
                })
            } else {
                Ok(Node::Box { half, mat })
            }
        }
        "sphere" => {
            if stroke.get("power").map_or(false, |v| v.trim() != "0") {
                return unmapped(
                    "sphere carries a superellipsoid 'power'; the kernel has no superellipsoid",
                );
            }
            if let Some(sub) = stroke.get("subtype") {
                return unmapped(format!(
                    "sphere subtype '{}' is an ellipsoid norm variant; the kernel has no ellipsoid",
                    sub
                ));
            }
            let s = size_of(stroke)?;
            if s.x <= 0.0 {
                return unmapped("sphere 's' components must be > 0");
            }
            if !approx_eq(s.x, s.y) || !approx_eq(s.x, s.z) {
                return unmapped(
                    "non-uniform sphere size is an ellipsoid; the kernel deliberately has no ellipsoid",
                );
            }
            Ok(Node::Sphere { r: s.x / 2.0, mat })
        }
        "cylinder" => {
            if pct_present(stroke, "cone%") || pct_present(stroke, "cone") {
                return unmapped(
                    "cylinder carries a cone taper (cone%); the kernel has no cone",
                );
            }
            let s = size_of(stroke)?;
            if s.x <= 0.0 || s.z <= 0.0 {
                return unmapped("cylinder 's' components must be > 0");
            }
            if !approx_eq(s.x, s.y) {
                return unmapped(
                    "cylinder with s.x != s.y has an elliptical cross-section; the kernel has no elliptical cylinder",
                );
            }
            // Local axis is +Z (the odd component out in every
            // sampled file: s.x == s.y is the diameter, s.z the
            // height).
            let h = s.z / 2.0;
            Ok(Node::Cylinder {
                a: Vec3::new(0.0, 0.0, -h),
                b: Vec3::new(0.0, 0.0, h),
                r: s.x / 2.0,
                mat,
            })
        }
        "line" | "line3" => {
            let points = path_points(stroke)?;
            let r = line_width_radius(stroke)?;
            let radii = vec![r; points.len()];
            Ok(Node::PolylineStroke {
                points,
                radii,
                mat,
            })
        }
        "bezier" | "bezier3" => {
            let points = path_points(stroke)?;
            if points.len() != 4 {
                return unmapped(format!(
                    "bezier stroke needs 4 control points (origin + v1..v3), found {}",
                    points.len()
                ));
            }
            let r = line_width_radius(stroke)?;
            Ok(Node::BezierStroke {
                p0: points[0],
                p1: points[1],
                p2: points[2],
                p3: points[3],
                r0: r,
                r1: r,
                mat,
            })
        }
        "polygon" => {
            let s = size_of(stroke)?;
            if !approx_eq(s.x, s.y) {
                return unmapped(
                    "polygon with s.x != s.y is an elliptical profile; the kernel has no elliptical prism",
                );
            }
            let n: usize = match stroke.get("n") {
                None => 6, // CALIBRATION-UNVERIFIED default (see report).
                Some(text) => text
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad polygon 'n' value '{}'", text))?,
            };
            if n < 3 || n > 64 {
                return unmapped(format!("polygon side count n={} is out of range", n));
            }
            let radius = s.x / 2.0;
            let mut verts = Vec::with_capacity(n);
            for k in 0..n {
                let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                verts.push(Vec3::new(radius * a.cos(), radius * a.sin(), 0.0));
            }
            polygon_prism(&verts, s.z, mat)
        }
        "bpoly" => {
            // Explicit points in the `v` list (v_n * 3 floats).
            let text = stroke
                .get("v")
                .ok_or_else(|| "bpoly stroke is missing its 'v' point list".to_string())?;
            let mut nums = Vec::new();
            for part in text.split_whitespace() {
                nums.push(
                    part.parse::<f64>()
                        .map_err(|_| format!("bpoly 'v' has a bad number in '{}'", text))?,
                );
            }
            if nums.len() < 9 || nums.len() % 3 != 0 {
                return unmapped(format!(
                    "bpoly 'v' must hold a multiple of 3 floats, at least 9; found {}",
                    nums.len()
                ));
            }
            let verts: Vec<Vec3> = nums
                .chunks_exact(3)
                .map(|c| Vec3::new(c[0], c[1], 0.0))
                .collect();
            let s = size_of(stroke)?;
            polygon_prism(&verts, s.z, mat)
        }
        "circle" => {
            if let Some(sub) = stroke.get("subtype") {
                return unmapped(format!(
                    "circle subtype '{}' is a partial disc (arc/pie/segment); the kernel has no partial disc",
                    sub
                ));
            }
            let s = size_of(stroke)?;
            if !approx_eq(s.x, s.y) {
                return unmapped(
                    "circle with s.x != s.y is an elliptical profile; the kernel has no elliptical prism",
                );
            }
            let h = s.z / 2.0;
            Ok(Node::Cylinder {
                a: Vec3::new(0.0, 0.0, -h),
                b: Vec3::new(0.0, 0.0, h),
                r: s.x / 2.0,
                mat,
            })
        }
        "chr" => unmapped(
            "chr (glyph) strokes need a font/asset the interchange does not carry",
        ),
        "svg" => unmapped("svg strokes need an external SVG asset the interchange does not carry"),
        "csg" => unmapped("nested csg reference strokes are not resolved by this reader"),
        "group" => unmapped("group strokes are containers, not geometry"),
        "joint" | "jt" => unmapped(
            "joint strokes connect other strokes (line_t positions them on a line); they carry no standalone kernel geometry",
        ),
        "triangle" => unmapped(
            "triangle profiles carry apex controls (top_v%/top_w%) whose convention is not pinned by the evidence",
        ),
        "tetra" => unmapped("tetrahedron has no kernel node"),
        "rhombus" => unmapped("rhombus profile has no kernel node"),
        "" => unmapped("stroke has no 'type' (shape) key"),
        other => unmapped(format!("unknown shape token '{}'", other)),
    }
}

/// Map one stroke fully: local geometry, profile op, placement.
/// On success the stroke's material id is committed by the caller
/// (ids follow first appearance among *mapped* strokes).
fn map_stroke(stroke: &McsgStroke, mat: u32) -> Result<Node, Unmapped> {
    if stroke.get("hidden").map_or(false, |v| v.trim() != "0") {
        return unmapped("stroke is hidden in the source document");
    }
    match stroke.mode() {
        "add" | "sub" | "inter" => {}
        "rep" => {
            return unmapped(
                "mode 'rep' (paint-only replace) has no kernel equivalent; it changes no geometry",
            )
        }
        other => return unmapped(format!("unknown boolean mode token '{}'", other)),
    }
    let mut node = map_local(stroke, mat)?;
    match stroke.op() {
        "extrude" => {}
        "revolve" => {
            // Only profile/path shapes revolve; revolving a volume
            // primitive is not a MagicaCSG construction.
            match stroke.shape() {
                "line" | "line3" | "bezier" | "bezier3" | "polygon" | "bpoly" | "circle" => {
                    node = Node::Revolve {
                        profile: Box::new(node),
                    };
                }
                other => {
                    return unmapped(format!(
                        "profile op 'revolve' on volume shape '{}' is not a profile construction",
                        other
                    ))
                }
            }
        }
        other => {
            return unmapped(format!(
                "profile op '{}' has no kernel node (only extrude/revolve are mapped)",
                other
            ))
        }
    }
    apply_transform(stroke, node)
}

/// Fold a document into a kernel tree. Each group's strokes fold
/// in order — the first mappable stroke is the base (its mode is
/// recorded in the file but a fold needs a base; MagicaCSG groups
/// are authored add-first), subsequent strokes combine by mode
/// (`add` → Union / SmoothUnion when blend > 0, `sub` → Subtract
/// / SmoothSubtract, `inter` → Intersect / SmoothIntersect, with
/// `k = blend`). Group results combine by Union. A document with
/// zero mappable geometry strokes is an `Err` whose message names
/// every unmapped stroke's shape and reason.
pub fn map_document(doc: &McsgDoc) -> Result<MapOutcome, String> {
    let mut mat_ids: HashMap<[u8; 3], u32> = HashMap::new();
    let mut mapped = 0usize;
    let mut unmapped: Vec<(String, String)> = Vec::new();
    let mut doc_tree: Option<Node> = None;
    for group in &doc.groups {
        let mut tree: Option<Node> = None;
        for stroke in group {
            // Tentative material id: committed only if the stroke
            // maps, so ids follow first appearance among mapped
            // strokes in document order.
            let (mat, fresh) = match stroke.rgb() {
                Some(rgb) => match mat_ids.get(&rgb) {
                    Some(&id) => (id, None),
                    None => ((mat_ids.len() + 1) as u32, Some(rgb)),
                },
                None => (0, None),
            };
            // A malformed blend makes the stroke unmapped, with
            // the parse context as its reason — not a document error.
            let blend = match stroke.blend() {
                Ok(b) => b,
                Err(e) => {
                    unmapped.push((stroke.shape().to_string(), e));
                    continue;
                }
            };
            match map_stroke(stroke, mat) {
                Ok(node) => {
                    if let Some(rgb) = fresh {
                        mat_ids.insert(rgb, mat);
                    }
                    mapped += 1;
                    tree = Some(match tree {
                        None => node,
                        Some(acc) => {
                            let (a, b) = (Box::new(acc), Box::new(node));
                            match stroke.mode() {
                                "sub" => {
                                    if blend > 0.0 {
                                        Node::SmoothSubtract { k: blend, a, b }
                                    } else {
                                        Node::Subtract { a, b }
                                    }
                                }
                                "inter" => {
                                    if blend > 0.0 {
                                        Node::SmoothIntersect { k: blend, a, b }
                                    } else {
                                        Node::Intersect { a, b }
                                    }
                                }
                                _ => {
                                    if blend > 0.0 {
                                        Node::SmoothUnion { k: blend, a, b }
                                    } else {
                                        Node::Union { a, b }
                                    }
                                }
                            }
                        }
                    });
                }
                Err(reason) => unmapped.push((stroke.shape().to_string(), reason)),
            }
        }
        if let Some(tree) = tree {
            doc_tree = Some(match doc_tree {
                None => tree,
                Some(acc) => Node::Union {
                    a: Box::new(acc),
                    b: Box::new(tree),
                },
            });
        }
    }
    match doc_tree {
        None => {
            let mut msg = format!(
                "no mappable geometry strokes ({} unmapped)",
                unmapped.len()
            );
            for (shape, reason) in &unmapped {
                msg.push_str(&format!("; {}: {}", shape, reason));
            }
            Err(msg)
        }
        Some(spec) => {
            spec.validate()
                .map_err(|e| format!("mapped spec is invalid: {}", e))?;
            Ok(MapOutcome {
                spec,
                mapped,
                unmapped,
            })
        }
    }
}
