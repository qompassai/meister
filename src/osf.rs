//! OpenSeeFace protocol source (VTuber grill item 2, meister leg):
//! decode OpenSeeFace UDP frames and map them onto the estate
//! face-parameter set (`estate-faceparams/1`, the C4 parameter set),
//! emitting a recorded parameter stream — a take — that an author
//! reviews and freezes. A pure document transform in the shape of
//! `avatar` (Group 7): hex frames in, the JSONL take out; it touches
//! no store and writes nothing. Video/tracking stays reference-only
//! (code-as-animation law, D-1397): the take, not the camera, is the
//! artefact.
//!
//! # Verify-first record
//!
//! The frame layout was verified by the coordinator against the
//! SENDER source (`facetracker.py` packet construction, lines
//! 280–357) and the receiver (`Unity/OpenSee.cs` gaze derivation,
//! lines 179–180) in the BSD-2 OpenSeeFace clone — NOT from a live
//! capture. Sender/receiver skew is the named residual. The feature
//! notes below were read firsthand from `tracker.py`'s
//! `FeatureExtractor`/`Feature` (~lines 148–330) and `remedian.py`
//! in that clone.
//!
//! # Frame format (little-endian, packed, exactly 1785 bytes)
//!
//! - 0: f64 timestamp_s; 8: i32 face_id; 12/16: f32 image w/h
//! - 20: f32 eye_open_right; 24: f32 eye_open_left (0..1 openness,
//!   1 = open; sender `tracker.py:479–485`:
//!   `eye_blink[0] = RIGHT = 1 − clamp(−eye_r, 0..1)`, `[1] = LEFT`)
//! - 28: u8 success (1 = 3D fit ok); 29: f32 pnp_error
//! - 33: f32×4 quaternion (x, y, z, w); 49: f32×3 euler_raw (OpenCV
//!   RQDecomp3x3 degrees — carried raw, never derived from: it wraps)
//! - 61: f32×3 translation; 73: f32×68 landmark confidences
//! - 345: 68 2D points, each packed (y, x) — row then column, image
//!   coords; points 66/67 are the pupils
//! - 889: 70 3D points, each packed (x, −y, −z) — the sender negates
//!   y and z on the wire; the decoder restores sender space
//!   (x, y, z). Points 66/67 = pupil positions, 68/69 = eyeball
//!   centres (receiver: right gaze from 66−68, left from 67−69)
//! - 1729: f32×14 features (wire order in [`FEATURE_NAMES`])
//!
//! # The 14 features: raw measure + normalisation
//!
//! Raw measures (`FeatureExtractor.update`, on the 68 landmarks;
//! `norm_distance_y` = mean nose-bridge segment length,
//! `norm_distance_x` = mean jaw width):
//!
//! - `eye_l` / `eye_r`: lid gap of the eye's aligned points —
//!   |mean(upper-lid y) − mean(lower-lid y)| / norm_distance_y
//!   (left eye points 42–47, right 36–41, aligned on the eye corners)
//! - `eyebrow_steepness_l/r`: the aligned brow line's angle in
//!   degrees, sign-flipped on the left, minus the mean face
//!   alignment angle (`norm_angle`)
//! - `eyebrow_quirk_l/r`: max |inner brow points' y − outer brow y|
//!   / norm_distance_y
//! - `eyebrow_updown_l/r`: (mean brow-endpoint y − nose-top y)
//!   / norm_distance_y
//! - `mouth_corner_updown_l/r`: (upper-mouth-line y − inner corner
//!   y) / norm_distance_y (left corner point 62, right 58)
//! - `mouth_corner_inout_l/r`: |face centre-line x − corner x|
//!   / norm_distance_x
//! - `mouth_open`: |mean lower-inner-lip y − mean upper-inner-lip y|
//!   / norm_distance_y
//! - `mouth_wide`: |corner-to-corner x distance| / norm_distance_x
//!
//! Normalisation (`Feature.update_state` over `remedian.py`): each
//! feature keeps a running median (Remedian: nested
//! medians-of-medians, k = 64) and learned min/max, set when a sample
//! deviates from the median by more than the feature's threshold
//! (0.15 default; 0.05 steepness/quirk; 0.02 inout/wide), relative.
//! Output is median-relative: below the median it scales over
//! (median − min) to −1, above over (max − median) to +1, with hard
//! min/max inset 15% toward the median and decaying; the result is
//! exponentially smoothed (`last·0.2 + new·0.8`). So every feature
//! is ~0 at the sitter's neutral and roughly −1..1 at the learned
//! extremes — the gains below are stated against that scale.

