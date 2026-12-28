//! meister-rig — the estate-rig/1 rig core for meister.
//!
//! A native Rust rebuild of the iki mechanism (zeikar/iki, MIT),
//! folded into meister under the Owner ruling of 2026-12-28
//! (VTuber grill item 7): the `estate-rig/1` format with its
//! fail-fast path-qualified validator and deterministic writer,
//! the deterministic pixel-measurement rigger over role-named PNG
//! layers, and a deterministic CPU driven render for pose gates.
//!
//! The rigger's input contract is role-named PNG layers — exactly
//! the output shape of sumus C1 `layersplit/1`. Drawn parts route
//! to wai txt2img / C1; there is NO image-generation leg here, and
//! no Gemini/hosted/paid leg in any form.
//!
//! The driven render exists to serve the gates and the MCP
//! surface; it is not a replacement for a production renderer
//! (lumen-live2d / torogao-live2d). Physics stepping is not part
//! of the pose render (poses are static parameter sets).
//!
//! Residuals (named, not built): upstream's rigPlan/patches/
//! customParts/extraParameters/extraPhysics and forearm/eye-set
//! zoo; atlas quantisation (this atlas is lossless PNG); the
//! crease-sampled eyelid (the blink is a linear fold); physics
//! stepping in the driven render.

pub mod model;
pub mod png;
pub mod render;
pub mod rig;

use serde_json::{Value, json};

pub use model::{
    FORMAT_MARKER, FORMAT_VERSION, Model, load_model, parse_model, write_model,
};
pub use png::{Image, base64_decode, base64_encode, decode_png, encode_png, hex_decode, hex_encode};
pub use render::{Pose, expression_pose, probe, render_pose};
pub use rig::{Layer, build_rig, check_roles, measure, measure_layers, report_json};

/// The generator label this build writes into rigged models.
pub fn tool_label() -> String {
    format!("meister-rig@{}", env!("CARGO_PKG_VERSION"))
}

