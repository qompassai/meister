//! estate-rig/1 rig surface (Group 7): the folded `meister-rig`
//! crate (crates/meister-rig, this tree) served as pure document
//! transforms — validate / describe / measure / auto-rig /
//! render-poses / probe over the iki fold-in (VTuber grill item 7,
//! Owner ruling 2026-12-28). Stateless like `avatar` and `osf`:
//! no store, no lane record; the one exception is
//! `auto_from_layers`' optional `output_path`, which writes the
//! rigged model JSON where the caller names it.
//!
//! Layer input is `[{role, png_hex}]` (the `osf` hex idiom): the
//! rigger's contract is role-named PNG layers, the output shape of
//! sumus C1 `layersplit/1`. There is no image-generation leg here.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::hash::sha256_hex;

fn model_arg(args: &Value) -> Result<meister_rig::Model, String> {
    let v = args
        .get("model")
        .ok_or_else(|| "model: missing model (object or JSON string)".to_string())?;
    meister_rig::model_from_value(v)
}

fn layers_arg(args: &Value) -> Result<Vec<meister_rig::Layer>, String> {
    let v = args
        .get("layers")
        .ok_or_else(|| "layers: missing layer set".to_string())?;
    meister_rig::decode_layers(v)
}

/// `meister_rig_validate`: the model, validated — or the one
/// path-qualified refusal, wrapped by dispatch.
pub fn validate(args: &Value) -> Result<Value, String> {
    let model = model_arg(args)?;
    Ok(json!({
        "valid": true,
        "name": model.name,
        "parts": model.parts.len(),
        "parameters": model.parameters.len(),
    }))
}

/// `meister_rig_describe`: the patch-writer's view of the model.
pub fn describe(args: &Value) -> Result<Value, String> {
    let model = model_arg(args)?;
    Ok(json!({"summary": meister_rig::describe(&model)}))
}

/// `meister_rig_measure_layers`: the measurement report without
/// building a rig.
pub fn measure_layers(args: &Value) -> Result<Value, String> {
    let layers = layers_arg(args)?;
    Ok(json!({"report": meister_rig::measure_layers(&layers)?}))
}

/// `meister_rig_auto_from_layers`: rig the layer set; write the
/// model JSON when `output_path` is given.
pub fn auto_from_layers(args: &Value) -> Result<Value, String> {
    let layers = layers_arg(args)?;
    let name = args
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("character");
    if name.is_empty() || name.len() > 128 {
        return Err("name: must be 1..=128 characters".into());
    }
    let model = meister_rig::build_rig(&layers, name, &meister_rig::tool_label())?;
    let text = meister_rig::write_model(&model);
    let mut written_path = String::new();
    if let Some(path) = args.get("output_path").and_then(|p| p.as_str())
        && !path.is_empty()
    {
        std::fs::write(path, &text)
            .map_err(|e| format!("output_path: cannot write {path}: {e}"))?;
        written_path = path.to_string();
    }
    Ok(json!({
        "model": serde_json::to_value(&model).map_err(|e| e.to_string())?,
        "model_json": text,
        "written_path": written_path,
        "parts": model.parts.len(),
        "parameters": model.parameters.len(),
    }))
}

/// `meister_rig_render_poses`: driven-render the named poses
/// (parameter sets and/or expression names) to PNG frames.
pub fn render_poses(args: &Value) -> Result<Value, String> {
    let model = model_arg(args)?;
    let poses = args
        .get("poses")
        .and_then(|p| p.as_array())
        .ok_or_else(|| "poses: expected an array of {name, parameters?, expression?}".to_string())?;
    if poses.is_empty() || poses.len() > 16 {
        return Err("poses: must carry 1..=16 poses".into());
    }
    let mut frames = Vec::new();
    for (i, pose) in poses.iter().enumerate() {
        let name = pose
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or_else(|| format!("poses[{i}].name: missing pose name"))?
            .to_string();
        let mut store: meister_rig::Pose = BTreeMap::new();
        if let Some(expr) = pose.get("expression").and_then(|e| e.as_str()) {
            store = meister_rig::expression_pose(&model, expr)
                .map_err(|e| format!("poses[{i}]: {e}"))?;
        }
        if let Some(params) = pose.get("parameters") {
            let obj = params
                .as_object()
                .ok_or_else(|| format!("poses[{i}].parameters: expected an object"))?;
            for (k, v) in obj {
                let value = v
                    .as_f64()
                    .ok_or_else(|| format!("poses[{i}].parameters.{k}: expected a number"))?;
                if model.parameter(k).is_none() {
                    return Err(format!(
                        "poses[{i}].parameters.{k}: undeclared parameter \"{k}\""
                    ));
                }
                store.insert(k.clone(), value);
            }
        }
        let frame = meister_rig::render_pose(&model, &store)?;
        let png = meister_rig::encode_png(&frame);
        frames.push(json!({
            "name": name,
            "png_base64": meister_rig::base64_encode(&png),
            "width": frame.width,
            "height": frame.height,
            "sha256": sha256_hex(&png),
        }));
    }
    Ok(json!({"frames": frames}))
}

/// `meister_rig_probe`: the driven self-check (rest + extremes).
pub fn probe(args: &Value) -> Result<Value, String> {
    let model = model_arg(args)?;
    Ok(json!({"report": meister_rig::probe(&model)?}))
}