use std::fmt;
use std::net::UdpSocket;

use serde_json::{Value, json};

/// Exact packed frame size in bytes.
pub const FRAME_BYTES: usize = 1785;
/// Gaze gain: a normalised pupil-offset direction component is a
/// small fraction at comfortable gaze angles, so it is scaled up
/// before clamping to −1..1.
pub const GAZE_GAIN: f32 = 2.0;
/// Brow gain against the median-relative up/down feature.
pub const BROW_GAIN: f32 = 1.0;
/// Mouth-open gain against the median-relative open feature.
pub const MOUTH_GAIN: f32 = 1.0;
/// Mouth-form gain against the mean corner up/down feature.
pub const FORM_GAIN: f32 = 1.0;

/// The 14 features in wire order.
pub const FEATURE_NAMES: [&str; 14] = [
    "eye_l",
    "eye_r",
    "eyebrow_steepness_l",
    "eyebrow_updown_l",
    "eyebrow_quirk_l",
    "eyebrow_steepness_r",
    "eyebrow_updown_r",
    "eyebrow_quirk_r",
    "mouth_corner_updown_l",
    "mouth_corner_inout_l",
    "mouth_corner_updown_r",
    "mouth_corner_inout_r",
    "mouth_open",
    "mouth_wide",
];

/// The 11 estate parameters: (id, min, max, default).
pub const PARAM_SPEC: [(&str, f32, f32, f32); 11] = [
    ("ParamAngleX", -30.0, 30.0, 0.0),
    ("ParamAngleY", -30.0, 30.0, 0.0),
    ("ParamAngleZ", -30.0, 30.0, 0.0),
    ("ParamEyeLOpen", 0.0, 1.0, 1.0),
    ("ParamEyeROpen", 0.0, 1.0, 1.0),
    ("ParamEyeBallX", -1.0, 1.0, 0.0),
    ("ParamEyeBallY", -1.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
];

/// A named decode failure. Bad input is refused, never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsfError {
    /// The datagram/buffer is not exactly [`FRAME_BYTES`] long.
    WrongLength { got: usize },
    /// A hex frame string is not valid hex.
    BadHex,
    /// The tool argument is missing or of the wrong shape.
    BadArgs(String),
}

impl fmt::Display for OsfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OsfError::WrongLength { got } => {
                write!(
                    f,
                    "osf_frame_length: expected {FRAME_BYTES} bytes, got {got}"
                )
            }
            OsfError::BadHex => write!(f, "osf_frame_hex: invalid hex"),
            OsfError::BadArgs(m) => write!(f, "osf_args: {m}"),
        }
    }
}

/// One decoded frame, in sender space (see the module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub timestamp_s: f64,
    pub face_id: i32,
    pub image_width: f32,
    pub image_height: f32,
    pub eye_open_right: f32,
    pub eye_open_left: f32,
    pub success: bool,
    pub pnp_error: f32,
    /// Quaternion (x, y, z, w).
    pub quaternion: [f32; 4],
    /// Raw OpenCV euler triple, carried, never derived from.
    pub euler_raw: [f32; 3],
    pub translation: [f32; 3],
    pub confidences: [f32; 68],
    /// 2D landmarks as (row, column) = (y, x), image coords.
    pub points_2d: [[f32; 2]; 68],
    /// 3D landmarks restored to sender space (x, y, z).
    pub points_3d: [[f32; 3]; 70],
    /// The 14 features, in [`FEATURE_NAMES`] order.
    pub features: [f32; 14],
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn f64(&mut self) -> f64 {
        let v = f64::from_le_bytes(self.b[self.at..self.at + 8].try_into().unwrap());
        self.at += 8;
        v
    }
    fn i32(&mut self) -> i32 {
        let v = i32::from_le_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn u8(&mut self) -> u8 {
        let v = self.b[self.at];
        self.at += 1;
        v
    }
}

