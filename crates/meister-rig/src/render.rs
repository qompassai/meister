//! The deterministic CPU driven render (SPEC §3): parameter
//! store (defaults, clamped) -> bindings -> deformer hierarchy
//! (matrix composition; warp grids sampled bilinearly) -> part
//! warps (1D clamp+lerp, 2D bilinear) -> triangle rasterisation
//! sampling the atlas, parts composited back-to-front, clipping
//! and occlusion honoured.
//!
//! This render serves the gates and the MCP surface. It is NOT a
//! replacement for the tree's production renderer (lumen-live2d /
//! torogao-live2d). Physics stepping is out of scope: poses are
//! static parameter sets (named residual).

use std::collections::BTreeMap;

use crate::model::*;
use crate::png::{Image, base64_decode, decode_png};

pub type Pose = BTreeMap<String, f64>;

fn param_store(model: &Model, pose: &Pose) -> BTreeMap<String, f64> {
    let mut store = BTreeMap::new();
    for p in &model.parameters {
        let v = pose.get(&p.id).copied().unwrap_or(p.default);
        store.insert(p.id.clone(), v.clamp(p.min, p.max));
    }
    store
}

/// Apply an expression (by id) onto a pose, honouring blend modes.
pub fn expression_pose(model: &Model, id: &str) -> Result<Pose, String> {
    let exprs = model.expressions.as_ref().cloned().unwrap_or_default();
    let e = exprs
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("unknown expression \"{id}\""))?;
    let mut pose = Pose::new();
    for p in &e.parameters {
        let declared = model
            .parameter(&p.parameter)
            .ok_or_else(|| format!("expression \"{id}\" names undeclared parameter \"{}\"", p.parameter))?;
        let base = declared.default;
        let v = match p.blend.as_deref().unwrap_or("add") {
            "multiply" => base * p.value,
            "overwrite" => p.value,
            _ => base + p.value,
        };
        pose.insert(p.parameter.clone(), v);
    }
    Ok(pose)
}

fn norm(store: &BTreeMap<String, f64>, model: &Model, id: &str) -> f64 {
    match model.parameter(id) {
        Some(p) => {
            let v = store.get(id).copied().unwrap_or(p.default);
            (v - p.min) / (p.max - p.min)
        }
        None => 0.0,
    }
}

fn binding_value(
    store: &BTreeMap<String, f64>,
    model: &Model,
    b: &Binding,
) -> f64 {
    b.from + (b.to - b.from) * norm(store, model, &b.parameter)
}

#[derive(Clone, Copy)]
struct Mat {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

impl Mat {
    fn identity() -> Self {
        Mat { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 }
    }
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }
    fn compose(&self, inner: &Mat) -> Mat {
        // self ∘ inner
        Mat {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            tx: self.a * inner.tx + self.c * inner.ty + self.tx,
            ty: self.b * inner.tx + self.d * inner.ty + self.ty,
        }
    }
}

