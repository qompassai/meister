//! T4 viewer gates (PART-A-PLAN §5 T4 + the tranche contract):
//! PNG structure, twin-run determinism, analytic silhouette,
//! change control, cross-surface agreement, and the planted-error
//! controls (mutant normal, mutant fov) required by the verifier
//! clause.

use sdf_core::eval::{eval, normal};
use sdf_core::glb::material_colour;
use sdf_core::mesh::{mesh, MeshParams};
use sdf_core::png::write_png_rgb;
use sdf_core::render::{render_field, render_mesh, Camera, Frame};
use sdf_core::sha256::sha256_hex;
use sdf_core::{Node, Vec3};

// ---------- helpers ----------

fn sphere_cam() -> Camera {
    Camera::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.0, 0.0, 0.0))
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Parse a PNG produced by `write_png_rgb`, verifying the signature
/// and every chunk CRC, and inflate the IDAT zlib stream by parsing
/// its stored DEFLATE blocks manually. Returns (width, height, raw).
fn parse_png(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
    assert_eq!(
        &bytes[0..8],
        &[137, 80, 78, 71, 13, 10, 26, 10],
        "PNG signature"
    );
    let mut off = 8usize;
    let (mut w, mut h) = (0usize, 0usize);
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_iend = false;
    while off < bytes.len() {
        let len = u32::from_be_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
            as usize;
        let kind = &bytes[off + 4..off + 8];
        let data = &bytes[off + 8..off + 8 + len];
        let stored_crc = u32::from_be_bytes([
            bytes[off + 8 + len],
            bytes[off + 9 + len],
            bytes[off + 10 + len],
            bytes[off + 11 + len],
        ]);
        let mut crc_input = kind.to_vec();
        crc_input.extend_from_slice(data);
        assert_eq!(crc32(&crc_input), stored_crc, "CRC of chunk {:?}", kind);
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
                h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
                assert_eq!(data[8], 8, "bit depth");
                assert_eq!(data[9], 2, "colour type RGB");
                assert_eq!(data[12], 0, "no interlace");
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => saw_iend = true,
            other => panic!("unexpected chunk {:?}", other),
        }
        off += 12 + len;
    }
    assert!(saw_iend, "IEND present");
    assert_eq!(off, bytes.len(), "chunks tile the file exactly");

    // Inflate: zlib header, stored blocks, Adler-32 trailer.
    assert_eq!((idat[0] as u32 * 256 + idat[1] as u32) % 31, 0, "zlib FCHECK");
    let mut pos = 2usize;
    let mut raw: Vec<u8> = Vec::new();
    loop {
        let header = idat[pos];
        pos += 1;
        let bfinal = header & 1;
        let btype = (header >> 1) & 3;
        assert_eq!(btype, 0, "stored block");
        let len = u16::from_le_bytes([idat[pos], idat[pos + 1]]) as usize;
        let nlen = u16::from_le_bytes([idat[pos + 2], idat[pos + 3]]);
        assert_eq!(nlen, !(len as u16), "NLEN is ones' complement of LEN");
        pos += 4;
        raw.extend_from_slice(&idat[pos..pos + len]);
        pos += len;
        if bfinal == 1 {
            break;
        }
    }
    let stored_adler = u32::from_be_bytes([idat[pos], idat[pos + 1], idat[pos + 2], idat[pos + 3]]);
    assert_eq!(adler32(&raw), stored_adler, "Adler-32 of inflated data");
    (w, h, raw)
}

/// Analytic disc area (in pixels) of the unit sphere seen from
/// (0, 0, 4) with vertical fov 40° on a `width`×`height` image.
/// Angular radius asin(1/4); NDC radius tan(asin(1/4))/tan(fov/2)
/// vertically, and the same divided by the aspect horizontally —
/// with square pixels both give the same pixel radius.
fn analytic_sphere_disc(width: usize, height: usize) -> f64 {
    let tan_ang = (1.0f64 / 4.0).asin().tan();
    let tan_half = (40.0f64 * std::f64::consts::PI / 360.0).tan();
    let aspect = width as f64 / height as f64;
    let r_ndc_y = tan_ang / tan_half;
    let r_ndc_x = tan_ang / (tan_half * aspect);
    let r_pix_x = r_ndc_x * width as f64 / 2.0;
    let r_pix_y = r_ndc_y * height as f64 / 2.0;
    std::f64::consts::PI * r_pix_x * r_pix_y
}

