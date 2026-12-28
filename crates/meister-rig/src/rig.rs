//! The deterministic pixel-measurement rigger over role-named PNG
//! layers (SPEC §2). Measurements are pixels only: alpha boxes,
//! alpha-weighted centroids, head half-width at the eye row, mouth
//! dark-interior runs, and a turn fit clamped to the room the art
//! leaves. Rig construction mirrors the upstream auto-rigger's core
//! profile (roles, draw order, head warp, blink fold, clipped gaze,
//! mouth warp, hair springs, declared motions/loops/expressions)
//! for the estate's core role set only.
//!
//! Residual (named, not built): upstream's rigPlan/patches/
//! customParts/extraParameters/extraPhysics, forearm poses, eye
//! sets, and atlas quantisation (this atlas is lossless PNG).

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::model::*;
use crate::png::{Image, base64_encode, encode_png};

/// Core roles in upstream draw order (back to front).
pub const ROLE_ORDER: &[&str] = &[
    "hair_back",
    "body",
    "arm_L",
    "arm_R",
    "face",
    "blush_L",
    "blush_R",
    "nose",
    "mouth",
    "mouth_inner",
    "mouth_tongue",
    "mouth_teeth",
    "lip_lower",
    "lip_upper",
    "eye_L",
    "eye_R",
    "iris_L",
    "iris_R",
    "brow_L",
    "brow_R",
    "hair_side_L",
    "hair_side_R",
    "hair_front",
];

pub const LIP_ROLES: &[&str] = &["mouth_inner", "lip_lower", "lip_upper"];
const REQUIRED: &[&str] = &["face", "eye_L", "eye_R"];
/// Half-height of the eye-row band for the head span (upstream
/// HEAD_BAND convention).
const HEAD_BAND: i64 = 10;
/// Alpha at or above this counts as coverage (alpha >= 0.5).
const ALPHA_COVER: u8 = 128;

