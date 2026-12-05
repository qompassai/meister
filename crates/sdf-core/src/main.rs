//! CLI: `sdf-core hash <spec.json>` prints the freeze hash;
//! `sdf-core eval <spec.json> <x> <y> <z>` prints `<distance> <mat>`;
//! `sdf-core mesh <spec.json> [--min x,y,z] [--max x,y,z] [--cells n]
//! [--nx n] [--ny n] [--nz n] [--uv-scale f] [--newton-steps n]` meshes
//! the spec with surface nets and prints a one-line census:
//! `verts=<n> tris=<n> volume=<v> area=<a> euler=<e> boundary=<b>
//! nonmanifold=<nm>`.
//! `sdf-core export <spec.json> <out.glb> [same flags as mesh]` writes
//! a glTF 2.0 binary and prints `wrote <path> bytes=<n> sha256=<hex>`.
//! `sdf-core import-mcsg <file.mcsg> <out.spec.json>` maps a
//! `.mcsg` donor file (see `mcsg.rs`) to a spec JSON and prints
//! `strokes=<total> mapped=<n> unmapped=<n> hash=<freeze hash>`,
//! listing unmapped strokes on stderr.
//! `sdf-core render <spec.json> <out.png> [--size WxH] [--eye x,y,z]
//! [--target x,y,z] [--fov deg]` sphere-traces the field to a PNG;
//! `sdf-core render-mesh <spec.json> <out.png> [mesh + camera flags]`
//! rasterizes the meshed spec instead. Both print
//! `wrote <path> bytes=<n> sha256=<hex> hits=<n>`.
//! Errors go to stderr with a non-zero exit.

use sdf_core::census;
use sdf_core::glb;
use sdf_core::json;
use sdf_core::mesh::MeshParams;
use sdf_core::png::write_png_rgb;
use sdf_core::render::{render_field, render_mesh, Camera, Frame};
use sdf_core::sha256::sha256_hex;
use sdf_core::{eval, mesh, Node, Vec3};
use std::process::ExitCode;

fn load_spec(path: &str) -> Result<Node, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {}", path, e))?;
    let value = json::parse(&text).map_err(|e| format!("'{}': {}", path, e))?;
    let node = Node::from_json(&value).map_err(|e| format!("'{}': {}", path, e))?;
    node.validate()
        .map_err(|e| format!("'{}': invalid spec: {}", path, e))?;
    Ok(node)
}

fn parse_vec3(s: &str) -> Result<Vec3, String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("'{}' is not x,y,z", s));
    }
    let mut c = [0.0f64; 3];
    for (i, p) in parts.iter().enumerate() {
        c[i] = p
            .parse::<f64>()
            .map_err(|_| format!("'{}' is not a number", p))?;
    }
    Ok(Vec3::new(c[0], c[1], c[2]))
}

/// Parse the mesh option flags shared by `mesh` and `export`,
/// starting at `args[start]`, over the default params (bounds ±2,
/// 32 cells, uv-scale 1).
fn parse_mesh_params(args: &[String], start: usize) -> Result<MeshParams, String> {
    let mut params = MeshParams::default_for(
        Vec3::new(-2.0, -2.0, -2.0),
        Vec3::new(2.0, 2.0, 2.0),
        32,
    );
    params.uv_scale = 1.0;
    let mut i = start;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = args
            .get(i + 1)
            .ok_or_else(|| format!("flag {} needs a value", flag))?;
        match flag {
            "--min" => params.min = parse_vec3(val)?,
            "--max" => params.max = parse_vec3(val)?,
            "--cells" => {
                let n: usize = val
                    .parse()
                    .map_err(|_| format!("'{}' is not a cell count", val))?;
                params.nx = n;
                params.ny = n;
                params.nz = n;
            }
            "--nx" => {
                params.nx = val
                    .parse()
                    .map_err(|_| format!("'{}' is not a cell count", val))?
            }
            "--ny" => {
                params.ny = val
                    .parse()
                    .map_err(|_| format!("'{}' is not a cell count", val))?
            }
            "--nz" => {
                params.nz = val
                    .parse()
                    .map_err(|_| format!("'{}' is not a cell count", val))?
            }
            "--uv-scale" => {
                params.uv_scale = val
                    .parse::<f64>()
                    .map_err(|_| format!("'{}' is not a number", val))?
            }
            "--newton-steps" => {
                params.newton_steps = val
                    .parse()
                    .map_err(|_| format!("'{}' is not a step count", val))?
            }
            other => return Err(format!("unknown flag '{}'", other)),
        }
        i += 2;
    }
    if params.nx == 0 || params.ny == 0 || params.nz == 0 {
        return Err("cell counts must be > 0".to_string());
    }
    Ok(params)
}

