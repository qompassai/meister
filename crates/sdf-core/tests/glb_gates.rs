//! T3 GLB gates (PART-A-PLAN §5, T3): round-trip through the
//! hand-rolled writer/reader, byte determinism, and the reader-level
//! planted-error controls (bad magic, truncated BIN, out-of-range
//! accessor offset must each be refused).

use sdf_core::glb::{material_colour, read_glb, write_glb};
use sdf_core::json::{self, Value};
use sdf_core::mesh::{mesh, MeshParams};
use sdf_core::sha256::sha256_hex;
use sdf_core::spec::Node;
use sdf_core::vec3::Vec3;

fn torus_params() -> MeshParams {
    MeshParams::default_for(
        Vec3::new(-3.0, -3.0, -3.0),
        Vec3::new(3.0, 3.0, 3.0),
        48,
    )
}

fn f32v(v: f64) -> f64 {
    v as f32 as f64
}

// Gate 1: round-trip. Everything the reader returns must equal the
// f32-cast originals exactly; indices exactly; header length field
// equals the actual byte length; chunk lengths consistent.
#[test]
fn gate_round_trip() {
    let torus = Node::torus(2.0, 0.5, 1);
    let m = mesh(&torus, &torus_params());
    assert!(!m.positions.is_empty());
    let bytes = write_glb(&m);

    // Header.
    assert_eq!(&bytes[0..4], b"glTF");
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    assert_eq!(version, 2);
    let total = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    assert_eq!(total, bytes.len(), "header length field vs actual length");

    // Chunk walk: lengths must tile the file exactly after the header.
    let mut off = 12usize;
    let mut saw_json = false;
    let mut saw_bin = false;
    while off < bytes.len() {
        let clen =
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
                as usize;
        let ctype = &bytes[off + 4..off + 8];
        assert_eq!(clen % 4, 0, "chunk length must be 4-aligned");
        assert!(off + 8 + clen <= bytes.len(), "chunk overruns file");
        if ctype == b"JSON" {
            saw_json = true;
        } else if ctype == b"BIN\0" {
            saw_bin = true;
        } else {
            panic!("unexpected chunk type {:?}", ctype);
        }
        off += 8 + clen;
    }
    assert_eq!(off, bytes.len(), "chunks must tile the file exactly");
    assert!(saw_json && saw_bin);

    let data = read_glb(&bytes).expect("reader must accept the writer's output");
    assert_eq!(data.positions.len(), m.positions.len());
    for (i, p) in m.positions.iter().enumerate() {
        assert_eq!(
            data.positions[i],
            Vec3::new(f32v(p.x), f32v(p.y), f32v(p.z)),
            "position {} round-trip",
            i
        );
        let n = m.normals[i];
        assert_eq!(
            data.normals[i],
            Vec3::new(f32v(n.x), f32v(n.y), f32v(n.z)),
            "normal {} round-trip",
            i
        );
        let (u, v) = m.uvs[i];
        assert_eq!(data.uvs[i], (f32v(u), f32v(v)), "uv {} round-trip", i);
        let (r, g, b) = material_colour(m.mats[i]);
        assert_eq!(
            data.colours[i],
            (f32v(r), f32v(g), f32v(b)),
            "colour {} round-trip",
            i
        );
    }
    assert_eq!(data.indices, m.indices, "indices round-trip exactly");
}

// Gate 2: determinism — two exports of the same mesh are byte-identical.
#[test]
fn gate_determinism() {
    let torus = Node::torus(2.0, 0.5, 1);
    let m = mesh(&torus, &torus_params());
    let a = write_glb(&m);
    let b = write_glb(&m);
    assert_eq!(a, b);
    assert_eq!(sha256_hex(&a), sha256_hex(&b));
}

// Gate 3: reader refuses planted corruption (reader-level controls).
#[test]
fn gate_reader_refuses() {
    let torus = Node::torus(2.0, 0.5, 1);
    let m = mesh(&torus, &torus_params());
    let good = write_glb(&m);
    assert!(read_glb(&good).is_ok(), "control: unmodified GLB must parse");

    // (a) Bad magic.
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    let res = read_glb(&bad_magic);
    assert!(res.is_err(), "bad magic must be refused");
    println!("bad magic refused: {}", res.unwrap_err());

    // (b) Truncated mid-BIN (60% of the file).
    let truncated = &good[..good.len() * 3 / 5];
    let res = read_glb(truncated);
    assert!(res.is_err(), "truncated GLB must be refused");
    println!("truncated GLB refused: {}", res.unwrap_err());

    // (c) Accessor with an out-of-range offset: rewrite the JSON chunk
    // with bufferViews[0].byteOffset pushed far beyond the BIN chunk,
    // keeping the rest of the file (and its lengths) well-formed.
    let json_len =
        u32::from_le_bytes([good[12], good[13], good[14], good[15]]) as usize;
    let json_text = std::str::from_utf8(&good[20..20 + json_len])
        .unwrap()
        .trim_end()
        .to_string();
    let mut doc = json::parse(&json_text).unwrap();
    let views = match &mut doc {
        Value::Object(pairs) => pairs
            .iter_mut()
            .find(|(k, _)| k == "bufferViews")
            .map(|(_, v)| v)
            .unwrap(),
        _ => panic!("GLB JSON root must be an object"),
    };
    let first_view = match views {
        Value::Array(items) => &mut items[0],
        _ => panic!("bufferViews must be an array"),
    };
    match first_view {
        Value::Object(pairs) => {
            for (k, v) in pairs.iter_mut() {
                if k == "byteOffset" {
                    *v = Value::Number(1_000_000_000.0);
                }
            }
        }
        _ => panic!("bufferView must be an object"),
    }
    let mut new_json = doc.to_canonical_string().into_bytes();
    while new_json.len() % 4 != 0 {
        new_json.push(b' ');
    }
    // The BIN chunk follows the JSON chunk verbatim.
    let bin_chunk_start = 20 + json_len;
    let total = 12 + 8 + new_json.len() + (good.len() - bin_chunk_start);
    let mut planted: Vec<u8> = Vec::new();
    planted.extend_from_slice(b"glTF");
    planted.extend_from_slice(&2u32.to_le_bytes());
    planted.extend_from_slice(&(total as u32).to_le_bytes());
    planted.extend_from_slice(&(new_json.len() as u32).to_le_bytes());
    planted.extend_from_slice(b"JSON");
    planted.extend_from_slice(&new_json);
    planted.extend_from_slice(&good[bin_chunk_start..]);
    assert_eq!(planted.len(), total);
    let res = read_glb(&planted);
    assert!(res.is_err(), "out-of-range accessor offset must be refused");
    println!("out-of-range offset refused: {}", res.unwrap_err());
}