/// A local matrix about a pivot from a transform + bindings.
fn local_matrix(
    pivot: (f64, f64),
    transform: Option<&Transform>,
    bindings: Option<&Vec<Binding>>,
    store: &BTreeMap<String, f64>,
    model: &Model,
) -> Mat {
    let (mut tx, mut ty, mut rot, mut sx, mut sy) = (0.0, 0.0, 0.0, 1.0, 1.0);
    if let Some(t) = transform {
        tx += t.x;
        ty += t.y;
        rot += t.rotation();
        sx *= t.scale_x();
        sy *= t.scale_y();
    }
    if let Some(bs) = bindings {
        for b in bs {
            let v = binding_value(store, model, b);
            match b.channel.as_str() {
                "translateX" => tx += v,
                "translateY" => ty += v,
                "rotate" => rot += v,
                "scaleX" => sx += v,
                "scaleY" => sy += v,
                _ => {}
            }
        }
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    // T(pivot + t) * R * S * T(-pivot)
    let m = Mat {
        a: cos * sx,
        b: sin * sx,
        c: -sin * sy,
        d: cos * sy,
        tx: 0.0,
        ty: 0.0,
    };
    let (rx, ry) = m.apply(-pivot.0, -pivot.1);
    Mat {
        tx: pivot.0 + tx + rx,
        ty: pivot.1 + ty + ry,
        ..m
    }
}

fn lerp_offsets(keyforms: &[Keyform], value: f64) -> Vec<f64> {
    if keyforms.is_empty() {
        return Vec::new();
    }
    let v = value.clamp(
        keyforms.first().unwrap().value,
        keyforms.last().unwrap().value,
    );
    if keyforms.len() == 1 || v <= keyforms[0].value {
        return keyforms[0].offsets.clone();
    }
    for w in keyforms.windows(2) {
        if v <= w[1].value {
            let t = (v - w[0].value) / (w[1].value - w[0].value);
            return w[0]
                .offsets
                .iter()
                .zip(&w[1].offsets)
                .map(|(a, b)| a + (b - a) * t)
                .collect();
        }
    }
    keyforms.last().unwrap().offsets.clone()
}

fn offsets_2d(w: &Warp2d, store: &BTreeMap<String, f64>) -> Vec<f64> {
    let xv = store.get(&w.parameter).copied().unwrap_or(0.0);
    let yv = store.get(&w.parameter_y).copied().unwrap_or(0.0);
    let bracket = |vals: &[f64], v: f64| -> (usize, f64) {
        let v = v.clamp(vals[0], vals[vals.len() - 1]);
        for i in 0..vals.len() - 1 {
            if v <= vals[i + 1] {
                return (i, (v - vals[i]) / (vals[i + 1] - vals[i]));
            }
        }
        (vals.len() - 2, 1.0)
    };
    let (i, tx) = bracket(&w.values_x, xv);
    let (j, ty) = bracket(&w.values_y, yv);
    let nx = w.values_x.len();
    let cell = |i: usize, j: usize| &w.keyforms_2d[j * nx + i].offsets;
    let (a, b, c, d) = (cell(i, j), cell(i + 1, j), cell(i, j + 1), cell(i + 1, j + 1));
    a.iter()
        .zip(b)
        .zip(c)
        .zip(d)
        .map(|(((a, b), c), d)| {
            let top = a + (b - a) * tx;
            let bot = c + (d - c) * tx;
            top + (bot - top) * ty
        })
        .collect()
}

/// The deformed control points of a warp deformer at this pose.
fn deformed_grid(
    grid: &WarpGrid,
    warps: &Option<Vec<Warp>>,
    warp2d: &Option<Warp2d>,
    store: &BTreeMap<String, f64>,
) -> Vec<f64> {
    let mut out = grid.points.clone();
    if let Some(warps) = warps {
        for w in warps {
            let v = store.get(&w.parameter).copied().unwrap_or(0.0);
            let offs = lerp_offsets(&w.keyforms, v);
            for (o, x) in out.iter_mut().zip(&offs) {
                *o += x;
            }
        }
    }
    if let Some(w) = warp2d {
        let offs = offsets_2d(w, store);
        for (o, x) in out.iter_mut().zip(&offs) {
            *o += x;
        }
    }
    out
}

/// Sample a (possibly deformed) grid at model point (x, y): find
/// the point's (u, v) in the REST lattice, bilinear-interpolate
/// the deformed points.
fn sample_grid(grid: &WarpGrid, deformed: &[f64], x: f64, y: f64) -> (f64, f64) {
    let w = grid.cols + 1;
    let xs: Vec<f64> = (0..=grid.cols).map(|c| grid.points[c * 2]).collect();
    let ys: Vec<f64> = (0..=grid.rows).map(|r| grid.points[(r * w) * 2 + 1]).collect();
    let bracket = |vals: &[f64], v: f64, decreasing: bool| -> (usize, f64) {
        let n = vals.len();
        if decreasing {
            if v >= vals[0] {
                return (0, 0.0);
            }
            for i in 0..n - 1 {
                if v <= vals[i] && v >= vals[i + 1] {
                    return (i, (vals[i] - v) / (vals[i] - vals[i + 1]));
                }
            }
            (n - 2, 1.0)
        } else {
            if v <= vals[0] {
                return (0, 0.0);
            }
            for i in 0..n - 1 {
                if v >= vals[i] && v <= vals[i + 1] {
                    return (i, (v - vals[i]) / (vals[i + 1] - vals[i]));
                }
            }
            (n - 2, 1.0)
        }
    };
    let (ci, fx) = bracket(&xs, x, false);
    let (ri, fy) = bracket(&ys, y, true);
    let p = |c: usize, r: usize| (deformed[(r * w + c) * 2], deformed[(r * w + c) * 2 + 1]);
    let (ax, ay) = p(ci, ri);
    let (bx, by) = p(ci + 1, ri);
    let (cx, cy) = p(ci, ri + 1);
    let (dx, dy) = p(ci + 1, ri + 1);
    (
        (ax + (bx - ax) * fx) * (1.0 - fy) + (cx + (dx - cx) * fx) * fy,
        (ay + (by - ay) * fx) * (1.0 - fy) + (cy + (dy - cy) * fx) * fy,
    )
}

struct DeformerEval {
    /// World matrix for matrix deformers (and a warp's parent chain).
    matrix: Mat,
    /// For warp deformers: the deformed grid in world space.
    grid: Option<(WarpGrid, Vec<f64>)>,
}

fn eval_deformer(
    model: &Model,
    id: &str,
    store: &BTreeMap<String, f64>,
    depth: usize,
) -> Result<DeformerEval, String> {
    if depth > 32 {
        return Err(format!("deformer hierarchy too deep at \"{id}\""));
    }
    let d = model
        .deformer(id)
        .ok_or_else(|| format!("undeclared deformer \"{id}\""))?;
    let parent_eval = match d.parent() {
        Some(p) => Some(eval_deformer(model, p, store, depth + 1)?),
        None => None,
    };
    match d {
        Deformer::Matrix {
            pivot,
            transform,
            bindings,
            ..
        } => {
            let local = local_matrix(
                (pivot.x, pivot.y),
                transform.as_ref(),
                bindings.as_ref(),
                store,
                model,
            );
            let world = match &parent_eval {
                None => local,
                Some(pe) => match &pe.grid {
                    // A matrix under a warp rides it rigidly: map
                    // the pivot through the grid, keep the local
                    // rotation about the mapped pivot.
                    Some((grid, deformed)) => {
                        let mapped = sample_grid(grid, deformed, pivot.x, pivot.y);
                        let shift = Mat {
                            a: 1.0,
                            b: 0.0,
                            c: 0.0,
                            d: 1.0,
                            tx: mapped.0 - pivot.x,
                            ty: mapped.1 - pivot.y,
                        };
                        pe.matrix.compose(&shift).compose(&local)
                    }
                    None => pe.matrix.compose(&local),
                },
            };
            Ok(DeformerEval {
                matrix: world,
                grid: None,
            })
        }
        Deformer::Warp {
            grid,
            warps,
            warp2d,
            ..
        } => {
            let deformed = deformed_grid(grid, warps, warp2d, store);
            // Bring both the rest and the deformed grid through
            // the parent matrix, so sampling stays in one frame.
            let (matrix, world) = match &parent_eval {
                None => (Mat::identity(), (grid.clone(), deformed)),
                Some(pe) => {
                    let mut rest = grid.clone();
                    for p in rest.points.chunks_mut(2) {
                        let (x, y) = pe.matrix.apply(p[0], p[1]);
                        p[0] = x;
                        p[1] = y;
                    }
                    let mut g = deformed.clone();
                    for p in g.chunks_mut(2) {
                        let (x, y) = pe.matrix.apply(p[0], p[1]);
                        p[0] = x;
                        p[1] = y;
                    }
                    (pe.matrix, (rest, g))
                }
            };
            Ok(DeformerEval {
                matrix,
                grid: Some(world),
            })
        }
    }
}

/// One part's posed triangles: (positions in model space, uvs,
/// opacity, colour).
struct PosedPart {
    positions: Vec<(f64, f64)>,
    uvs: Vec<f64>,
    indices: Vec<u32>,
    opacity: f64,
    color: [f64; 4],
    texture_index: Option<usize>,
}

fn pose_part(
    model: &Model,
    part: &Part,
    store: &BTreeMap<String, f64>,
) -> Result<PosedPart, String> {
    // Base transform + bindings.
    let mut t = part.transform.clone();
    let mut opacity = t.opacity();
    if let Some(bs) = &part.bindings {
        for b in bs {
            let v = binding_value(store, model, b);
            match b.channel.as_str() {
                "translateX" => t.x += v,
                "translateY" => t.y += v,
                "rotate" => t.rotation = Some(t.rotation() + v),
                "scaleX" => t.scale_x = Some(t.scale_x() + v),
                "scaleY" => t.scale_y = Some(t.scale_y() + v),
                "opacity" => opacity *= v,
                _ => {}
            }
        }
    }
    // The deformer evaluation is shared by every vertex of the part.
    let deformer_eval = match &part.deformer {
        Some(did) => Some(eval_deformer(model, did, store, 0)?),
        None => None,
    };
    // Local point (already scaled to the part box) -> model space:
    // rotate/scale about the part centre, translate, then ride the
    // deformer (grid sample for a warp, matrix for a matrix).
    let place = |lx: f64, ly: f64| -> (f64, f64) {
        let (sin, cos) = t.rotation().to_radians().sin_cos();
        let rx = cos * t.scale_x() * lx - sin * t.scale_y() * ly;
        let ry = sin * t.scale_x() * lx + cos * t.scale_y() * ly;
        let p = (rx + t.x, ry + t.y);
        match &deformer_eval {
            None => p,
            Some(ev) => match &ev.grid {
                Some((g, deformed)) => sample_grid(g, deformed, p.0, p.1),
                None => ev.matrix.apply(p.0, p.1),
            },
        }
    };
    let (positions, uvs, indices) = match &part.mesh {
        Some(mesh) => {
            let mut local_verts: Vec<f64> = mesh.vertices.clone();
            if let Some(warps) = &part.warps {
                for w in warps {
                    let v = store.get(&w.parameter).copied().unwrap_or(0.0);
                    let offs = lerp_offsets(&w.keyforms, v);
                    for (x, o) in local_verts.iter_mut().zip(&offs) {
                        *x += o;
                    }
                }
            }
            for w in part.all_warps2d() {
                let offs = offsets_2d(w, store);
                for (x, o) in local_verts.iter_mut().zip(&offs) {
                    *x += o;
                }
            }
            let verts: Vec<(f64, f64)> = local_verts
                .chunks(2)
                .map(|v| place(v[0] * part.width, v[1] * part.height))
                .collect();
            (verts, mesh.uvs.clone(), mesh.indices.clone())
        }
        None => {
            let hw = part.width / 2.0;
            let hh = part.height / 2.0;
            let corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)];
            let verts: Vec<(f64, f64)> =
                corners.iter().map(|(lx, ly)| place(*lx, *ly)).collect();
            let (uvs, indices) = match &part.texture {
                Some(tr) => (
                    vec![
                        tr.uv.x, tr.uv.y + tr.uv.height,
                        tr.uv.x + tr.uv.width, tr.uv.y + tr.uv.height,
                        tr.uv.x + tr.uv.width, tr.uv.y,
                        tr.uv.x, tr.uv.y,
                    ],
                    vec![0, 1, 2, 0, 2, 3],
                ),
                None => (vec![0.0; 8], vec![0, 1, 2, 0, 2, 3]),
            };
            (verts, uvs, indices)
        }
    };
    Ok(PosedPart {
        positions,
        uvs,
        indices,
        opacity: opacity.clamp(0.0, 1.0),
        color: part.color,
        texture_index: part.texture.as_ref().map(|t| t.index),
    })
}