/// Parse the view flags shared by `render` and `render-mesh`,
/// starting at `args[start]`: camera flags (`--size`, `--eye`,
/// `--target`, `--fov`) plus the mesh flags (collected and handed to
/// `parse_mesh_params`). Defaults: 480x360, eye (2.6, 1.9, 2.6),
/// target origin, fov 40.
fn parse_view_params(
    args: &[String],
    start: usize,
) -> Result<(Camera, usize, usize, MeshParams), String> {
    let mut cam = Camera::look_at(
        Vec3::new(2.6, 1.9, 2.6),
        Vec3::new(0.0, 0.0, 0.0),
    );
    let (mut width, mut height) = (480usize, 360usize);
    let mut mesh_flags: Vec<String> = Vec::new();
    let mut i = start;
    while i < args.len() {
        let flag = args[i].as_str();
        let val = args
            .get(i + 1)
            .ok_or_else(|| format!("flag {} needs a value", flag))?;
        match flag {
            "--size" => {
                let parts: Vec<&str> = val.split('x').collect();
                if parts.len() != 2 {
                    return Err(format!("'{}' is not WxH", val));
                }
                width = parts[0]
                    .parse()
                    .map_err(|_| format!("'{}' is not a width", parts[0]))?;
                height = parts[1]
                    .parse()
                    .map_err(|_| format!("'{}' is not a height", parts[1]))?;
            }
            "--eye" => cam.eye = parse_vec3(val)?,
            "--target" => cam.target = parse_vec3(val)?,
            "--fov" => {
                cam.fov_y_deg = val
                    .parse::<f64>()
                    .map_err(|_| format!("'{}' is not a number", val))?
            }
            "--min" | "--max" | "--cells" | "--nx" | "--ny" | "--nz" | "--uv-scale"
            | "--newton-steps" => {
                mesh_flags.push(flag.to_string());
                mesh_flags.push(val.clone());
            }
            other => return Err(format!("unknown flag '{}'", other)),
        }
        i += 2;
    }
    if width == 0 || height == 0 {
        return Err("image size must be > 0".to_string());
    }
    let params = parse_mesh_params(&mesh_flags, 0)?;
    Ok((cam, width, height, params))
}

fn write_frame_png(out_path: &str, frame: &Frame) -> Result<String, String> {
    let bytes = write_png_rgb(frame.width, frame.height, &frame.rgb);
    std::fs::write(out_path, &bytes)
        .map_err(|e| format!("cannot write '{}': {}", out_path, e))?;
    Ok(format!(
        "wrote {} bytes={} sha256={} hits={}",
        out_path,
        bytes.len(),
        sha256_hex(&bytes),
        frame.hit_count()
    ))
}

