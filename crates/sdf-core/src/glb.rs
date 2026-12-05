//! glTF 2.0 binary (GLB) export for meshed SDF output, plus a minimal
//! reader used for round-trip verification.
//!
//! The writer emits a single buffer (the BIN chunk), one scene / node /
//! mesh / primitive, indexed triangles (mode 4), with POSITION (VEC3
//! f32, with min/max), NORMAL (VEC3 f32), TEXCOORD_0 (VEC2 f32),
//! COLOR_0 (VEC3 f32) and u32 indices. There is no materials array: the
//! default material applies and COLOR_0 carries the colour.
//!
//! Vertex colour is a *material-id visualisation*, not authored
//! colour: material 0 is neutral grey (0.75, 0.75, 0.75); material
//! `m > 0` maps through HSV -> RGB with
//! `h = frac(m * 0.6180339887498949)` (golden-ratio hue stepping),
//! `s = 0.55`, `v = 0.92`, computed in f64 and cast to f32. The mapping
//! is a pure function of the material id, so exports are byte-stable.
//!
//! The reader is a *verification reader*, not a general glTF importer:
//! it understands exactly the shape the writer emits (plus the usual
//! optional `byteOffset` fields) and rejects anything malformed — bad
//! magic, wrong version, truncated or inconsistent chunks, and
//! accessor / bufferView ranges that fall outside the BIN chunk.

use crate::json::{self, Value};
use crate::mesh::Mesh;
use crate::vec3::Vec3;