/// Decode one frame. Pure on bytes; any length other than exactly
/// [`FRAME_BYTES`] is refused by name.
pub fn decode(bytes: &[u8]) -> Result<Frame, OsfError> {
    if bytes.len() != FRAME_BYTES {
        return Err(OsfError::WrongLength { got: bytes.len() });
    }
    let mut r = Reader { b: bytes, at: 0 };
    let timestamp_s = r.f64();
    let face_id = r.i32();
    let image_width = r.f32();
    let image_height = r.f32();
    let eye_open_right = r.f32();
    let eye_open_left = r.f32();
    let success = r.u8() != 0;
    let pnp_error = r.f32();
    let quaternion = [r.f32(), r.f32(), r.f32(), r.f32()];
    let euler_raw = [r.f32(), r.f32(), r.f32()];
    let translation = [r.f32(), r.f32(), r.f32()];
    let mut confidences = [0.0; 68];
    for c in &mut confidences {
        *c = r.f32();
    }
    let mut points_2d = [[0.0; 2]; 68];
    for p in &mut points_2d {
        *p = [r.f32(), r.f32()]; // wire order (y, x): row, column
    }
    let mut points_3d = [[0.0; 3]; 70];
    for p in &mut points_3d {
        let (x, neg_y, neg_z) = (r.f32(), r.f32(), r.f32());
        *p = [x, -neg_y, -neg_z]; // restore sender space
    }
    let mut features = [0.0; 14];
    for feat in &mut features {
        *feat = r.f32();
    }
    debug_assert_eq!(r.at, FRAME_BYTES);
    Ok(Frame {
        timestamp_s,
        face_id,
        image_width,
        image_height,
        eye_open_right,
        eye_open_left,
        success,
        pnp_error,
        quaternion,
        euler_raw,
        translation,
        confidences,
        points_2d,
        points_3d,
        features,
    })
}

/// The one thin I/O surface: receive a single datagram and decode
/// it. Tests never touch this; they stay on bytes.
#[allow(dead_code)] // the one I/O surface; tests stay on bytes
pub fn recv_frame(sock: &UdpSocket) -> Result<Frame, OsfError> {
    let mut buf = [0u8; FRAME_BYTES + 512];
    let (n, _) = sock
        .recv_from(&mut buf)
        .map_err(|e| OsfError::BadArgs(format!("udp recv: {e}")))?;
    decode(&buf[..n])
}

/// The 11 estate parameters for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub angle_x: f32,
    pub angle_y: f32,
    pub angle_z: f32,
    pub eye_l_open: f32,
    pub eye_r_open: f32,
    pub eye_ball_x: f32,
    pub eye_ball_y: f32,
    pub brow_l_y: f32,
    pub brow_r_y: f32,
    pub mouth_open_y: f32,
    pub mouth_form: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            angle_x: 0.0,
            angle_y: 0.0,
            angle_z: 0.0,
            eye_l_open: 1.0,
            eye_r_open: 1.0,
            eye_ball_x: 0.0,
            eye_ball_y: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            mouth_open_y: 0.0,
            mouth_form: 0.0,
        }
    }
}

impl Params {
    fn to_json(&self) -> Value {
        json!({
            "ParamAngleX": self.angle_x,
            "ParamAngleY": self.angle_y,
            "ParamAngleZ": self.angle_z,
            "ParamEyeLOpen": self.eye_l_open,
            "ParamEyeROpen": self.eye_r_open,
            "ParamEyeBallX": self.eye_ball_x,
            "ParamEyeBallY": self.eye_ball_y,
            "ParamBrowLY": self.brow_l_y,
            "ParamBrowRY": self.brow_r_y,
            "ParamMouthOpenY": self.mouth_open_y,
            "ParamMouthForm": self.mouth_form,
        })
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}
fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    finite(v).clamp(lo, hi)
}
fn clamp01(v: f32) -> f32 {
    clamp(v, 0.0, 1.0)
}