fn run_mesh(args: &[String]) -> Result<String, String> {
    let path = args
        .first()
        .ok_or_else(|| "usage: sdf-core mesh <spec.json> [options]".to_string())?;
    let node = load_spec(path)?;
    let params = parse_mesh_params(args, 1)?;
    let m = mesh(&node, &params);
    let (_, boundary, nonmanifold) = census::edge_census(&m);
    Ok(format!(
        "verts={} tris={} volume={} area={} euler={} boundary={} nonmanifold={}",
        m.positions.len(),
        m.indices.len() / 3,
        json::fmt_f64(census::signed_volume(&m)),
        json::fmt_f64(census::surface_area(&m)),
        census::euler(&m),
        boundary,
        nonmanifold
    ))
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("hash") => {
            let path = args
                .get(2)
                .ok_or_else(|| "usage: sdf-core hash <spec.json>".to_string())?;
            let node = load_spec(path)?;
            Ok(node.freeze_hash())
        }
        Some("eval") => {
            if args.len() != 6 {
                return Err("usage: sdf-core eval <spec.json> <x> <y> <z>".to_string());
            }
            let node = load_spec(&args[2])?;
            let mut c = [0.0f64; 3];
            for i in 0..3 {
                c[i] = args[3 + i]
                    .parse::<f64>()
                    .map_err(|_| format!("'{}' is not a number", args[3 + i]))?;
            }
            let (d, m) = eval(&node, Vec3::new(c[0], c[1], c[2]));
            Ok(format!("{} {}", json::fmt_f64(d), m))
        }
        Some("import-mcsg") => {
            let rest = &args[2..];
            if rest.len() != 2 {
                return Err(
                    "usage: sdf-core import-mcsg <file.mcsg> <out.spec.json>".to_string(),
                );
            }
            let text = std::fs::read_to_string(&rest[0])
                .map_err(|e| format!("cannot read '{}': {}", rest[0], e))?;
            let doc = sdf_core::parse_document(&text)
                .map_err(|e| format!("'{}': {}", rest[0], e))?;
            let total = doc.stroke_count();
            let outcome = sdf_core::map_document(&doc)
                .map_err(|e| format!("'{}': {}", rest[0], e))?;
            for (shape, reason) in &outcome.unmapped {
                eprintln!("unmapped: {}: {}", shape, reason);
            }
            let json_text = outcome.spec.to_canonical_json();
            std::fs::write(&rest[1], &json_text)
                .map_err(|e| format!("cannot write '{}': {}", rest[1], e))?;
            Ok(format!(
                "strokes={} mapped={} unmapped={} hash={}",
                total,
                outcome.mapped,
                outcome.unmapped.len(),
                outcome.spec.freeze_hash()
            ))
        }
        Some("mesh") => run_mesh(&args[2..]),
        Some("render") => {
            let rest = &args[2..];
            if rest.len() < 2 {
                return Err(
                    "usage: sdf-core render <spec.json> <out.png> [camera options]".to_string(),
                );
            }
            let node = load_spec(&rest[0])?;
            let (cam, width, height, _) = parse_view_params(rest, 2)?;
            let frame = render_field(&node, &cam, width, height);
            write_frame_png(&rest[1], &frame)
        }
        Some("render-mesh") => {
            let rest = &args[2..];
            if rest.len() < 2 {
                return Err(
                    "usage: sdf-core render-mesh <spec.json> <out.png> [mesh + camera options]"
                        .to_string(),
                );
            }
            let node = load_spec(&rest[0])?;
            let (cam, width, height, params) = parse_view_params(rest, 2)?;
            let m = mesh(&node, &params);
            let frame = render_mesh(&m, &cam, width, height);
            write_frame_png(&rest[1], &frame)
        }
        Some("export") => {
            let rest = &args[2..];
            if rest.len() < 2 {
                return Err(
                    "usage: sdf-core export <spec.json> <out.glb> [mesh options]".to_string(),
                );
            }
            let node = load_spec(&rest[0])?;
            let params = parse_mesh_params(rest, 2)?;
            let m = mesh(&node, &params);
            let bytes = glb::write_glb(&m);
            std::fs::write(&rest[1], &bytes)
                .map_err(|e| format!("cannot write '{}': {}", rest[1], e))?;
            Ok(format!(
                "wrote {} bytes={} sha256={}",
                rest[1],
                bytes.len(),
                sha256_hex(&bytes)
            ))
        }
        _ => Err(
            "usage: sdf-core <hash|eval|mesh|export|render|render-mesh|import-mcsg> ..."
                .to_string(),
        ),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(out) => {
            println!("{}", out);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {}", e);
            ExitCode::FAILURE
        }
    }
}