/// Deterministic vertex colour for a material id (see module docs).
pub fn material_colour(mat: u32) -> (f64, f64, f64) {
    if mat == 0 {
        return (0.75, 0.75, 0.75);
    }
    let h = (mat as f64 * 0.6180339887498949).fract();
    let s = 0.55f64;
    let v = 0.92f64;
    // HSV -> RGB, standard sector formula.
    let c = v * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h * 6.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

fn pad4(bytes: &mut Vec<u8>, pad: u8) {
    while bytes.len() % 4 != 0 {
        bytes.push(pad);
    }
}

/// Serialize `mesh` as a glTF 2.0 binary (GLB). Deterministic: the
/// same mesh always produces the same bytes.
pub fn write_glb(mesh: &Mesh) -> Vec<u8> {
    let n = mesh.positions.len();
    let nidx = mesh.indices.len();

    // BIN chunk: positions, normals, uvs, colours, indices. Every
    // section size is a multiple of 4 bytes, so all offsets are
    // 4-byte aligned by construction.
    let mut bin: Vec<u8> = Vec::new();
    let pos_off = 0usize;
    for p in &mesh.positions {
        for c in [p.x, p.y, p.z] {
            bin.extend_from_slice(&(c as f32).to_le_bytes());
        }
    }
    let nrm_off = bin.len();
    for v in &mesh.normals {
        for c in [v.x, v.y, v.z] {
            bin.extend_from_slice(&(c as f32).to_le_bytes());
        }
    }
    let uv_off = bin.len();
    for (u, v) in &mesh.uvs {
        bin.extend_from_slice(&(*u as f32).to_le_bytes());
        bin.extend_from_slice(&(*v as f32).to_le_bytes());
    }
    let col_off = bin.len();
    for &mat in &mesh.mats {
        let (r, g, b) = material_colour(mat);
        for c in [r, g, b] {
            bin.extend_from_slice(&(c as f32).to_le_bytes());
        }
    }
    let idx_off = bin.len();
    for &i in &mesh.indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let pos_len = nrm_off - pos_off;
    let nrm_len = uv_off - nrm_off;
    let uv_len = col_off - uv_off;
    let col_len = idx_off - col_off;
    let idx_len = bin.len() - idx_off;

    // POSITION min/max over the f32-cast values.
    let (mut mn, mut mx) = ([0.0f64; 3], [0.0f64; 3]);
    if n > 0 {
        mn = [f64::INFINITY; 3];
        mx = [f64::NEG_INFINITY; 3];
        for p in &mesh.positions {
            for (i, c) in [p.x, p.y, p.z].iter().enumerate() {
                let c = *c as f32 as f64;
                mn[i] = mn[i].min(c);
                mx[i] = mx[i].max(c);
            }
        }
    }

    let num = |v: f64| Value::Number(v);
    let arr3 = |a: [f64; 3]| Value::Array(vec![num(a[0]), num(a[1]), num(a[2])]);
    let view = |off: usize, len: usize, target: u32| {
        Value::Object(vec![
            ("buffer".to_string(), num(0.0)),
            ("byteOffset".to_string(), num(off as f64)),
            ("byteLength".to_string(), num(len as f64)),
            ("target".to_string(), num(target as f64)),
        ])
    };
    let accessor = |view: usize, ctype: u32, count: usize, ty: &str, minmax: Option<([f64; 3], [f64; 3])>| {
        let mut pairs = vec![
            ("bufferView".to_string(), num(view as f64)),
            ("componentType".to_string(), num(ctype as f64)),
            ("count".to_string(), num(count as f64)),
            ("type".to_string(), Value::String(ty.to_string())),
        ];
        if let Some((lo, hi)) = minmax {
            pairs.push(("min".to_string(), arr3(lo)));
            pairs.push(("max".to_string(), arr3(hi)));
        }
        Value::Object(pairs)
    };

    let doc = Value::Object(vec![
        (
            "asset".to_string(),
            Value::Object(vec![
                ("version".to_string(), Value::String("2.0".to_string())),
                ("generator".to_string(), Value::String("sdf-core".to_string())),
            ]),
        ),
        ("scene".to_string(), num(0.0)),
        (
            "scenes".to_string(),
            Value::Array(vec![Value::Object(vec![(
                "nodes".to_string(),
                Value::Array(vec![num(0.0)]),
            )])]),
        ),
        (
            "nodes".to_string(),
            Value::Array(vec![Value::Object(vec![(
                "mesh".to_string(),
                num(0.0),
            )])]),
        ),
        (
            "meshes".to_string(),
            Value::Array(vec![Value::Object(vec![(
                "primitives".to_string(),
                Value::Array(vec![Value::Object(vec![
                    (
                        "attributes".to_string(),
                        Value::Object(vec![
                            ("POSITION".to_string(), num(0.0)),
                            ("NORMAL".to_string(), num(1.0)),
                            ("TEXCOORD_0".to_string(), num(2.0)),
                            ("COLOR_0".to_string(), num(3.0)),
                        ]),
                    ),
                    ("indices".to_string(), num(4.0)),
                    ("mode".to_string(), num(4.0)),
                ])]),
            )])]),
        ),
        (
            "buffers".to_string(),
            Value::Array(vec![Value::Object(vec![(
                "byteLength".to_string(),
                num(bin.len() as f64),
            )])]),
        ),
        (
            "bufferViews".to_string(),
            Value::Array(vec![
                view(pos_off, pos_len, 34962),
                view(nrm_off, nrm_len, 34962),
                view(uv_off, uv_len, 34962),
                view(col_off, col_len, 34962),
                view(idx_off, idx_len, 34963),
            ]),
        ),
        (
            "accessors".to_string(),
            Value::Array(vec![
                accessor(0, 5126, n, "VEC3", Some((mn, mx))),
                accessor(1, 5126, n, "VEC3", None),
                accessor(2, 5126, n, "VEC2", None),
                accessor(3, 5126, n, "VEC3", None),
                accessor(4, 5125, nidx, "SCALAR", None),
            ]),
        ),
    ]);

    let mut json_bytes = doc.to_canonical_string().into_bytes();
    pad4(&mut json_bytes, b' ');
    let mut bin_chunk = bin;
    pad4(&mut bin_chunk, 0);

    let total = 12 + 8 + json_bytes.len() + 8 + bin_chunk.len();
    let mut out: Vec<u8> = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin_chunk);
    out
}

/// Data read back by [`read_glb`]: attribute values as f64 (after the
/// writer's f32 cast) and the index list.
#[derive(Clone, Debug, PartialEq)]
pub struct GlbData {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<(f64, f64)>,
    pub colours: Vec<(f64, f64, f64)>,
    pub indices: Vec<u32>,
}

fn get_arr<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    match v.get(key) {
        Some(Value::Array(items)) => Ok(items),
        _ => Err(format!("missing or non-array '{}'", key)),
    }
}