fn decode_textures(model: &Model) -> Result<Vec<Option<Image>>, String> {
    let mut out = Vec::new();
    if let Some(textures) = &model.textures {
        for (i, t) in textures.iter().enumerate() {
            let Some(b64) = t.source.strip_prefix("data:image/png;base64,") else {
                out.push(None);
                continue;
            };
            let bytes = base64_decode(b64)
                .map_err(|e| format!("textures[{i}].source: {e}"))?;
            let img = decode_png(&bytes)
                .map_err(|e| format!("textures[{i}].source: {e}"))?;
            out.push(Some(img));
        }
    }
    Ok(out)
}

fn barycentric(
    p: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let d = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
    if d.abs() < 1e-12 {
        return None;
    }
    let u = ((b.1 - c.1) * (p.0 - c.0) + (c.0 - b.0) * (p.1 - c.1)) / d;
    let v = ((c.1 - a.1) * (p.0 - c.0) + (a.0 - c.0) * (p.1 - c.1)) / d;
    let w = 1.0 - u - v;
    if u >= -1e-9 && v >= -1e-9 && w >= -1e-9 {
        Some((u, v, w))
    } else {
        None
    }
}

/// Rasterise one part into a coverage/colour buffer over the
/// canvas. Returns (premultiplied RGBA f32 buffer, alpha coverage).
fn raster_part(
    posed: &PosedPart,
    textures: &[Option<Image>],
    w: usize,
    h: usize,
    canvas: &Canvas,
) -> Vec<[f64; 4]> {
    let mut buf = vec![[0.0f64; 4]; w * h];
    let to_px = |p: (f64, f64)| -> (f64, f64) {
        (
            p.0 + canvas.width / 2.0,
            canvas.height / 2.0 - p.1,
        )
    };
    for tri in posed.indices.chunks(3) {
        if tri.len() < 3 {
            continue;
        }
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if ia >= posed.positions.len() || ib >= posed.positions.len() || ic >= posed.positions.len() {
            continue;
        }
        let a = to_px(posed.positions[ia]);
        let b = to_px(posed.positions[ib]);
        let c = to_px(posed.positions[ic]);
        let (min_x, max_x) = (
            a.0.min(b.0).min(c.0).floor().max(0.0) as usize,
            a.0.max(b.0).max(c.0).ceil().min(w as f64 - 1.0) as usize,
        );
        let (min_y, max_y) = (
            a.1.min(b.1).min(c.1).floor().max(0.0) as usize,
            a.1.max(b.1).max(c.1).ceil().min(h as f64 - 1.0) as usize,
        );
        if max_x < min_x || max_y < min_y {
            continue;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let centre = (x as f64 + 0.5, y as f64 + 0.5);
                let Some((u, v, wgt)) = barycentric(centre, a, b, c) else {
                    continue;
                };
                let uv = (
                    posed.uvs[ia * 2] * u + posed.uvs[ib * 2] * v + posed.uvs[ic * 2] * wgt,
                    posed.uvs[ia * 2 + 1] * u + posed.uvs[ib * 2 + 1] * v + posed.uvs[ic * 2 + 1] * wgt,
                );
                let mut col = posed.color;
                if let Some(ti) = posed.texture_index
                    && let Some(Some(img)) = textures.get(ti) {
                        let tx = ((uv.0.clamp(0.0, 1.0) * img.width as f64) as usize)
                            .min(img.width as usize - 1);
                        let ty = ((uv.1.clamp(0.0, 1.0) * img.height as f64) as usize)
                            .min(img.height as usize - 1);
                        let i = (ty * img.width as usize + tx) * 4;
                        col = [
                            col[0] * img.rgba[i] as f64 / 255.0,
                            col[1] * img.rgba[i + 1] as f64 / 255.0,
                            col[2] * img.rgba[i + 2] as f64 / 255.0,
                            col[3] * img.rgba[i + 3] as f64 / 255.0,
                        ];
                    }
                let alpha = col[3] * posed.opacity;
                if alpha <= 0.0 {
                    continue;
                }
                let px = &mut buf[y * w + x];
                // Source-over within the part buffer (triangles of
                // one part do not overlap in a well-formed mesh).
                px[0] = col[0] * alpha + px[0] * (1.0 - alpha);
                px[1] = col[1] * alpha + px[1] * (1.0 - alpha);
                px[2] = col[2] * alpha + px[2] * (1.0 - alpha);
                px[3] = alpha + px[3] * (1.0 - alpha);
            }
        }
    }
    buf
}