/// `meister_rig_describe`'s view: the patch-writer's summary of a
/// validated model (upstream `describe_iki` shape, estate subset).
pub fn describe(model: &Model) -> Value {
    let parts: Vec<Value> = model
        .parts
        .iter()
        .map(|p| {
            let warps: Vec<Value> = p
                .warps
                .as_ref()
                .map(|ws| {
                    ws.iter()
                        .map(|w| {
                            json!({
                                "parameter": w.parameter,
                                "stops": w.keyforms.iter().map(|k| k.value).collect::<Vec<_>>(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let warps2d: Vec<Value> = p
                .all_warps2d()
                .iter()
                .map(|w| {
                    json!({
                        "parameter": w.parameter,
                        "parameterY": w.parameter_y,
                        "stopsX": w.values_x,
                        "stopsY": w.values_y,
                    })
                })
                .collect();
            json!({
                "id": p.id,
                "box": {
                    "x": p.transform.x - p.width / 2.0,
                    "y": p.transform.y - p.height / 2.0,
                    "width": p.width,
                    "height": p.height,
                },
                "order": p.order,
                "deformer": p.deformer,
                "warps": warps,
                "warps2d": warps2d,
                "clip": p.clip.as_ref().map(|c| c.masks.clone()),
            })
        })
        .collect();
    let group_summary = |groups: &Option<std::collections::BTreeMap<String, Vec<model::MotionClip>>>| -> Value {
        let mut out = serde_json::Map::new();
        if let Some(groups) = groups {
            for (name, clips) in groups {
                let mut params: Vec<String> = clips
                    .first()
                    .map(|c| c.curves.iter().map(|cv| cv.parameter.clone()).collect())
                    .unwrap_or_default();
                params.sort();
                out.insert(
                    name.clone(),
                    json!({
                        "clips": clips.len(),
                        "description": clips.first().map(|c| c.description.clone()).unwrap_or_default(),
                        "parameters": params,
                    }),
                );
            }
        }
        Value::Object(out)
    };
    json!({
        "format": model.format,
        "version": model.version,
        "name": model.name,
        "generator": serde_json::to_value(&model.generator).unwrap_or(Value::Null),
        "canvas": {"width": model.canvas.width, "height": model.canvas.height},
        "parameters": model.parameters.iter().map(|p| json!({
            "id": p.id, "min": p.min, "max": p.max, "default": p.default,
        })).collect::<Vec<_>>(),
        "parts": parts,
        "deformers": model.deformers.as_ref().map(|ds| ds.iter().map(|d| json!({
            "id": d.id(), "kind": if d.is_warp() { "warp" } else { "matrix" }, "parent": d.parent(),
        })).collect::<Vec<_>>()).unwrap_or_default(),
        "expressions": model.expressions.as_ref().map(|es| es.iter().map(|e| json!({
            "id": e.id, "description": e.description,
        })).collect::<Vec<_>>()).unwrap_or_default(),
        "motions": group_summary(&model.motions),
        "loops": group_summary(&model.loops),
        "physics": model.physics.as_ref().map(|ps| ps.len()).unwrap_or(0),
        "physicsChains": model.physics_chains.as_ref().map(|ps| ps.len()).unwrap_or(0),
    })
}

/// Decode a tool layer set: `[{role, png_hex}]` into layers.
pub fn decode_layers(args: &Value) -> Result<Vec<Layer>, String> {
    let list = args
        .as_array()
        .ok_or_else(|| "layers: expected an array of {role, png_hex}".to_string())?;
    if list.len() > 64 {
        return Err("layers: more than 64 layers (bound is 64)".into());
    }
    let mut out = Vec::new();
    for (i, entry) in list.iter().enumerate() {
        let role = entry
            .get("role")
            .and_then(|r| r.as_str())
            .ok_or_else(|| format!("layers[{i}].role: missing role"))?;
        let hex = entry
            .get("png_hex")
            .and_then(|r| r.as_str())
            .ok_or_else(|| format!("layers[{i}].png_hex: missing PNG hex"))?;
        if hex.len() > 32 * 1024 * 1024 {
            return Err(format!("layers[{i}].png_hex: exceeds the 16 MiB layer bound"));
        }
        let bytes = hex_decode(hex).map_err(|e| format!("layers[{i}].png_hex: {e}"))?;
        let image = decode_png(&bytes)
            .map_err(|e| format!("layers[{i}] (\"{role}\"): corrupt PNG: {e}"))?;
        out.push(Layer {
            role: role.to_string(),
            image,
        });
    }
    Ok(out)
}

/// Accept a model as an inline object or a JSON string (the
/// upstream MCP normalisation), and validate it.
pub fn model_from_value(v: &Value) -> Result<Model, String> {
    match v {
        Value::String(s) => load_model(s),
        Value::Object(_) => parse_model(v),
        _ => Err("model: expected a JSON object or a JSON string".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_to_end_layers_rig_validate_render() {
        let layers = rig::synthetic_layers();
        // Through the tool-shaped hex path, as the MCP surface sees it.
        let arg_layers: Vec<Value> = layers
            .iter()
            .map(|l| {
                json!({
                    "role": l.role,
                    "png_hex": hex_encode(&encode_png(&l.image)),
                })
            })
            .collect();
        let decoded = decode_layers(&Value::Array(arg_layers)).unwrap();
        let report = measure_layers(&decoded).unwrap();
        assert_eq!(report["canvas"], json!([200, 200]));
        let model = build_rig(&decoded, "e2e", &tool_label()).unwrap();
        let text = write_model(&model);
        let back = load_model(&text).unwrap();
        assert_eq!(write_model(&back), text, "round-trip must be byte-identical");
        let desc = describe(&model);
        assert_eq!(desc["name"], "e2e");
        assert!(desc["parts"].as_array().unwrap().len() >= 8);
    }

    #[test]
    fn corrupt_png_and_wrong_marker_refused() {
        let bad = json!([{"role": "face", "png_hex": hex_encode(b"not a png")}]);
        let e = decode_layers(&bad).unwrap_err();
        assert!(e.contains("corrupt PNG"), "{e}");
        let e = model_from_value(&json!({"format": "iki"})).unwrap_err();
        assert!(e.contains("format"), "{e}");
    }
}