fn get_num(v: &Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(|x| x.as_f64())
        .ok_or_else(|| format!("missing or non-numeric '{}'", key))
}

fn get_usize(v: &Value, key: &str) -> Result<usize, String> {
    let n = get_num(v, key)?;
    if n < 0.0 || n.fract() != 0.0 || n > usize::MAX as f64 {
        return Err(format!("'{}' = {} is not a valid count/offset", key, n));
    }
    Ok(n as usize)
}

/// Read one accessor's raw elements from the BIN chunk, validating
/// every range. Returns (componentType, count, components-per-element,
/// byte slice of the element data).
fn accessor_bytes<'a>(
    doc: &Value,
    bin: &'a [u8],
    idx: usize,
) -> Result<(u32, usize, usize, &'a [u8]), String> {
    let accessors = get_arr(doc, "accessors")?;
    let acc = accessors
        .get(idx)
        .ok_or_else(|| format!("accessor {} out of range", idx))?;
    let views = get_arr(doc, "bufferViews")?;
    let view_idx = get_usize(acc, "bufferView")?;
    let view = views
        .get(view_idx)
        .ok_or_else(|| format!("bufferView {} out of range", view_idx))?;
    let view_off = get_usize(view, "byteOffset").unwrap_or(0);
    let view_len = get_usize(view, "byteLength")?;
    if view_off.checked_add(view_len).map_or(true, |end| end > bin.len()) {
        return Err(format!(
            "bufferView {} range [{}, {}) exceeds BIN chunk length {}",
            view_idx,
            view_off,
            view_off + view_len,
            bin.len()
        ));
    }
    let ctype = get_num(acc, "componentType")? as u32;
    let comp_size = match ctype {
        5126 => 4, // FLOAT
        5125 => 4, // UNSIGNED_INT
        5123 => 2, // UNSIGNED_SHORT
        _ => return Err(format!("unsupported componentType {}", ctype)),
    };
    let ty = acc
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or_else(|| "accessor missing 'type'".to_string())?;
    let comps = match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        _ => return Err(format!("unsupported accessor type '{}'", ty)),
    };
    let count = get_usize(acc, "count")?;
    let acc_off = get_usize(acc, "byteOffset").unwrap_or(0);
    let byte_len = count
        .checked_mul(comps * comp_size)
        .ok_or_else(|| "accessor byte length overflow".to_string())?;
    if acc_off.checked_add(byte_len).map_or(true, |end| end > view_len) {
        return Err(format!(
            "accessor {} range [{}, {}) exceeds its bufferView length {}",
            idx,
            acc_off,
            acc_off + byte_len,
            view_len
        ));
    }
    let start = view_off + acc_off;
    Ok((ctype, count, comps, &bin[start..start + byte_len]))
}

fn read_floats(doc: &Value, bin: &[u8], idx: usize, comps: usize) -> Result<Vec<f64>, String> {
    let (ctype, count, c, bytes) = accessor_bytes(doc, bin, idx)?;
    if ctype != 5126 || c != comps {
        return Err(format!(
            "accessor {}: expected FLOAT with {} components, got componentType {} / {} components",
            idx, comps, ctype, c
        ));
    }
    let mut out = Vec::with_capacity(count * comps);
    for chunk in bytes.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64);
    }
    Ok(out)
}

