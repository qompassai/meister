//! Camera tangent resolution and evaluation (SPEC §4, §5).
//!
//! Tangents are derivatives with respect to frame (value per
//! frame). A segment is governed by its LEFT key's tangent mode:
//! `smooth` takes Catmull-Rom finite differences at both ends,
//! `linear` takes the secant at both ends (Hermite with the secant
//! at both ends reproduces the line exactly), and `step` takes zero
//! at both ends. Each key carries separate `tan_in` / `tan_out`, so
//! each segment's pair is resolved independently.
//!
//! Frozen-form evaluation: a segment whose `tan_out` (left) and
//! `tan_in` (right) are zero for position, target, AND fov is a
//! step segment and holds the left key's state. Otherwise the
//! segment is the cubic Hermite through the endpoint values with
//! those tangents. (A smooth segment whose Catmull-Rom tangents
//! happen to be zero on every track at both ends is degenerate and
//! reads as a step; this is the one place the frozen numeric form
//! cannot distinguish the modes, and it is recorded in the lane
//! record.)

use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{CineError, CineResult};
use crate::validate::{frame_range, validate};

/// Per-frame camera state: the pure output of evaluation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CameraState {
    pub frame: i64,
    pub setup: String,
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub fov_deg: f64,
}

#[derive(Debug, Clone, Copy)]
struct Tangents {
    position: [f64; 3],
    target: [f64; 3],
    fov: f64,
}

#[derive(Debug, Clone, Copy)]
struct ResolvedKey {
    frame: i64,
    position: [f64; 3],
    target: [f64; 3],
    fov: f64,
    tan_in: Tangents,
    tan_out: Tangents,
}

const ZERO: Tangents = Tangents {
    position: [0.0; 3],
    target: [0.0; 3],
    fov: 0.0,
};

fn get_vec3(value: &Value) -> [f64; 3] {
    let a = value.as_array().expect("validated vec3");
    [
        a[0].as_f64().expect("validated number"),
        a[1].as_f64().expect("validated number"),
        a[2].as_f64().expect("validated number"),
    ]
}