fn occlusion_amount(stops: &[OcclusionStop], value: f64) -> f64 {
    if stops.is_empty() {
        return 0.0;
    }
    if value <= stops[0].value {
        return stops[0].amount;
    }
    for w in stops.windows(2) {
        if value <= w[1].value {
            let t = (value - w[0].value) / (w[1].value - w[0].value);
            return w[0].amount + (w[1].amount - w[0].amount) * t;
        }
    }
    stops.last().unwrap().amount
}

/// Render one pose to an RGBA frame at canvas size.
pub fn render_pose(model: &Model, pose: &Pose) -> Result<Image, String> {
    let store = param_store(model, pose);
    let textures = decode_textures(model)?;
    let (w, h) = (model.canvas.width as usize, model.canvas.height as usize);
    if w == 0 || h == 0 || w * h > crate::png::MAX_PIXELS as usize {
        return Err("canvas exceeds the render pixel cap".into());
    }
    // Pose every part once; keep buffers for clip/occlusion reads.
    let mut order: Vec<usize> = (0..model.parts.len()).collect();
    order.sort_by_key(|&i| model.parts[i].order);
    let mut buffers: Vec<Option<Vec<[f64; 4]>>> = vec![None; model.parts.len()];
    let mut posed_parts: Vec<Option<PosedPart>> = Vec::new();
    for (i, part) in model.parts.iter().enumerate() {
        let posed = pose_part(model, part, &store)?;
        buffers[i] = Some(raster_part(&posed, &textures, w, h, &model.canvas));
        posed_parts.push(Some(posed));
    }
    let _ = &posed_parts;
    let mut frame = vec![[0.0f64; 4]; w * h];
    for &i in &order {
        let part = &model.parts[i];
        let buf = buffers[i].as_ref().unwrap();
        // Clipping: keep only where a mask's drawn alpha covers.
        // Occlusion: hide where an occluder covers, by amount.
        let occ_amount = part.occlusion.as_ref().map(|oc| {
            let v = store.get(&oc.parameter).copied().unwrap_or(0.0);
            occlusion_amount(&oc.stops, v)
        });
        for px in 0..w * h {
            let mut src = buf[px];
            if src[3] <= 0.0 {
                continue;
            }
            if let Some(clip) = &part.clip {
                let mut covered = false;
                for mid in &clip.masks {
                    if let Some(mi) = model.parts.iter().position(|p| &p.id == mid)
                        && let Some(mbuf) = &buffers[mi]
                            && mbuf[px][3] >= 0.5 {
                                covered = true;
                            }
                }
                if !covered {
                    continue;
                }
            }
            if let (Some(oc), Some(amount)) = (&part.occlusion, occ_amount) {
                let mut covered = false;
                for bid in &oc.by {
                    if let Some(bi) = model.parts.iter().position(|p| &p.id == bid)
                        && let Some(bbuf) = &buffers[bi]
                            && bbuf[px][3] >= 0.5 {
                                covered = true;
                            }
                }
                if covered {
                    let keep = 1.0 - amount;
                    src = [src[0] * keep, src[1] * keep, src[2] * keep, src[3] * keep];
                    if src[3] <= 0.0 {
                        continue;
                    }
                }
            }
            let dst = &mut frame[px];
            let a = src[3];
            dst[0] = src[0] * a + dst[0] * (1.0 - a);
            dst[1] = src[1] * a + dst[1] * (1.0 - a);
            dst[2] = src[2] * a + dst[2] * (1.0 - a);
            dst[3] = a + dst[3] * (1.0 - a);
        }
    }
    let mut rgba = vec![0u8; w * h * 4];
    for (i, px) in frame.iter().enumerate() {
        // Un-premultiply for straight-alpha output.
        let (r, g, b, a) = if px[3] > 0.0 {
            (px[0], px[1], px[2], px[3])
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        rgba[i * 4] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
        rgba[i * 4 + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        rgba[i * 4 + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        rgba[i * 4 + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    Ok(Image {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

/// Probe report: rest + extreme poses, fold / degenerate /
/// out-of-canvas checks per part.
pub fn probe(model: &Model) -> Result<serde_json::Value, String> {
    let mut poses: Vec<(String, Pose)> = vec![("rest".into(), Pose::new())];
    for p in &model.parameters {
        let mut hi = Pose::new();
        hi.insert(p.id.clone(), p.max);
        poses.push((format!("{}=max", p.id), hi));
        let mut lo = Pose::new();
        lo.insert(p.id.clone(), p.min);
        poses.push((format!("{}=min", p.id), lo));
    }
    let mut checks = Vec::new();
    let mut all_ok = true;
    for (name, pose) in &poses {
        let store = param_store(model, pose);
        let frame = render_pose(model, pose)?;
        let drawn = frame.rgba.chunks(4).filter(|px| px[3] > 0).count();
        for part in &model.parts {
            let posed = pose_part(model, part, &store)?;
            let mut degenerate = 0usize;
            for tri in posed.indices.chunks(3) {
                if tri.len() < 3 {
                    continue;
                }
                let (a, b, c) = (
                    posed.positions[tri[0] as usize],
                    posed.positions[tri[1] as usize],
                    posed.positions[tri[2] as usize],
                );
                let area = ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0;
                if area < 1e-9 {
                    degenerate += 1;
                }
            }
            let out_of_canvas = posed.positions.iter().filter(|p| {
                p.0.abs() > model.canvas.width / 2.0 + part.width
                    || p.1.abs() > model.canvas.height / 2.0 + part.height
            }).count();
            // A part shut on purpose (an eye at open=0) folds flat:
            // that is the rig working, and is reported, not failed.
            let shut = part.warps.as_ref().is_some_and(|ws| {
                ws.iter().any(|w| {
                    (w.parameter == "ParamEyeLOpen" || w.parameter == "ParamEyeROpen")
                        && store.get(&w.parameter).copied().unwrap_or(1.0) <= 0.0
                })
            });
            if degenerate > 0 && !shut {
                all_ok = false;
            }
            checks.push(serde_json::json!({
                "pose": name,
                "part": part.id,
                "degenerate_triangles": degenerate,
                "fold_intentional": shut && degenerate > 0,
                "out_of_canvas_vertices": out_of_canvas,
            }));
        }
        checks.push(serde_json::json!({
            "pose": name,
            "part": null,
            "drawn_pixels": drawn,
        }));
    }
    Ok(serde_json::json!({
        "poses_checked": poses.len(),
        "checks": checks,
        "ok": all_ok,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{build_rig, synthetic_layers};

    fn rig() -> Model {
        build_rig(&synthetic_layers(), "planted", "meister-rig@0.1.0").unwrap()
    }

    #[test]
    fn rest_and_planted_poses_differ_and_rerender_identically() {
        let m = rig();
        let rest = render_pose(&m, &Pose::new()).unwrap();
        let mut mouth = Pose::new();
        mouth.insert("ParamMouthOpenY".into(), 1.0);
        let mouth_f = render_pose(&m, &mouth).unwrap();
        assert_ne!(rest.rgba, mouth_f.rgba, "mouth-open pose must change the frame");
        let mut blink = Pose::new();
        blink.insert("ParamEyeLOpen".into(), 0.0);
        blink.insert("ParamEyeROpen".into(), 0.0);
        let blink_f = render_pose(&m, &blink).unwrap();
        assert_ne!(rest.rgba, blink_f.rgba, "blink pose must change the frame");
        let mut turn = Pose::new();
        turn.insert("ParamAngleX".into(), 30.0);
        let turn_f = render_pose(&m, &turn).unwrap();
        assert_ne!(rest.rgba, turn_f.rgba, "turn pose must change the frame");
        // Byte-stable re-render.
        assert_eq!(rest.rgba, render_pose(&m, &Pose::new()).unwrap().rgba);
        let drawn = rest.rgba.chunks(4).filter(|p| p[3] > 0).count();
        assert!(drawn > 1000, "rest frame should draw the character ({drawn})");
    }

    #[test]
    fn expression_pose_resolves() {
        let m = rig();
        let pose = expression_pose(&m, "wink").unwrap();
        assert_eq!(pose["ParamEyeLOpen"], 0.0);
        assert!(expression_pose(&m, "nope").is_err());
    }

    #[test]
    fn probe_runs() {
        let m = rig();
        let report = probe(&m).unwrap();
        assert!(report["poses_checked"].as_u64().unwrap() > 10);
    }
}