// ---------- gate 1: PNG structure ----------

#[test]
fn gate1_png_structure() {
    let node = Node::sphere(1.0, 1);
    let frame = render_field(&node, &sphere_cam(), 96, 72);
    let png = write_png_rgb(frame.width, frame.height, &frame.rgb);
    let (w, h, raw) = parse_png(&png);
    assert_eq!((w, h), (96, 72), "IHDR dimensions");
    assert_eq!(raw.len(), 72 * (1 + 3 * 96), "inflated scanline bytes");
    for y in 0..72 {
        assert_eq!(raw[y * (1 + 3 * 96)], 0, "filter byte 0 on row {}", y);
    }
}

// ---------- gate 2: twin-run byte identity ----------

#[test]
fn gate2_twin_run_byte_identical() {
    let node = Node::sphere(1.0, 1);
    let a = render_field(&node, &sphere_cam(), 96, 72);
    let b = render_field(&node, &sphere_cam(), 96, 72);
    let png_a = write_png_rgb(a.width, a.height, &a.rgb);
    let png_b = write_png_rgb(b.width, b.height, &b.rgb);
    assert_eq!(png_a, png_b, "twin-run PNG bytes identical");
    assert_eq!(sha256_hex(&png_a), sha256_hex(&png_b), "twin-run SHA-256");
}

// ---------- gate 3: silhouette vs analytic ----------