/// Head angles from the quaternion, YXZ Euler in degrees, clamped
/// to ±30. Sign convention, calibrated on planted quaternions (see
/// the tests): a +20° rotation about +Y reads ParamAngleX = +20,
/// about +X reads ParamAngleY = +20, about +Z reads
/// ParamAngleZ = +20, in sender (OpenCV camera) space — x right,
/// y down, z into the scene. The raw euler triple is never used:
/// it wraps.
fn angles_from_quaternion(q: [f32; 4]) -> (f32, f32, f32) {
    let norm = (q.iter().map(|v| v * v).sum::<f32>()).sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let (x, y, z, w) = (q[0] / norm, q[1] / norm, q[2] / norm, q[3] / norm);
    // Rotation matrix, then YXZ extraction:
    // pitch = asin(−m12), yaw = atan2(m02, m22), roll = atan2(m10, m11).
    let m02 = 2.0 * (x * z + y * w);
    let m10 = 2.0 * (x * y + z * w);
    let m11 = 1.0 - 2.0 * (x * x + z * z);
    let m12 = 2.0 * (y * z - x * w);
    let m22 = 1.0 - 2.0 * (x * x + y * y);
    let yaw = m02.atan2(m22).to_degrees();
    let pitch = (-m12).clamp(-1.0, 1.0).asin().to_degrees();
    let roll = m10.atan2(m11).to_degrees();
    (
        clamp(yaw, -30.0, 30.0),
        clamp(pitch, -30.0, 30.0),
        clamp(roll, -30.0, 30.0),
    )
}

/// Map one successful frame onto the parameter set.
pub fn map_frame(frame: &Frame) -> Params {
    let (angle_x, angle_y, angle_z) = angles_from_quaternion(frame.quaternion);
    // Gaze: per eye, pupil − eyeball centre in restored sender
    // space; normalised direction, mean over both eyes.
    let mut gaze = [0.0f32; 2];
    let mut eyes = 0.0f32;
    for (pupil, centre) in [(66usize, 68usize), (67, 69)] {
        let d = [
            frame.points_3d[pupil][0] - frame.points_3d[centre][0],
            frame.points_3d[pupil][1] - frame.points_3d[centre][1],
            frame.points_3d[pupil][2] - frame.points_3d[centre][2],
        ];
        let len = (d.iter().map(|v| v * v).sum::<f32>()).sqrt();
        if len.is_finite() && len > 0.0 {
            gaze[0] += d[0] / len;
            gaze[1] += d[1] / len;
            eyes += 1.0;
        }
    }
    let (eye_ball_x, eye_ball_y) = if eyes > 0.0 {
        (
            clamp(gaze[0] / eyes * GAZE_GAIN, -1.0, 1.0),
            // Sender y is down; ParamEyeBallY is + = up.
            clamp(-gaze[1] / eyes * GAZE_GAIN, -1.0, 1.0),
        )
    } else {
        (0.0, 0.0)
    };
    let f = &frame.features;
    Params {
        angle_x,
        angle_y,
        angle_z,
        eye_l_open: clamp01(frame.eye_open_left),
        eye_r_open: clamp01(frame.eye_open_right),
        eye_ball_x,
        eye_ball_y,
        brow_l_y: clamp(f[3] * BROW_GAIN, -1.0, 1.0),
        brow_r_y: clamp(f[6] * BROW_GAIN, -1.0, 1.0),
        mouth_open_y: clamp01(f[12] * MOUTH_GAIN),
        mouth_form: clamp((f[8] + f[10]) / 2.0 * FORM_GAIN, -1.0, 1.0),
    }
}

/// The stream header line (`estate-faceparams/1`).
pub fn header_json() -> Value {
    json!({
        "format": "estate-faceparams/1",
        "source": {
            "kind": "openseeface-protocol",
            "protocol": "OpenSeeFace UDP frame",
            "frame_bytes": FRAME_BYTES,
            "gains": {
                "gaze": GAZE_GAIN,
                "brow": BROW_GAIN,
                "mouth_open": MOUTH_GAIN,
                "mouth_form": FORM_GAIN,
            },
        },
        "params": PARAM_SPEC.iter().map(|(id, min, max, default)| {
            json!({"id": id, "min": min, "max": max, "default": default})
        }).collect::<Vec<_>>(),
    })
}

/// A stateful source: frames in, take lines out. On a `success = 0`
/// frame it emits `face: false` with the previous parameters held
/// (C4 doctrine: hold, never invent); before any success the held
/// values are the parameter defaults.
#[derive(Debug, Default)]
pub struct Source {
    held: Params,
    index: u64,
}