#[derive(Debug, Clone)]
pub struct Layer {
    pub role: String,
    pub image: Image,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoxPx {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayerMeasure {
    pub role: String,
    pub bbox: BoxPx,
    pub centroid: [f64; 2],
    pub coverage: u64,
    pub cropped: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MeasureReport {
    pub canvas: [u32; 2],
    pub layers: Vec<LayerMeasure>,
    pub head_half_width_at_eye_row: f64,
    pub eye: BTreeMap<String, EyeMeasure>,
    pub mouth: Option<MouthMeasure>,
    pub turn: TurnMeasure,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EyeMeasure {
    pub bbox: BoxPx,
    pub blink_travel_px: f64,
    pub iris: Option<IrisMeasure>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IrisMeasure {
    pub bbox: BoxPx,
    pub room_x_px: f64,
    pub room_y_px: f64,
    pub size_flag: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MouthMeasure {
    pub bbox: BoxPx,
    pub dark_bbox: Option<BoxPx>,
    pub open_px: f64,
    pub width_px: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TurnMeasure {
    pub shift_px: f64,
    pub room_px: f64,
    pub clamped: bool,
    pub foreshorten: f64,
}

fn alpha_at(img: &Image, x: i64, y: i64) -> u8 {
    if x < 0 || y < 0 || x >= img.width as i64 || y >= img.height as i64 {
        0
    } else {
        img.rgba[((y as usize * img.width as usize) + x as usize) * 4 + 3]
    }
}

fn measure_layer(layer: &Layer) -> Result<LayerMeasure, String> {
    let img = &layer.image;
    let (mut min_x, mut min_y) = (i64::MAX, i64::MAX);
    let (mut max_x, mut max_y) = (-1i64, -1i64);
    let (mut sx, mut sy, mut wsum, mut count) = (0f64, 0f64, 0f64, 0u64);
    for y in 0..img.height as i64 {
        for x in 0..img.width as i64 {
            let a = alpha_at(img, x, y);
            if a >= ALPHA_COVER {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                sx += x as f64 * a as f64;
                sy += y as f64 * a as f64;
                wsum += a as f64;
                count += 1;
            }
        }
    }
    if count == 0 {
        return Err(format!(
            "layer \"{}\": empty layer (no pixel at alpha >= 0.5)",
            layer.role
        ));
    }
    Ok(LayerMeasure {
        role: layer.role.clone(),
        bbox: BoxPx {
            x: min_x,
            y: min_y,
            w: max_x - min_x + 1,
            h: max_y - min_y + 1,
        },
        centroid: [sx / wsum, sy / wsum],
        coverage: count,
        cropped: min_x == 0
            || min_y == 0
            || max_x == img.width as i64 - 1
            || max_y == img.height as i64 - 1,
    })
}

/// Validate the role set: known roles only, no duplicates, the
/// required roles present, and the mouth as `mouth` XOR the whole
/// lip set.
pub fn check_roles(layers: &[Layer]) -> Result<(), String> {
    if layers.is_empty() {
        return Err("empty layer set (no layers given)".into());
    }
    let mut seen: Vec<&str> = Vec::new();
    for l in layers {
        if !ROLE_ORDER.contains(&l.role.as_str()) {
            return Err(format!(
                "unknown role \"{}\" (core role set: {})",
                l.role,
                ROLE_ORDER.join(", ")
            ));
        }
        if seen.contains(&l.role.as_str()) {
            return Err(format!("role \"{}\" is named twice", l.role));
        }
        seen.push(l.role.as_str());
    }
    for r in REQUIRED {
        if !seen.contains(r) {
            return Err(format!("missing required role \"{r}\""));
        }
    }
    let lips: Vec<&str> = LIP_ROLES.iter().filter(|r| seen.contains(r)).copied().collect();
    if lips.is_empty() {
        if !seen.contains(&"mouth") {
            return Err("missing required role \"mouth\" (or the lip set mouth_inner, lip_lower, lip_upper)".into());
        }
    } else if lips.len() < LIP_ROLES.len() {
        let missing: Vec<&str> = LIP_ROLES.iter().filter(|r| !seen.contains(r)).copied().collect();
        return Err(format!("the lip set is partial: missing {}", missing.join(", ")));
    } else if seen.contains(&"mouth") {
        return Err("the lip set cannot be mixed with \"mouth\" (the lip set replaces the mouth; use one or the other)".into());
    }
    let (w, h) = (layers[0].image.width, layers[0].image.height);
    for l in layers {
        if l.image.width != w || l.image.height != h {
            return Err(format!(
                "layer \"{}\" size {}x{} does not match the first layer's {}x{} (size mismatch)",
                l.role, l.image.width, l.image.height, w, h
            ));
        }
        if l.image.width as u64 * l.image.height as u64 > crate::png::MAX_PIXELS {
            return Err(format!("layer \"{}\" exceeds the 64 MP cap", l.role));
        }
    }
    Ok(())
}

/// Measure a validated layer set. Deterministic: roles are
/// reported in draw order, all values from pixels.
pub fn measure(layers: &[Layer]) -> Result<MeasureReport, String> {
    check_roles(layers)?;
    let first = &layers[0].image;
    let (cw, ch) = (first.width, first.height);
    let mut by_role: BTreeMap<String, (&Layer, LayerMeasure)> = BTreeMap::new();
    for l in layers {
        by_role.insert(l.role.clone(), (l, measure_layer(l)?));
    }
    let mut ordered: Vec<LayerMeasure> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for role in ROLE_ORDER {
        if let Some((_, m)) = by_role.get(*role) {
            if m.cropped {
                warnings.push(format!("layer \"{role}\" touches the canvas edge (cropped art)"));
            }
            ordered.push(m.clone());
        }
    }
    let face = &by_role["face"].1;
    let eye_cy = (by_role["eye_L"].1.bbox.y + by_role["eye_L"].1.bbox.h / 2
        + by_role["eye_R"].1.bbox.y
        + by_role["eye_R"].1.bbox.h / 2)
        / 2;
    let face_img = &by_role["face"].0.image;
    let (mut left, mut right) = (i64::MAX, -1i64);
    for y in (eye_cy - HEAD_BAND).max(0)..=(eye_cy + HEAD_BAND).min(ch as i64 - 1) {
        for x in 0..cw as i64 {
            if alpha_at(face_img, x, y) >= ALPHA_COVER {
                left = left.min(x);
                right = right.max(x);
            }
        }
    }
    let head_half = if right >= left {
        (right - left + 1) as f64 / 2.0
    } else {
        face.bbox.w as f64 / 2.0
    };
    let mut eye = BTreeMap::new();
    for side in ["L", "R"] {
        let e = &by_role[&format!("eye_{side}")].1;
        let iris = by_role.get(&format!("iris_{side}")).map(|(_, im)| {
            let room_x = ((e.bbox.w - im.bbox.w) as f64 / 2.0).max(0.0);
            let room_y = ((e.bbox.h - im.bbox.h) as f64 / 2.0).max(0.0);
            let size_flag = if im.bbox.w > e.bbox.w || im.bbox.h > e.bbox.h {
                Some(format!(
                    "iris_{side} is larger than its eye ({}x{} in {}x{}): the wrong size for its eye",
                    im.bbox.w, im.bbox.h, e.bbox.w, e.bbox.h
                ))
            } else {
                None
            };
            IrisMeasure {
                bbox: im.bbox.clone(),
                room_x_px: room_x,
                room_y_px: room_y,
                size_flag,
            }
        });
        if let Some(im) = &iris
            && let Some(flag) = &im.size_flag
        {
            warnings.push(flag.clone());
        }
        eye.insert(
            side.to_string(),
            EyeMeasure {
                bbox: e.bbox.clone(),
                blink_travel_px: e.bbox.h as f64,
                iris,
            },
        );
    }
    let mouth = if let Some((layer, m)) = by_role.get("mouth") {
        let img = &layer.image;
        let (mut dmin_x, mut dmin_y, mut dmax_x, mut dmax_y) = (i64::MAX, i64::MAX, -1i64, -1i64);
        for y in m.bbox.y..m.bbox.y + m.bbox.h {
            for x in m.bbox.x..m.bbox.x + m.bbox.w {
                let i = ((y as usize * img.width as usize) + x as usize) * 4;
                let (r, g, b, a) = (
                    img.rgba[i] as u32,
                    img.rgba[i + 1] as u32,
                    img.rgba[i + 2] as u32,
                    img.rgba[i + 3],
                );
                if a >= ALPHA_COVER && r * 299 + g * 587 + b * 114 < 89_000 {
                    dmin_x = dmin_x.min(x);
                    dmax_x = dmax_x.max(x);
                    dmin_y = dmin_y.min(y);
                    dmax_y = dmax_y.max(y);
                }
            }
        }
        let dark_bbox = if dmax_x >= 0 {
            Some(BoxPx {
                x: dmin_x,
                y: dmin_y,
                w: dmax_x - dmin_x + 1,
                h: dmax_y - dmin_y + 1,
            })
        } else {
            None
        };
        Some(MouthMeasure {
            bbox: m.bbox.clone(),
            open_px: dark_bbox.as_ref().map_or(0.0, |b| b.h as f64),
            width_px: dark_bbox.as_ref().map_or(0.0, |b| b.w as f64),
            dark_bbox,
        })
    } else {
        None
    };
    // Turn fit: feature shift at full turn as a fraction of head
    // half-width, clamped to the room the art leaves (the face
    // plate's right edge minus the far eye's right edge).
    let fitted = head_half * 0.30;
    let face_right = (face.bbox.x + face.bbox.w) as f64;
    let room = (face_right
        - (by_role["eye_L"].1.bbox.x + by_role["eye_L"].1.bbox.w)
            .max(by_role["eye_R"].1.bbox.x + by_role["eye_R"].1.bbox.w) as f64)
        .max(0.0);
    let shift = fitted.min(room);
    let turn = TurnMeasure {
        shift_px: shift,
        room_px: room,
        clamped: shift < fitted,
        foreshorten: 0.15,
    };
    if turn.clamped {
        warnings.push(format!(
            "turn shift fitted {fitted:.1}px was clamped to the {room:.1}px the art leaves"
        ));
    }
    Ok(MeasureReport {
        canvas: [cw, ch],
        layers: ordered,
        head_half_width_at_eye_row: head_half,
        eye,
        mouth,
        turn,
        warnings,
    })
}

pub fn report_json(report: &MeasureReport) -> Value {
    serde_json::to_value(report).unwrap_or(Value::Null)
}

// ---------- rig construction ----------

fn param(id: &str, min: f64, max: f64, default: f64) -> Parameter {
    Parameter {
        id: id.into(),
        name: None,
        min,
        max,
        default,
    }
}

fn crop(img: &Image, b: &BoxPx) -> Image {
    let mut rgba = vec![0u8; (b.w * b.h * 4) as usize];
    for y in 0..b.h {
        for x in 0..b.w {
            let si = (((b.y + y) as usize * img.width as usize) + (b.x + x) as usize) * 4;
            let di = ((y as usize * b.w as usize) + x as usize) * 4;
            rgba[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
        }
    }
    Image {
        width: b.w as u32,
        height: b.h as u32,
        rgba,
    }
}

/// A triangle grid mesh over a part box: 4x4 vertices in local
/// +-0.5 space, UVs into the atlas placement.
fn grid_mesh(atlas_w: f64, atlas_h: f64, place: (f64, f64, f64, f64)) -> Mesh {
    let (px, py, pw, ph) = place;
    let mut vertices = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..4 {
        for c in 0..4 {
            let (fx, fy) = (c as f64 / 3.0, r as f64 / 3.0);
            vertices.push(-0.5 + fx);
            vertices.push(0.5 - fy);
            uvs.push((px + fx * pw) / atlas_w);
            uvs.push((py + fy * ph) / atlas_h);
        }
    }
    let mut indices = Vec::new();
    for r in 0..3u32 {
        for c in 0..3u32 {
            let a = r * 4 + c;
            indices.extend_from_slice(&[a, a + 1, a + 4, a + 1, a + 5, a + 4]);
        }
    }
    Mesh {
        vertices,
        uvs,
        indices,
    }
}

fn warp_offsets(mesh: &Mesh, f: impl Fn(f64, f64) -> (f64, f64)) -> Vec<f64> {
    let mut out = Vec::with_capacity(mesh.vertices.len());
    for v in mesh.vertices.chunks(2) {
        let (dx, dy) = f(v[0], v[1]);
        out.push(dx);
        out.push(dy);
    }
    out
}

const GRID_STOPS: [f64; 3] = [-30.0, 0.0, 30.0];

/// Build the rigged model from a layer set. Deterministic: same
/// layers in, byte-identical model JSON out.
pub fn build_rig(layers: &[Layer], name: &str, tool_label: &str) -> Result<Model, String> {
    let report = measure(layers)?;
    let mut by_role: BTreeMap<String, (&Layer, LayerMeasure)> = BTreeMap::new();
    for l in layers {
        by_role.insert(l.role.clone(), (l, measure_layer(l)?));
    }
    let (cw, ch) = (report.canvas[0] as f64, report.canvas[1] as f64);
    let to_model = |bx: &BoxPx| -> (f64, f64) {
        (
            bx.x as f64 + bx.w as f64 / 2.0 - cw / 2.0,
            ch / 2.0 - (bx.y as f64 + bx.h as f64 / 2.0),
        )
    };

    // Atlas: shelf-pack the crops in draw order onto one page.
    let mut crops: BTreeMap<String, Image> = BTreeMap::new();
    for role in ROLE_ORDER {
        if let Some((layer, m)) = by_role.get(*role) {
            crops.insert(role.to_string(), crop(&layer.image, &m.bbox));
        }
    }
    let total_area: f64 = crops
        .values()
        .map(|c| (c.width as f64 + 2.0) * (c.height as f64 + 2.0))
        .sum();
    let widest = crops
        .values()
        .map(|c| c.width as f64 + 2.0)
        .fold(0.0f64, f64::max);
    let target_w = total_area.sqrt().ceil().max(widest).max(1.0);
    let mut placements: BTreeMap<String, (f64, f64, f64, f64)> = BTreeMap::new();
    let (mut sx, mut sy, mut shelf_h) = (0f64, 0f64, 0f64);
    for role in ROLE_ORDER {
        if let Some(c) = crops.get(*role) {
            let (pw, ph) = (c.width as f64 + 2.0, c.height as f64 + 2.0);
            if sx > 0.0 && sx + pw > target_w {
                sy += shelf_h;
                sx = 0.0;
                shelf_h = 0.0;
            }
            placements.insert(role.to_string(), (sx, sy, c.width as f64, c.height as f64));
            sx += pw;
            shelf_h = shelf_h.max(ph);
        }
    }
    let page_w = placements
        .values()
        .map(|p| p.0 + p.2 + 2.0)
        .fold(0.0f64, f64::max);
    let page_h = sy + shelf_h;
    let mut atlas = Image {
        width: page_w as u32,
        height: page_h as u32,
        rgba: vec![0u8; (page_w * page_h * 4.0) as usize],
    };
    for role in ROLE_ORDER {
        if let (Some(c), Some(p)) = (crops.get(*role), placements.get(*role)) {
            for y in 0..c.height as usize {
                for x in 0..c.width as usize {
                    let si = (y * c.width as usize + x) * 4;
                    let di = (((p.1 as usize + y) * atlas.width as usize) + p.0 as usize + x) * 4;
                    atlas.rgba[di..di + 4].copy_from_slice(&c.rgba[si..si + 4]);
                }
            }
        }
    }
    let atlas_uri = format!("data:image/png;base64,{}", base64_encode(&encode_png(&atlas)));

    let has = |r: &str| by_role.contains_key(r);
    let mut parameters = vec![
        param("ParamAngleX", -30.0, 30.0, 0.0),
        param("ParamAngleY", -30.0, 30.0, 0.0),
        param("ParamAngleZ", -30.0, 30.0, 0.0),
        param("ParamEyeLOpen", 0.0, 1.0, 1.0),
        param("ParamEyeROpen", 0.0, 1.0, 1.0),
        param("ParamEyeBallX", -1.0, 1.0, 0.0),
        param("ParamEyeBallY", -1.0, 1.0, 0.0),
        param("ParamMouthOpenY", 0.0, 1.0, 0.0),
        param("ParamMouthForm", -1.0, 1.0, 0.0),
        param("ParamBreath", 0.0, 1.0, 0.0),
    ];
    if has("blush_L") || has("blush_R") {
        parameters.push(param("ParamCheek", 0.0, 1.0, 0.0));
    }
    if has("brow_L") || has("brow_R") {
        parameters.push(param("ParamBrowLY", -1.0, 1.0, 0.0));
        parameters.push(param("ParamBrowRY", -1.0, 1.0, 0.0));
    }
    if has("body") {
        parameters.push(param("ParamBodyAngleX", -10.0, 10.0, 0.0));
        parameters.push(param("ParamBodyAngleY", -10.0, 10.0, 0.0));
        parameters.push(param("ParamBodyAngleZ", -10.0, 10.0, 0.0));
    }
    if has("arm_L") {
        parameters.push(param("ParamArmL", -30.0, 30.0, 0.0));
    }
    if has("arm_R") {
        parameters.push(param("ParamArmR", -30.0, 30.0, 0.0));
    }
    if has("hair_front") || has("hair_back") || has("hair_side_L") || has("hair_side_R") {
        parameters.push(param("ParamHairSwayX", -1.0, 1.0, 0.0));
    }
    if has("hair_side_L") || has("hair_side_R") {
        parameters.push(param("ParamHairSideWave", -30.0, 30.0, 0.0));
    }

    // Deformers: matrix head + warp grid over the face plate.
    let face = &by_role["face"].1;
    let (face_cx, face_cy) = to_model(&face.bbox);
    let shift = report.turn.shift_px;
    let fore = report.turn.foreshorten;
    let (gx, gy, gw, gh) = (
        face.bbox.x as f64 - cw / 2.0,
        ch / 2.0 - face.bbox.y as f64,
        face.bbox.w as f64,
        face.bbox.h as f64,
    );
    let mut grid_points = Vec::new();
    for r in 0..=2 {
        for c in 0..=2 {
            grid_points.push(gx + gw * c as f64 / 2.0);
            grid_points.push(gy - gh * r as f64 / 2.0);
        }
    }
    let mut keyforms_2d = Vec::new();
    for &vy in &GRID_STOPS {
        for &vx in &GRID_STOPS {
            let mut offsets = Vec::new();
            for _r in 0..=2 {
                for c in 0..=2 {
                    let px = gx + gw * c as f64 / 2.0;
                    let dx = shift * (vx / 30.0) + (face_cx - px) * fore * (vx.abs() / 30.0);
                    let dy = -shift * 0.4 * (vy / 30.0);
                    offsets.push(dx);
                    offsets.push(dy);
                }
            }
            keyforms_2d.push(Grid2dKeyform { offsets });
        }
    }
    let deformers = vec![
        Deformer::Matrix {
            id: "headDeformer".into(),
            parent: None,
            pivot: Pivot {
                x: face_cx,
                y: face_cy,
            },
            transform: None,
            bindings: Some(vec![
                Binding {
                    parameter: "ParamAngleX".into(),
                    channel: "rotate".into(),
                    from: -5.0,
                    to: 5.0,
                },
                Binding {
                    parameter: "ParamAngleZ".into(),
                    channel: "rotate".into(),
                    from: -5.0,
                    to: 5.0,
                },
            ]),
        },
        Deformer::Warp {
            id: "headWarp".into(),
            parent: Some("headDeformer".into()),
            grid: WarpGrid {
                cols: 2,
                rows: 2,
                points: grid_points,
            },
            warps: None,
            warp2d: Some(Warp2d {
                parameter: "ParamAngleX".into(),
                parameter_y: "ParamAngleY".into(),
                values_x: GRID_STOPS.to_vec(),
                values_y: GRID_STOPS.to_vec(),
                keyforms_2d,
            }),
        },
    ];

    let face_roles = [
        "face", "blush_L", "blush_R", "nose", "mouth", "mouth_inner", "mouth_tongue",
        "mouth_teeth", "lip_lower", "lip_upper", "eye_L", "eye_R", "iris_L", "iris_R",
        "brow_L", "brow_R",
    ];
    let mut parts: Vec<Part> = Vec::new();
    for (order, role) in ROLE_ORDER.iter().enumerate() {
        let Some((_, m)) = by_role.get(*role) else {
            continue;
        };
        let place = placements[*role];
        let mesh = grid_mesh(page_w, page_h, place);
        let (cx, cy) = to_model(&m.bbox);
        let mut part = Part {
            id: role.to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
            width: m.bbox.w as f64,
            height: m.bbox.h as f64,
            transform: Transform {
                x: cx,
                y: cy,
                rotation: None,
                scale_x: None,
                scale_y: None,
                opacity: None,
            },
            order: order as i64,
            bindings: None,
            texture: Some(TextureRef {
                index: 0,
                uv: UvRect {
                    x: place.0 / page_w,
                    y: place.1 / page_h,
                    width: place.2 / page_w,
                    height: place.3 / page_h,
                },
            }),
            deformer: None,
            mesh: Some(mesh.clone()),
            warps: None,
            warp2d: None,
            warps2d: None,
            clip: None,
            occlusion: None,
        };
        if face_roles.contains(role) {
            part.deformer = Some("headWarp".into());
        } else if ["hair_front", "hair_side_L", "hair_side_R", "hair_back"].contains(role) {
            part.deformer = Some("headDeformer".into());
        }
        match *role {
            "eye_L" | "eye_R" | "iris_L" | "iris_R" => {
                let side = if role.ends_with("_L") { "L" } else { "R" };
                let open_param = if side == "L" {
                    "ParamEyeLOpen"
                } else {
                    "ParamEyeROpen"
                };
                // Eyelid fold: at open=0 every vertex lands on the
                // box's bottom edge. shortcut: a linear fold, not
                // upstream's crease-sampled lid; upgrade when the
                // crease roles join the core set.
                part.warps = Some(vec![Warp {
                    parameter: open_param.into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: warp_offsets(&mesh, |_, vy| (0.0, -(vy + 0.5))),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: vec![0.0; mesh.vertices.len()],
                        },
                    ],
                }]);
                if role.starts_with("iris") {
                    let eye_m = &report.eye[side];
                    let (rx, ry) = eye_m
                        .iris
                        .as_ref()
                        .map(|i| (i.room_x_px, i.room_y_px))
                        .unwrap_or((0.0, 0.0));
                    part.clip = Some(Clip {
                        masks: vec![format!("eye_{side}")],
                    });
                    part.bindings = Some(vec![
                        Binding {
                            parameter: "ParamEyeBallX".into(),
                            channel: "translateX".into(),
                            from: -rx,
                            to: rx,
                        },
                        Binding {
                            parameter: "ParamEyeBallY".into(),
                            channel: "translateY".into(),
                            from: -ry,
                            to: ry,
                        },
                    ]);
                }
            }
            "mouth" => {
                let open = report.mouth.as_ref().map_or(4.0, |mm| mm.open_px.max(4.0));
                let open_local = open / m.bbox.h as f64;
                part.warps = Some(vec![
                    Warp {
                        parameter: "ParamMouthOpenY".into(),
                        keyforms: vec![
                            Keyform {
                                value: 0.0,
                                offsets: vec![0.0; mesh.vertices.len()],
                            },
                            Keyform {
                                value: 1.0,
                                offsets: warp_offsets(&mesh, |_, vy| {
                                    (0.0, if vy < 0.0 { -open_local * (-vy) * 2.0 } else { 0.0 })
                                }),
                            },
                        ],
                    },
                    Warp {
                        parameter: "ParamMouthForm".into(),
                        keyforms: vec![
                            Keyform {
                                value: -1.0,
                                offsets: warp_offsets(&mesh, |vx, _| (0.0, -0.08 * vx.abs())),
                            },
                            Keyform {
                                value: 0.0,
                                offsets: vec![0.0; mesh.vertices.len()],
                            },
                            Keyform {
                                value: 1.0,
                                offsets: warp_offsets(&mesh, |vx, _| (0.0, 0.08 * vx.abs())),
                            },
                        ],
                    },
                ]);
            }
            "mouth_inner" | "lip_lower" => {
                let drop = 0.35f64;
                part.warps = Some(vec![Warp {
                    parameter: "ParamMouthOpenY".into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: vec![0.0; mesh.vertices.len()],
                        },
                        Keyform {
                            value: 1.0,
                            offsets: warp_offsets(&mesh, |_, vy| {
                                (0.0, if vy < 0.0 { -drop * (-vy) * 2.0 } else { 0.0 })
                            }),
                        },
                    ],
                }]);
            }
            "blush_L" | "blush_R" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamCheek".into(),
                    channel: "opacity".into(),
                    from: 0.25,
                    to: 1.0,
                }]);
            }
            "brow_L" | "brow_R" => {
                let p = if *role == "brow_L" {
                    "ParamBrowLY"
                } else {
                    "ParamBrowRY"
                };
                part.bindings = Some(vec![Binding {
                    parameter: p.into(),
                    channel: "translateY".into(),
                    from: -3.0,
                    to: 3.0,
                }]);
            }
            "hair_front" | "hair_back" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamHairSwayX".into(),
                    channel: "rotate".into(),
                    from: -6.0,
                    to: 6.0,
                }]);
            }
            "hair_side_L" | "hair_side_R" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamHairSideWave".into(),
                    channel: "rotate".into(),
                    from: -1.0,
                    to: 1.0,
                }]);
            }
            "arm_L" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamArmL".into(),
                    channel: "rotate".into(),
                    from: 0.0,
                    to: 1.0,
                }]);
            }
            "arm_R" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamArmR".into(),
                    channel: "rotate".into(),
                    from: 0.0,
                    to: -1.0,
                }]);
            }
            "body" => {
                part.bindings = Some(vec![Binding {
                    parameter: "ParamBodyAngleX".into(),
                    channel: "rotate".into(),
                    from: 0.0,
                    to: 1.0,
                }]);
            }
            _ => {}
        }
        parts.push(part);
    }

    let mut physics = Vec::new();
    if has("hair_front") || has("hair_back") {
        physics.push(Physics {
            id: "hairSpring".into(),
            input: Some(PhysicsInput {
                parameter: "ParamAngleX".into(),
                weight: 1.0,
                mode: Some("lag".into()),
            }),
            inputs: None,
            output: PhysicsOutput {
                parameter: "ParamHairSwayX".into(),
                scale: 0.5,
            },
            mass: 1.0,
            stiffness: 40.0,
            damping: 6.0,
        });
    }
    let mut chains = Vec::new();
    if has("hair_side_L") || has("hair_side_R") {
        chains.push(PhysicsChain {
            id: "hairSideChain".into(),
            anchor_deformer: "headDeformer".into(),
            gravity: Gravity {
                angle: -90.0,
                strength: 1.0,
            },
            segments: vec![ChainSegment {
                output: PhysicsOutput {
                    parameter: "ParamHairSideWave".into(),
                    scale: 1.0,
                },
                rest_angle: None,
                mass: 0.5,
                stiffness: 20.0,
                damping: 4.0,
            }],
        });
    }

    let (expressions, motions, loops) = declared_animations(&parameters);
    let model = Model {
        format: FORMAT_MARKER.into(),
        version: FORMAT_VERSION,
        name: name.to_string(),
        generator: Some(Generator {
            tool: tool_label.to_string(),
            rigger: Some(tool_label.to_string()),
            plugin: None,
        }),
        canvas: Canvas {
            width: cw,
            height: ch,
        },
        parameters,
        textures: Some(vec![Texture {
            source: atlas_uri,
        }]),
        parts,
        deformers: Some(deformers),
        physics: if physics.is_empty() { None } else { Some(physics) },
        physics_chains: if chains.is_empty() { None } else { Some(chains) },
        expressions: Some(expressions),
        motions: Some(motions),
        loops: Some(loops),
    };
    // The builder's own output must pass the estate validator.
    let doc = serde_json::to_value(&model).map_err(|e| e.to_string())?;
    parse_model(&doc)?;
    Ok(model)
}