/// Minimal GLB reader for round-trip verification (see module docs).
/// Validates the header, chunk structure and lengths, and every
/// accessor range before reading any data.
pub fn read_glb(bytes: &[u8]) -> Result<GlbData, String> {
    if bytes.len() < 12 {
        return Err(format!("GLB too short: {} bytes", bytes.len()));
    }
    if &bytes[0..4] != b"glTF" {
        return Err("bad magic: not a GLB file".to_string());
    }
    let u32_at = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    let version = u32_at(4);
    if version != 2 {
        return Err(format!("unsupported GLB version {}", version));
    }
    let total = u32_at(8) as usize;
    if total != bytes.len() {
        return Err(format!(
            "header length {} does not match actual length {} (truncated or padded file)",
            total,
            bytes.len()
        ));
    }

    // Walk the chunks.
    let mut json_text: Option<String> = None;
    let mut bin: Option<&[u8]> = None;
    let mut off = 12usize;
    while off < bytes.len() {
        if off + 8 > bytes.len() {
            return Err("truncated chunk header".to_string());
        }
        let clen = u32_at(off) as usize;
        let ctype = &bytes[off + 4..off + 8];
        let data_start = off + 8;
        let data_end = data_start
            .checked_add(clen)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| {
                format!(
                    "chunk at offset {} declares {} bytes, exceeding file length {}",
                    off,
                    clen,
                    bytes.len()
                )
            })?;
        let data = &bytes[data_start..data_end];
        if ctype == b"JSON" {
            if json_text.is_some() {
                return Err("duplicate JSON chunk".to_string());
            }
            json_text = Some(
                std::str::from_utf8(data)
                    .map_err(|_| "JSON chunk is not valid UTF-8".to_string())?
                    .trim_end()
                    .to_string(),
            );
        } else if ctype == b"BIN\0" {
            if bin.is_some() {
                return Err("duplicate BIN chunk".to_string());
            }
            bin = Some(data);
        }
        off = data_end;
    }
    let json_text = json_text.ok_or_else(|| "missing JSON chunk".to_string())?;
    let bin = bin.ok_or_else(|| "missing BIN chunk".to_string())?;
    let doc = json::parse(&json_text).map_err(|e| format!("JSON chunk: {}", e))?;

    // The declared buffer length must fit the BIN chunk.
    let buffers = get_arr(&doc, "buffers")?;
    let buf0 = buffers
        .first()
        .ok_or_else(|| "buffers array is empty".to_string())?;
    let declared = get_usize(buf0, "byteLength")?;
    if declared > bin.len() {
        return Err(format!(
            "buffer byteLength {} exceeds BIN chunk length {}",
            declared,
            bin.len()
        ));
    }

    let meshes = get_arr(&doc, "meshes")?;
    let mesh0 = meshes
        .first()
        .ok_or_else(|| "meshes array is empty".to_string())?;
    let prims = get_arr(mesh0, "primitives")?;
    let prim = prims
        .first()
        .ok_or_else(|| "primitives array is empty".to_string())?;
    let attrs = prim
        .get("attributes")
        .ok_or_else(|| "primitive missing 'attributes'".to_string())?;
    let acc_idx = |name: &str| -> Result<usize, String> {
        attrs
            .get(name)
            .and_then(|v| v.as_f64())
            .map(|n| n as usize)
            .ok_or_else(|| format!("primitive missing attribute '{}'", name))
    };

    let pos = read_floats(&doc, bin, acc_idx("POSITION")?, 3)?;
    let nrm = read_floats(&doc, bin, acc_idx("NORMAL")?, 3)?;
    let uv = read_floats(&doc, bin, acc_idx("TEXCOORD_0")?, 2)?;
    let col = read_floats(&doc, bin, acc_idx("COLOR_0")?, 3)?;

    let idx_acc = prim
        .get("indices")
        .and_then(|v| v.as_f64())
        .map(|n| n as usize)
        .ok_or_else(|| "primitive missing 'indices'".to_string())?;
    let (ctype, count, comps, ibytes) = accessor_bytes(&doc, bin, idx_acc)?;
    if comps != 1 {
        return Err("index accessor must be SCALAR".to_string());
    }
    let mut indices = Vec::with_capacity(count);
    match ctype {
        5125 => {
            for chunk in ibytes.chunks_exact(4) {
                indices.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
        }
        5123 => {
            for chunk in ibytes.chunks_exact(2) {
                indices.push(u16::from_le_bytes([chunk[0], chunk[1]]) as u32);
            }
        }
        _ => return Err(format!("unsupported index componentType {}", ctype)),
    }

    let vec3s = |flat: Vec<f64>| -> Vec<Vec3> {
        flat.chunks_exact(3)
            .map(|c| Vec3::new(c[0], c[1], c[2]))
            .collect()
    };
    Ok(GlbData {
        positions: vec3s(pos),
        normals: vec3s(nrm),
        uvs: uv.chunks_exact(2).map(|c| (c[0], c[1])).collect(),
        colours: col
            .chunks_exact(3)
            .map(|c| (c[0], c[1], c[2]))
            .collect(),
        indices,
    })
}