impl Source {
    pub fn new() -> Self {
        Source::default()
    }

    /// Push one decoded frame; returns its take line as JSON.
    pub fn push(&mut self, frame: &Frame) -> Value {
        if frame.success {
            self.held = map_frame(frame);
        }
        let i = self.index;
        self.index += 1;
        let mut features = serde_json::Map::new();
        for (name, value) in FEATURE_NAMES.iter().zip(frame.features.iter()) {
            features.insert((*name).to_string(), json!(finite(*value)));
        }
        json!({
            "i": i,
            "t": frame.timestamp_s,
            "face": frame.success,
            "p": self.held.to_json(),
            "aux": {
                "features": features,
                "eye_open_right": finite(frame.eye_open_right),
                "eye_open_left": finite(frame.eye_open_left),
                "pnp_error": finite(frame.pnp_error),
            },
        })
    }

    /// The whole take as JSONL: header line, then one line per frame.
    pub fn take(frames: &[Frame]) -> String {
        let mut source = Source::new();
        let mut out = header_json().to_string();
        for frame in frames {
            out.push('\n');
            out.push_str(&source.push(frame).to_string());
        }
        out.push('\n');
        out
    }
}

fn hex_decode(text: &str) -> Result<Vec<u8>, OsfError> {
    let text = text.strip_prefix("0x").unwrap_or(text);
    if !text.len().is_multiple_of(2) {
        return Err(OsfError::BadHex);
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16).ok_or(OsfError::BadHex)?;
        let lo = (pair[1] as char).to_digit(16).ok_or(OsfError::BadHex)?;
        out.push((hi * 16 + lo) as u8);
    }
    Ok(out)
}