fn read_tangents(key: &Value, name: &str) -> Tangents {
    let block = &key[name];
    Tangents {
        position: get_vec3(&block["position"]),
        target: get_vec3(&block["target"]),
        fov: block["fov"].as_f64().expect("validated number"),
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn div(a: [f64; 3], d: f64) -> [f64; 3] {
    [a[0] / d, a[1] / d, a[2] / d]
}

/// Resolve every key of one setup to explicit Hermite tangents.
/// The document must already have passed validation.
fn resolve_setup(keys: &[Value], frozen: bool) -> Vec<ResolvedKey> {
    let n = keys.len();
    let frames: Vec<i64> = keys
        .iter()
        .map(|k| k["frame"].as_i64().expect("validated frame"))
        .collect();
    let positions: Vec<[f64; 3]> = keys.iter().map(|k| get_vec3(&k["position"])).collect();
    let targets: Vec<[f64; 3]> = keys.iter().map(|k| get_vec3(&k["target"])).collect();
    let fovs: Vec<f64> = keys
        .iter()
        .map(|k| k["fov_deg"].as_f64().expect("validated fov"))
        .collect();

    if frozen {
        return (0..n)
            .map(|i| ResolvedKey {
                frame: frames[i],
                position: positions[i],
                target: targets[i],
                fov: fovs[i],
                tan_in: read_tangents(&keys[i], "tan_in"),
                tan_out: read_tangents(&keys[i], "tan_out"),
            })
            .collect();
    }

    // Catmull-Rom finite differences (derivative wrt frame);
    // endpoint keys use one-sided differences (SPEC §4).
    let mut deriv_pos = vec![[0.0; 3]; n];
    let mut deriv_tgt = vec![[0.0; 3]; n];
    let mut deriv_fov = vec![0.0; n];
    for i in 0..n {
        let (lo, hi) = if n == 1 {
            (0, 0)
        } else if i == 0 {
            (0, 1)
        } else if i == n - 1 {
            (n - 2, n - 1)
        } else {
            (i - 1, i + 1)
        };
        let span = (frames[hi] - frames[lo]) as f64;
        if span > 0.0 {
            deriv_pos[i] = div(sub(positions[hi], positions[lo]), span);
            deriv_tgt[i] = div(sub(targets[hi], targets[lo]), span);
            deriv_fov[i] = (fovs[hi] - fovs[lo]) / span;
        }
    }

    let mut tan_in = vec![ZERO; n];
    let mut tan_out = vec![ZERO; n];
    for i in 0..n {
        tan_in[i] = Tangents {
            position: deriv_pos[i],
            target: deriv_tgt[i],
            fov: deriv_fov[i],
        };
        tan_out[i] = tan_in[i];
    }
    for i in 0..n - 1 {
        let span = (frames[i + 1] - frames[i]) as f64;
        let mode = keys[i]["tangent"].as_str().expect("validated mode");
        let (out_t, in_t) = match mode {
            "linear" => {
                let secant = Tangents {
                    position: div(sub(positions[i + 1], positions[i]), span),
                    target: div(sub(targets[i + 1], targets[i]), span),
                    fov: (fovs[i + 1] - fovs[i]) / span,
                };
                (secant, secant)
            }
            "step" => (ZERO, ZERO),
            _ => (
                Tangents {
                    position: deriv_pos[i],
                    target: deriv_tgt[i],
                    fov: deriv_fov[i],
                },
                Tangents {
                    position: deriv_pos[i + 1],
                    target: deriv_tgt[i + 1],
                    fov: deriv_fov[i + 1],
                },
            ),
        };
        tan_out[i] = out_t;
        tan_in[i + 1] = in_t;
    }

    (0..n)
        .map(|i| ResolvedKey {
            frame: frames[i],
            position: positions[i],
            target: targets[i],
            fov: fovs[i],
            tan_in: tan_in[i],
            tan_out: tan_out[i],
        })
        .collect()
}

fn tangents_to_json(t: Tangents) -> Value {
    json!({
        "position": t.position,
        "target": t.target,
        "fov": t.fov,
    })
}

/// Freeze a working document (SPEC §5): validate, resolve every
/// setup's tangents to explicit Hermite form, write the canonical
/// form, and stamp `freeze.hash`. An already-frozen, hash-valid
/// document is returned unchanged. Twin freezes are byte-identical.
pub fn freeze_document(doc: &Value) -> CineResult<Value> {
    validate(doc)?;
    if doc.get("freeze").is_some() {
        return Ok(doc.clone());
    }
    let mut frozen = doc.clone();
    let frozen_flag = false;
    if let Some(setups) = frozen["setups"].as_object_mut() {
        for setup in setups.values_mut() {
            let keys = setup["keys"].as_array().expect("validated keys").clone();
            let resolved = resolve_setup(&keys, frozen_flag);
            let new_keys: Vec<Value> = resolved
                .iter()
                .map(|k| {
                    json!({
                        "frame": k.frame,
                        "position": k.position,
                        "target": k.target,
                        "fov_deg": k.fov,
                        "tan_in": tangents_to_json(k.tan_in),
                        "tan_out": tangents_to_json(k.tan_out),
                    })
                })
                .collect();
            setup["keys"] = Value::Array(new_keys);
        }
    }
    let hash = crate::canonical::canonical_hash(&frozen);
    frozen["freeze"] = json!({
        "hash": hash,
        "tool": "cine-core",
        "version": env!("CARGO_PKG_VERSION"),
    });
    Ok(frozen)
}

fn hermite(u: f64, p0: f64, p1: f64, m0: f64, m1: f64, span: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    h00 * p0 + h10 * span * m0 + h01 * p1 + h11 * span * m1
}

fn is_zero(t: Tangents) -> bool {
    t.position == [0.0; 3] && t.target == [0.0; 3] && t.fov == 0.0
}

fn state_at(frame: i64, setup: &str, key: &ResolvedKey) -> CameraState {
    CameraState {
        frame,
        setup: setup.to_string(),
        position: key.position,
        target: key.target,
        fov_deg: key.fov,
    }
}

fn evaluate_unchecked(doc: &Value, frame: i64) -> CineResult<CameraState> {
    // Active setup: the last cut at or before `frame`.
    let mut active: Option<&str> = None;
    for cut in doc["cuts"].as_array().expect("validated cuts") {
        if cut["frame"].as_i64().expect("validated frame") <= frame {
            active = Some(cut["setup"].as_str().expect("validated setup"));
        } else {
            break;
        }
    }
    let setup_name =
        active.ok_or_else(|| CineError::range(format!("no cut at or before frame {frame}")))?;
    let keys = doc["setups"][setup_name]["keys"]
        .as_array()
        .expect("validated keys")
        .clone();
    let frozen = doc.get("freeze").is_some();
    let resolved = resolve_setup(&keys, frozen);
    let first = resolved.first().expect("validated non-empty keys");
    let last = resolved.last().expect("validated non-empty keys");
    if frame <= first.frame {
        return Ok(state_at(frame, setup_name, first));
    }
    if frame >= last.frame {
        return Ok(state_at(frame, setup_name, last));
    }
    for pair in resolved.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if frame >= a.frame && frame < b.frame {
            if is_zero(a.tan_out) && is_zero(b.tan_in) {
                // Step segment: hold the left key until the next key.
                return Ok(state_at(frame, setup_name, &a));
            }
            let span = (b.frame - a.frame) as f64;
            let u = (frame - a.frame) as f64 / span;
            let mut position = [0.0; 3];
            let mut target = [0.0; 3];
            for c in 0..3 {
                position[c] = hermite(
                    u,
                    a.position[c],
                    b.position[c],
                    a.tan_out.position[c],
                    b.tan_in.position[c],
                    span,
                );
                target[c] = hermite(
                    u,
                    a.target[c],
                    b.target[c],
                    a.tan_out.target[c],
                    b.tan_in.target[c],
                    span,
                );
            }
            let fov_deg = hermite(u, a.fov, b.fov, a.tan_out.fov, b.tan_in.fov, span);
            return Ok(CameraState {
                frame,
                setup: setup_name.to_string(),
                position,
                target,
                fov_deg,
            });
        }
    }
    Ok(state_at(frame, setup_name, last))
}

/// Evaluate the camera state at `frame`. Pure function of the
/// document and the frame (SPEC §4): a working document is resolved
/// in memory exactly as freeze would resolve it; a frozen document
/// is hash-verified by validation first.
pub fn evaluate(doc: &Value, frame: i64) -> CineResult<CameraState> {
    validate(doc)?;
    let (start, end) = frame_range(doc)?;
    if frame < start || frame >= end {
        return Err(CineError::range(format!(
            "eval frame {frame} is outside the shot range [{start}, {end})"
        )));
    }
    evaluate_unchecked(doc, frame)
}

/// Evaluate without re-validating (manifest generation over an
/// already-validated frozen document).
pub(crate) fn evaluate_validated(doc: &Value, frame: i64) -> CineResult<CameraState> {
    evaluate_unchecked(doc, frame)
}