#[test]
fn gate3_silhouette_vs_analytic() {
    let node = Node::sphere(1.0, 1);
    let frame = render_field(&node, &sphere_cam(), 96, 72);
    let hits = frame.hit_count() as f64;
    let analytic = analytic_sphere_disc(96, 72);
    let rel = (hits - analytic).abs() / analytic;
    assert!(
        rel <= 0.12,
        "hit count {} vs analytic {:.1} (rel err {:.3} > 12%)",
        hits, analytic, rel
    );
    // Hit centroid within 2.5 px of the image centre (47.5, 35.5).
    let (mut sx, mut sy, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for py in 0..72 {
        for px in 0..96 {
            if frame.hit[py * 96 + px] {
                sx += px as f64;
                sy += py as f64;
                n += 1.0;
            }
        }
    }
    let (cx, cy) = (sx / n, sy / n);
    assert!(
        (cx - 47.5).abs() <= 2.5 && (cy - 35.5).abs() <= 2.5,
        "centroid ({:.2}, {:.2}) vs centre (47.5, 35.5)",
        cx, cy
    );
}

// ---------- gate 4: change control ----------

#[test]
fn gate4_change_control() {
    let small = render_field(&Node::sphere(1.0, 1), &sphere_cam(), 96, 72);
    let big = render_field(&Node::sphere(1.25, 1), &sphere_cam(), 96, 72);
    let png_small = write_png_rgb(small.width, small.height, &small.rgb);
    let png_big = write_png_rgb(big.width, big.height, &big.rgb);
    assert_ne!(png_small, png_big, "r=1.25 render must differ in bytes");
    assert!(
        big.hit_count() > small.hit_count(),
        "hit count must strictly increase: {} -> {}",
        small.hit_count(),
        big.hit_count()
    );
}

// ---------- gate 5: cross-surface agreement ----------

#[test]
fn gate5_cross_surface_agreement() {
    let node = Node::sphere(1.0, 1);
    let field = render_field(&node, &sphere_cam(), 96, 72);
    let params = MeshParams::default_for(
        Vec3::new(-1.5, -1.5, -1.5),
        Vec3::new(1.5, 1.5, 1.5),
        48,
    );
    let m = mesh(&node, &params);
    let raster = render_mesh(&m, &sphere_cam(), 96, 72);
    let rel = (raster.hit_count() as f64 - field.hit_count() as f64).abs()
        / field.hit_count() as f64;
    assert!(
        rel <= 0.15,
        "mesh hits {} vs field hits {} (rel diff {:.3} > 15%)",
        raster.hit_count(),
        field.hit_count(),
        rel
    );
    // Mesh render is deterministic too.
    let raster2 = render_mesh(&m, &sphere_cam(), 96, 72);
    let png_a = write_png_rgb(raster.width, raster.height, &raster.rgb);
    let png_b = write_png_rgb(raster2.width, raster2.height, &raster2.rgb);
    assert_eq!(png_a, png_b, "mesh twin-run PNG bytes identical");
}

// ---------- gate 6: planted-error controls ----------

/// Mutant renderer: identical sphere-tracing path to `render_field`
/// except the shading normal is NEGATED (lighting inverted). If the
/// real render did not actually depend on the field's normals, this
/// mutant would produce the same bytes and the control would fail.
fn render_field_neg_normal(node: &Node, cam: &Camera, width: usize, height: usize) -> Vec<u8> {
    let forward = cam.target.sub(cam.eye).normalize();
    let right = forward.cross(cam.up).normalize();
    let true_up = right.cross(forward);
    let tan_half = (cam.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = width as f64 / height as f64;
    let light = Vec3::new(0.5, 0.8, 0.6).normalize();
    let mut rgb = vec![0u8; width * height * 3];
    for py in 0..height {
        let bt = py as f64 / (height - 1) as f64;
        let bg = (
            0.07 + (0.16 - 0.07) * bt,
            0.08 + (0.17 - 0.08) * bt,
            0.11 + (0.20 - 0.11) * bt,
        );
        for px in 0..width {
            let x = (2.0 * (px as f64 + 0.5) / width as f64 - 1.0) * tan_half * aspect;
            let y = (1.0 - 2.0 * (py as f64 + 0.5) / height as f64) * tan_half;
            let dir = forward
                .add(right.scale(x))
                .add(true_up.scale(y))
                .normalize();
            let mut colour = bg;
            let mut t = 0.0f64;
            for _ in 0..512 {
                let p = cam.eye.add(dir.scale(t));
                let (d, mat) = eval(node, p);
                if d < 1e-4 * t.max(1.0) {
                    // MUTATION: negated normal.
                    let n = normal(node, p).neg();
                    let (r, g, b) = material_colour(mat);
                    let f = 0.28 + 0.72 * n.dot(light).max(0.0);
                    colour = (r * f, g * f, b * f);
                    break;
                }
                t += d;
                if t > 100.0 {
                    break;
                }
            }
            let i = (py * width + px) * 3;
            for (j, v) in [colour.0, colour.1, colour.2].iter().enumerate() {
                rgb[i + j] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    rgb
}

#[test]
fn gate6_planted_error_controls() {
    // Non-trivial spec: a box with a sphere boss, two materials.
    let spec = Node::union(
        Node::box3(Vec3::new(0.8, 0.6, 0.5), 1),
        Node::translate(
            Vec3::new(0.7, 0.5, 0.0),
            Node::sphere(0.4, 2),
        ),
    );
    let cam = Camera::look_at(Vec3::new(2.6, 1.9, 2.6), Vec3::new(0.0, 0.0, 0.0));
    let real: Frame = render_field(&spec, &cam, 96, 72);
    let real_png = write_png_rgb(real.width, real.height, &real.rgb);
    let mutant_rgb = render_field_neg_normal(&spec, &cam, 96, 72);
    let mutant_png = write_png_rgb(96, 72, &mutant_rgb);
    assert_ne!(
        real_png, mutant_png,
        "TRIPPED check: negated-normal mutant must change the output bytes"
    );

    // Mutant camera: fov doubled must push the silhouette hit count
    // outside the gate-3 band around the analytic disc.
    let node = Node::sphere(1.0, 1);
    let mut wide = sphere_cam();
    wide.fov_y_deg = 80.0;
    let wide_frame = render_field(&node, &wide, 96, 72);
    let analytic = analytic_sphere_disc(96, 72);
    let rel = (wide_frame.hit_count() as f64 - analytic).abs() / analytic;
    assert!(
        rel > 0.12,
        "TRIPPED check: fov-doubled mutant hits {} vs analytic {:.1} \
         (rel err {:.3}) must exceed the 12% gate-3 band",
        wide_frame.hit_count(),
        analytic,
        rel
    );
}