/// The tool adapter, in `avatar::transfer`'s shape: one JSON
/// document in — `{frames_hex: ["<1785-byte frame as hex>", …]}` —
/// and `{stream, frames, face_frames}` out. Stateless: no store,
/// no lane record.
pub fn decode_take(args: &Value) -> Result<Value, String> {
    let list = args
        .get("frames_hex")
        .and_then(Value::as_array)
        .ok_or_else(|| OsfError::BadArgs("frames_hex: expected an array of hex strings".into()))
        .map_err(|e: OsfError| e.to_string())?;
    let mut frames = Vec::with_capacity(list.len());
    for item in list {
        let text = item
            .as_str()
            .ok_or_else(|| OsfError::BadArgs("frames_hex: entries must be strings".into()))
            .map_err(|e: OsfError| e.to_string())?;
        let bytes = hex_decode(text).map_err(|e| e.to_string())?;
        frames.push(decode(&bytes).map_err(|e| e.to_string())?);
    }
    let face_frames = frames.iter().filter(|f| f.success).count();
    Ok(json!({
        "stream": Source::take(&frames),
        "frames": frames.len(),
        "face_frames": face_frames,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic frame builder: every field settable, packed
    /// exactly as the sender packs it (2D as (y, x); 3D y/z negated).
    #[derive(Clone)]
    struct Spec {
        timestamp_s: f64,
        face_id: i32,
        eye_open_right: f32,
        eye_open_left: f32,
        success: u8,
        pnp_error: f32,
        quaternion: [f32; 4],
        points_2d: [[f32; 2]; 68],
        points_3d: [[f32; 3]; 70],
        features: [f32; 14],
    }

    impl Default for Spec {
        fn default() -> Self {
            Spec {
                timestamp_s: 1.25,
                face_id: 3,
                eye_open_right: 1.0,
                eye_open_left: 1.0,
                success: 1,
                pnp_error: 0.5,
                quaternion: [0.0, 0.0, 0.0, 1.0],
                points_2d: [[0.0; 2]; 68],
                points_3d: [[0.0; 3]; 70],
                features: [0.0; 14],
            }
        }
    }

    fn build(spec: &Spec) -> Vec<u8> {
        let mut b = Vec::with_capacity(FRAME_BYTES);
        let push = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(&spec.timestamp_s.to_le_bytes());
        b.extend_from_slice(&spec.face_id.to_le_bytes());
        push(&mut b, 640.0);
        push(&mut b, 480.0);
        push(&mut b, spec.eye_open_right);
        push(&mut b, spec.eye_open_left);
        b.push(spec.success);
        push(&mut b, spec.pnp_error);
        for v in spec.quaternion {
            push(&mut b, v);
        }
        for v in [0.0f32; 3] {
            push(&mut b, v); // euler_raw
        }
        for v in [0.0f32; 3] {
            push(&mut b, v); // translation
        }
        for i in 0..68 {
            push(&mut b, 0.5 + i as f32 / 100.0); // confidences
        }
        for pt in &spec.points_2d {
            push(&mut b, pt[0]); // y (row) first
            push(&mut b, pt[1]); // x (column)
        }
        for pt in &spec.points_3d {
            push(&mut b, pt[0]);
            push(&mut b, -pt[1]); // sender negates y and z on the wire
            push(&mut b, -pt[2]);
        }
        for v in spec.features {
            push(&mut b, v);
        }
        assert_eq!(b.len(), FRAME_BYTES);
        b
    }

    fn quat(axis: usize, degrees: f32) -> [f32; 4] {
        let half = degrees.to_radians() / 2.0;
        let mut q = [0.0, 0.0, 0.0, half.cos()];
        q[axis] = half.sin();
        q
    }

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.01, "{a} != {b}");
    }

    #[test]
    fn round_trip_full_field() {
        let mut spec = Spec::default();
        spec.points_2d[5] = [111.0, 222.0]; // (y, x)
        spec.points_2d[66] = [10.0, 20.0];
        spec.points_3d[7] = [1.0, 2.0, 3.0];
        spec.points_3d[68] = [-4.0, -5.0, -6.0];
        spec.features[12] = 0.75;
        let frame = decode(&build(&spec)).unwrap();
        assert_eq!(frame.timestamp_s, 1.25);
        assert_eq!(frame.face_id, 3);
        assert_eq!(frame.image_width, 640.0);
        assert_eq!(frame.eye_open_right, 1.0);
        assert!(frame.success);
        assert_eq!(frame.pnp_error, 0.5);
        assert_eq!(frame.confidences[67], 0.5 + 67.0 / 100.0);
        // 2D wire order is (y, x): row then column, preserved.
        assert_eq!(frame.points_2d[5], [111.0, 222.0]);
        assert_eq!(frame.points_2d[66], [10.0, 20.0]);
        // 3D negation restored to sender space.
        assert_eq!(frame.points_3d[7], [1.0, 2.0, 3.0]);
        assert_eq!(frame.points_3d[68], [-4.0, -5.0, -6.0]);
        assert_eq!(frame.features[12], 0.75);
    }

    #[test]
    fn mapping_blink_and_angles() {
        let mut spec = Spec::default();
        spec.eye_open_right = 0.05; // right blink
        spec.eye_open_left = 0.9;
        spec.quaternion = quat(1, 20.0); // yaw +20 about Y
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.eye_r_open, 0.05);
        close(p.eye_l_open, 0.9);
        close(p.angle_x, 20.0);
        close(p.angle_y, 0.0);
        close(p.angle_z, 0.0);

        spec.quaternion = quat(0, 15.0); // pitch about X
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.angle_y, 15.0);
        spec.quaternion = quat(2, -10.0); // roll about Z
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.angle_z, -10.0);
        spec.quaternion = quat(1, 80.0); // clamps at ±30
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.angle_x, 30.0);
    }

    #[test]
    fn mapping_gaze_brow_mouth() {
        let mut spec = Spec::default();
        // Both pupils offset +x from their centres: gaze right.
        spec.points_3d[68] = [0.0, 0.0, 10.0];
        spec.points_3d[66] = [3.0, 0.0, 14.0];
        spec.points_3d[69] = [5.0, 0.0, 10.0];
        spec.points_3d[67] = [8.0, 0.0, 14.0];
        // d = (3,0,4)/5 per eye: nx = 0.6 → 0.6·2 = 1.2 → clamp 1.
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.eye_ball_x, 1.0);
        close(p.eye_ball_y, 0.0);
        // Pupils below centres in sender space (y down) = gaze down.
        spec.points_3d[66] = [0.0, 4.0, 13.0];
        spec.points_3d[67] = [5.0, 4.0, 13.0];
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.eye_ball_x, 0.0);
        assert!(p.eye_ball_y < -0.9, "gaze down: {}", p.eye_ball_y);

        spec.features[3] = 0.5; // eyebrow_updown_l
        spec.features[6] = -0.25; // eyebrow_updown_r
        spec.features[12] = 0.4; // mouth_open
        spec.features[8] = 0.6; // mouth_corner_updown_l
        spec.features[10] = 0.2; // mouth_corner_updown_r
        let p = map_frame(&decode(&build(&spec)).unwrap());
        close(p.brow_l_y, 0.5);
        close(p.brow_r_y, -0.25);
        close(p.mouth_open_y, 0.4);
        close(p.mouth_form, 0.4);
    }

    #[test]
    fn adversarial_lengths_and_nan() {
        for len in [0usize, 1, 1784, 1786, 10000] {
            let buf = vec![0u8; len];
            assert_eq!(
                decode(&buf),
                Err(OsfError::WrongLength { got: len }),
                "len {len}"
            );
        }
        // A NaN-laden frame decodes and maps without panic, and
        // every mapped parameter stays finite.
        let mut spec = Spec::default();
        spec.quaternion = [f32::NAN; 4];
        spec.eye_open_right = f32::NAN;
        spec.features = [f32::NAN; 14];
        spec.points_3d[66] = [f32::NAN; 3];
        let frame = decode(&build(&spec)).unwrap();
        let p = map_frame(&frame);
        let vals = [
            p.angle_x,
            p.angle_y,
            p.angle_z,
            p.eye_l_open,
            p.eye_r_open,
            p.eye_ball_x,
            p.eye_ball_y,
            p.brow_l_y,
            p.brow_r_y,
            p.mouth_open_y,
            p.mouth_form,
        ];
        assert!(vals.iter().all(|v| v.is_finite()), "{vals:?}");
        // The take line serialises (no NaN leaks into the JSON).
        let take = Source::take(&[frame]);
        assert!(serde_json::from_str::<Value>(take.lines().nth(1).unwrap()).is_ok());
    }

    #[test]
    fn success_zero_holds_previous_params() {
        let mut good = Spec::default();
        good.eye_open_left = 0.3;
        good.features[12] = 0.7;
        let mut bad = good.clone();
        bad.success = 0;
        bad.eye_open_left = 0.99; // must NOT leak into the held take
        bad.features[12] = 0.0;
        let frames = [
            decode(&build(&good)).unwrap(),
            decode(&build(&bad)).unwrap(),
        ];
        let take = Source::take(&frames);
        let lines: Vec<Value> = take
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0]["format"], "estate-faceparams/1");
        assert_eq!(lines[0]["source"]["frame_bytes"], FRAME_BYTES);
        assert_eq!(lines[1]["face"], true);
        assert_eq!(lines[2]["face"], false);
        assert_eq!(lines[2]["p"], lines[1]["p"], "held, never invented");
        close(lines[2]["p"]["ParamEyeLOpen"].as_f64().unwrap() as f32, 0.3);

        // A failure as the very first frame holds the defaults.
        let take = Source::take(&[decode(&build(&bad)).unwrap()]);
        let line: Value = serde_json::from_str(take.lines().nth(1).unwrap()).unwrap();
        assert_eq!(line["face"], false);
        assert_eq!(line["p"]["ParamEyeLOpen"], 1.0);
    }

    #[test]
    fn tool_adapter_round_trip_and_refusals() {
        let bytes = build(&Spec::default());
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let out = decode_take(&json!({"frames_hex": [hex]})).unwrap();
        assert_eq!(out["frames"], 1);
        assert_eq!(out["face_frames"], 1);
        assert!(
            out["stream"]
                .as_str()
                .unwrap()
                .contains("estate-faceparams/1")
        );
        // Short frame and bad hex are named refusals, not panics.
        assert!(
            decode_take(&json!({"frames_hex": ["00"]}))
                .unwrap_err()
                .contains("osf_frame_length")
        );
        assert!(
            decode_take(&json!({"frames_hex": ["zz"]}))
                .unwrap_err()
                .contains("osf_frame_hex")
        );
        assert!(decode_take(&json!({})).is_err());
    }
}