fn clip(description: &str, duration: f64, curves: Vec<(&str, Vec<[f64; 2]>)>) -> MotionClip {
    MotionClip {
        description: description.into(),
        duration,
        fade_in: Some(0.1),
        fade_out: Some(0.1),
        r#loop: None,
        curves: curves
            .into_iter()
            .map(|(parameter, keys)| MotionCurve {
                parameter: parameter.into(),
                keys,
                interpolation: Some("smooth".into()),
            })
            .collect(),
    }
}

/// The declared set (SPEC §2): motions, loops, expressions with
/// non-blank descriptions, filtered to declared parameters.
/// Motion clips grouped by name — the model's motions/loops shape.
type ClipMap = std::collections::BTreeMap<String, Vec<MotionClip>>;

fn declared_animations(
    parameters: &[Parameter],
) -> (Vec<Expression>, ClipMap, ClipMap) {
    let declared = |id: &str| parameters.iter().any(|p| p.id == id);
    let expr = |id: &str, description: &str, ps: Vec<(&str, f64)>| -> Option<Expression> {
        let ps: Vec<ExpressionParameter> = ps
            .into_iter()
            .filter(|(p, _)| declared(p))
            .map(|(parameter, value)| ExpressionParameter {
                parameter: parameter.into(),
                value,
                blend: Some("overwrite".into()),
            })
            .collect();
        if ps.is_empty() {
            None
        } else {
            Some(Expression {
                id: id.into(),
                description: description.into(),
                fade_in: None,
                fade_out: None,
                parameters: ps,
            })
        }
    };
    let expressions: Vec<Expression> = [
        expr("smile", "A warm smile: mouth form up, cheeks raised.", vec![("ParamMouthForm", 0.8), ("ParamCheek", 0.4)]),
        expr("laugh", "Laughing: mouth open, eyes smiling shut.", vec![("ParamMouthOpenY", 0.7), ("ParamMouthForm", 1.0), ("ParamEyeLOpen", 0.15), ("ParamEyeROpen", 0.15)]),
        expr("wink", "A wink: the character's left eye closed.", vec![("ParamEyeLOpen", 0.0), ("ParamMouthForm", 0.4)]),
        expr("angry", "Angry: brows down, mouth tight.", vec![("ParamBrowLY", -0.8), ("ParamBrowRY", -0.8), ("ParamMouthForm", -0.5)]),
        expr("sad", "Sad: brows up, mouth form down.", vec![("ParamBrowLY", 0.7), ("ParamBrowRY", 0.7), ("ParamMouthForm", -0.7)]),
        expr("surprised", "Surprised: brows up, mouth open.", vec![("ParamBrowLY", 1.0), ("ParamBrowRY", 1.0), ("ParamMouthOpenY", 0.5)]),
        expr("shy", "Shy: cheeks full, gaze aside.", vec![("ParamCheek", 1.0), ("ParamEyeBallX", 0.5), ("ParamMouthForm", 0.3)]),
        expr("nervous", "Nervous: gaze aside, mouth tight.", vec![("ParamEyeBallX", -0.6), ("ParamMouthForm", -0.3), ("ParamCheek", 0.2)]),
        expr("relieved", "Relieved: eyes soft, breath out.", vec![("ParamEyeLOpen", 0.6), ("ParamEyeROpen", 0.6), ("ParamMouthForm", 0.3)]),
        expr("smug", "Smug: one brow up, mouth form up.", vec![("ParamBrowLY", 0.6), ("ParamMouthForm", 0.7)]),
        expr("unimpressed", "Unimpressed: eyes half open, mouth flat.", vec![("ParamEyeLOpen", 0.45), ("ParamEyeROpen", 0.45), ("ParamMouthForm", -0.1)]),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut motions = std::collections::BTreeMap::new();
    let add = |map: &mut std::collections::BTreeMap<String, Vec<MotionClip>>, name: &str, c: MotionClip, needs: &[&str]| {
        if needs.iter().all(|p| declared(p)) {
            map.insert(name.to_string(), vec![c]);
        }
    };
    add(&mut motions, "Nod", clip("Nods yes: agreement, acknowledgement.", 0.8, vec![("ParamAngleY", vec![[0.0, 0.0], [0.4, 12.0], [0.8, 0.0]])]), &["ParamAngleY"]);
    add(&mut motions, "Shake", clip("Shakes no: disagreement, refusal.", 0.9, vec![("ParamAngleX", vec![[0.0, 0.0], [0.3, -14.0], [0.6, 14.0], [0.9, 0.0]])]), &["ParamAngleX"]);
    add(&mut motions, "Tilt", clip("Tilts the head: curiosity, a question.", 1.0, vec![("ParamAngleZ", vec![[0.0, 0.0], [0.5, 10.0], [1.0, 0.0]])]), &["ParamAngleZ"]);
    add(&mut motions, "Flinch", clip("Flinches: a startle, eyes shut.", 0.5, vec![("ParamEyeLOpen", vec![[0.0, 1.0], [0.15, 0.0], [0.5, 1.0]]), ("ParamEyeROpen", vec![[0.0, 1.0], [0.15, 0.0], [0.5, 1.0]])]), &["ParamEyeLOpen", "ParamEyeROpen"]);
    add(&mut motions, "Bounce", clip("Bounces once: excitement, emphasis.", 0.6, vec![("ParamAngleY", vec![[0.0, 0.0], [0.3, -6.0], [0.6, 0.0]])]), &["ParamAngleY"]);
    add(&mut motions, "Droop", clip("Droops: tired, deflated.", 1.2, vec![("ParamAngleY", vec![[0.0, 0.0], [0.6, 10.0], [1.2, 4.0]]), ("ParamEyeLOpen", vec![[0.0, 1.0], [1.2, 0.5]]), ("ParamEyeROpen", vec![[0.0, 1.0], [1.2, 0.5]])]), &["ParamAngleY", "ParamEyeLOpen"]);
    add(&mut motions, "Wink", clip("Winks once with the character's left eye.", 0.5, vec![("ParamEyeLOpen", vec![[0.0, 1.0], [0.2, 0.0], [0.5, 1.0]])]), &["ParamEyeLOpen"]);
    add(&mut motions, "Giggle", clip("Giggles: small shakes, mouth open.", 0.9, vec![("ParamAngleZ", vec![[0.0, 0.0], [0.3, 3.0], [0.6, -3.0], [0.9, 0.0]]), ("ParamMouthOpenY", vec![[0.0, 0.0], [0.45, 0.5], [0.9, 0.0]])]), &["ParamAngleZ", "ParamMouthOpenY"]);
    add(&mut motions, "Bow", clip("Bows: thanks, apology, greeting.", 1.4, vec![("ParamAngleY", vec![[0.0, 0.0], [0.7, 22.0], [1.4, 0.0]])]), &["ParamAngleY"]);
    add(&mut motions, "TurnAway", clip("Turns away: refusal, embarrassment.", 1.0, vec![("ParamAngleX", vec![[0.0, 0.0], [0.5, 26.0], [1.0, 0.0]])]), &["ParamAngleX"]);

    let mut loops = std::collections::BTreeMap::new();
    add(&mut loops, "Listening", clip("Listening: small nods on a slow cycle.", 2.4, vec![("ParamAngleY", vec![[0.0, 0.0], [1.2, 5.0], [2.4, 0.0]])]), &["ParamAngleY"]);
    add(&mut loops, "Thinking", clip("Thinking: gaze up and aside, head tilted.", 3.0, vec![("ParamAngleZ", vec![[0.0, 0.0], [1.5, 6.0], [3.0, 0.0]]), ("ParamEyeBallY", vec![[0.0, 0.0], [1.5, 0.5], [3.0, 0.0]])]), &["ParamAngleZ", "ParamEyeBallY"]);
    add(&mut loops, "Swaying", clip("Swaying: a slow side-to-side drift.", 3.6, vec![("ParamAngleX", vec![[0.0, 0.0], [1.8, 6.0], [3.6, 0.0]])]), &["ParamAngleX"]);

    (expressions, motions, loops)
}

/// The measurement report as the tool returns it.
pub fn measure_layers(layers: &[Layer]) -> Result<Value, String> {
    Ok(report_json(&measure(layers)?))
}

#[cfg(test)]
pub(crate) fn synthetic_layers() -> Vec<Layer> {
    fn img(w: u32, h: u32) -> Image {
        Image {
            width: w,
            height: h,
            rgba: vec![0u8; (w * h * 4) as usize],
        }
    }
    fn rect(img: &mut Image, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        for yy in y..y + h {
            for xx in x..x + w {
                let i = ((yy * img.width + xx) * 4) as usize;
                img.rgba[i..i + 4].copy_from_slice(&rgba);
            }
        }
    }
    fn ellipse(img: &mut Image, cx: f64, cy: f64, rx: f64, ry: f64, rgba: [u8; 4]) {
        for y in 0..img.height {
            for x in 0..img.width {
                let d = ((x as f64 - cx) / rx).powi(2) + ((y as f64 - cy) / ry).powi(2);
                if d <= 1.0 {
                    let i = ((y * img.width + x) * 4) as usize;
                    img.rgba[i..i + 4].copy_from_slice(&rgba);
                }
            }
        }
    }
    let (w, h) = (200u32, 200u32);
    let mut face = img(w, h);
    ellipse(&mut face, 100.0, 95.0, 60.0, 70.0, [240, 210, 180, 255]);
    let mut eye_l = img(w, h);
    rect(&mut eye_l, 105, 80, 30, 16, [255, 255, 255, 255]);
    let mut eye_r = img(w, h);
    rect(&mut eye_r, 65, 80, 30, 16, [255, 255, 255, 255]);
    let mut iris_l = img(w, h);
    rect(&mut iris_l, 113, 82, 14, 12, [40, 80, 160, 255]);
    let mut iris_r = img(w, h);
    rect(&mut iris_r, 73, 82, 14, 12, [40, 80, 160, 255]);
    let mut mouth = img(w, h);
    rect(&mut mouth, 88, 125, 24, 10, [180, 90, 90, 255]);
    rect(&mut mouth, 92, 127, 16, 6, [10, 5, 5, 255]);
    let mut hair = img(w, h);
    rect(&mut hair, 35, 10, 130, 35, [60, 40, 90, 255]);
    let mut body = img(w, h);
    rect(&mut body, 55, 160, 90, 40, [80, 120, 200, 255]);
    vec![
        Layer { role: "face".into(), image: face },
        Layer { role: "eye_L".into(), image: eye_l },
        Layer { role: "eye_R".into(), image: eye_r },
        Layer { role: "iris_L".into(), image: iris_l },
        Layer { role: "iris_R".into(), image: iris_r },
        Layer { role: "mouth".into(), image: mouth },
        Layer { role: "hair_front".into(), image: hair },
        Layer { role: "body".into(), image: body },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planted_measurements_are_exact() {
        let layers = synthetic_layers();
        let r = measure(&layers).unwrap();
        let face = r.layers.iter().find(|l| l.role == "face").unwrap();
        assert_eq!((face.bbox.x, face.bbox.y, face.bbox.w, face.bbox.h), (40, 25, 121, 141));
        let eye_l = &r.eye["L"];
        assert_eq!((eye_l.bbox.x, eye_l.bbox.y, eye_l.bbox.w, eye_l.bbox.h), (105, 80, 30, 16));
        assert_eq!(eye_l.blink_travel_px, 16.0);
        assert!(r.head_half_width_at_eye_row >= 59.5 && r.head_half_width_at_eye_row <= 60.5, "{}", r.head_half_width_at_eye_row);
        let mouth = r.mouth.as_ref().unwrap();
        assert_eq!((mouth.bbox.w, mouth.bbox.h), (24, 10));
        assert_eq!(mouth.open_px, 6.0);
        assert_eq!(mouth.width_px, 16.0);
        let iris = eye_l.iris.as_ref().unwrap();
        assert_eq!(iris.room_x_px, 8.0);
        assert_eq!(iris.room_y_px, 2.0);
        assert!(iris.size_flag.is_none());
    }

    #[test]
    fn rig_builds_validates_and_is_deterministic() {
        let layers = synthetic_layers();
        let a = build_rig(&layers, "planted", "meister-rig@0.1.0").unwrap();
        let b = build_rig(&layers, "planted", "meister-rig@0.1.0").unwrap();
        assert_eq!(write_model(&a), write_model(&b));
        let doc = serde_json::to_value(&a).unwrap();
        parse_model(&doc).unwrap();
        assert_eq!(a.generator.as_ref().unwrap().tool, "meister-rig@0.1.0");
        assert!(a.part("iris_L").unwrap().clip.is_some());
        assert!(a.part("eye_L").unwrap().warps.is_some());
        assert!(a.physics.is_some());
    }

    #[test]
    fn missing_role_and_partial_lips_refused() {
        let mut layers = synthetic_layers();
        layers.retain(|l| l.role != "face");
        assert!(measure(&layers).unwrap_err().contains("missing required role \"face\""));
        let mut layers = synthetic_layers();
        layers.push(Layer {
            role: "mouth_inner".into(),
            image: Image { width: 200, height: 200, rgba: vec![0u8; 200 * 200 * 4] },
        });
        let e = measure(&layers).unwrap_err();
        assert!(e.contains("partial") || e.contains("mixed"), "{e}");
    }

    #[test]
    fn zero_alpha_layer_refused() {
        let mut layers = synthetic_layers();
        for l in &mut layers {
            if l.role == "mouth" {
                l.image.rgba.iter_mut().for_each(|b| *b = 0);
            }
        }
        let e = measure(&layers).unwrap_err();
        assert!(e.contains("empty layer"), "{e}");
    }

    #[test]
    fn empty_set_refused() {
        assert!(measure(&[]).unwrap_err().contains("empty layer set"));
    }

    #[test]
    fn report_is_json_shaped() {
        let v = measure_layers(&synthetic_layers()).unwrap();
        assert_eq!(v["canvas"], serde_json::json!([200, 200]));
    }
}
