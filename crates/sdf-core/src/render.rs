//! Viewer surface (PART-A-PLAN §4): a software sphere-tracer that
//! renders the evaluated field directly, plus a shaded rasterizer
//! for the meshed output. No GPU, no window system — a still the
//! Owner can judge on a phone is the viewer's job at this stage.
//!
//! Both renderers share one camera model, one light, one palette
//! and one background, so the two surfaces are directly comparable:
//!
//! - Light: a fixed directional light from the direction
//!   `normalize(vec3(0.5, 0.8, 0.6))` in world space (the direction
//!   *toward* the light). Shading of a surface point with unit
//!   normal `n` and palette colour `c` is
//!   `c * (0.28 + 0.72 * max(0, n · l))`.
//! - Palette: the material→colour rule of `glb::material_colour`.
//! - Background: a vertical gradient from (0.07, 0.08, 0.11) at the
//!   top row to (0.16, 0.17, 0.20) at the bottom row, interpolated
//!   by pixel row.
//!
//! Both outputs are pure functions of their inputs: every constant
//! is fixed and iteration order is fixed.

use crate::eval::{eval, normal};
use crate::glb::material_colour;
use crate::mesh::Mesh;
use crate::spec::Node;
use crate::vec3::Vec3;

/// Direction toward the fixed directional light, normalized.
fn light_dir() -> Vec3 {
    Vec3::new(0.5, 0.8, 0.6).normalize()
}

/// Pinhole camera: `fov_y_deg` is the full vertical field of view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_deg: f64,
}

impl Camera {
    /// Camera at `eye` looking at `target`, up = +Y, fov_y = 40°.
    pub fn look_at(eye: Vec3, target: Vec3) -> Camera {
        Camera {
            eye,
            target,
            up: Vec3::new(0.0, 1.0, 0.0),
            fov_y_deg: 40.0,
        }
    }
}

/// One rendered image: row-major RGB bytes plus the per-pixel hit
/// mask (true where the ray / rasterizer covered the surface).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub hit: Vec<bool>,
}

impl Frame {
    pub fn hit_count(&self) -> usize {
        self.hit.iter().filter(|&&h| h).count()
    }
}

/// Camera basis: (forward, right, true_up), all unit vectors.
fn basis(cam: &Camera) -> (Vec3, Vec3, Vec3) {
    let forward = cam.target.sub(cam.eye).normalize();
    let right = forward.cross(cam.up).normalize();
    let true_up = right.cross(forward);
    (forward, right, true_up)
}

/// Ray direction through the centre of pixel (px, py).
fn ray_dir(cam: &Camera, px: usize, py: usize, width: usize, height: usize) -> Vec3 {
    let (forward, right, true_up) = basis(cam);
    let tan_half = (cam.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = width as f64 / height as f64;
    let x = (2.0 * (px as f64 + 0.5) / width as f64 - 1.0) * tan_half * aspect;
    let y = (1.0 - 2.0 * (py as f64 + 0.5) / height as f64) * tan_half;
    forward
        .add(right.scale(x))
        .add(true_up.scale(y))
        .normalize()
}

/// Background colour (linear RGB in [0, 1]) for pixel row `py`.
fn background(py: usize, height: usize) -> (f64, f64, f64) {
    let t = if height > 1 {
        py as f64 / (height - 1) as f64
    } else {
        0.0
    };
    let top = (0.07, 0.08, 0.11);
    let bottom = (0.16, 0.17, 0.20);
    (
        top.0 + (bottom.0 - top.0) * t,
        top.1 + (bottom.1 - top.1) * t,
        top.2 + (bottom.2 - top.2) * t,
    )
}

fn to_byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Shade a surface point: palette colour times the fixed
/// ambient + diffuse factor for unit normal `n`.
fn shade(mat: u32, n: Vec3) -> (f64, f64, f64) {
    let (r, g, b) = material_colour(mat);
    let diff = n.dot(light_dir()).max(0.0);
    let f = 0.28 + 0.72 * diff;
    (r * f, g * f, b * f)
}

fn set_pixel(frame: &mut Frame, px: usize, py: usize, colour: (f64, f64, f64)) {
    let i = (py * frame.width + px) * 3;
    frame.rgb[i] = to_byte(colour.0);
    frame.rgb[i + 1] = to_byte(colour.1);
    frame.rgb[i + 2] = to_byte(colour.2);
}

fn blank_frame(width: usize, height: usize) -> Frame {
    let mut frame = Frame {
        width,
        height,
        rgb: vec![0u8; width * height * 3],
        hit: vec![false; width * height],
    };
    for py in 0..height {
        let bg = background(py, height);
        for px in 0..width {
            set_pixel(&mut frame, px, py, bg);
        }
    }
    frame
}

/// Render the SDF field directly by sphere tracing one ray per
/// pixel: step = the field's distance, hit when the distance falls
/// below `1e-4 * max(1, t)`, miss when `t` exceeds 100 or 512 steps
/// are exhausted. On a hit the point is shaded with the field's
/// gradient normal and the material from `eval`.
pub fn render_field(node: &Node, cam: &Camera, width: usize, height: usize) -> Frame {
    let mut frame = blank_frame(width, height);
    for py in 0..height {
        for px in 0..width {
            let dir = ray_dir(cam, px, py, width, height);
            let mut t = 0.0f64;
            let mut hit = None;
            for _ in 0..512 {
                let p = cam.eye.add(dir.scale(t));
                let (d, mat) = eval(node, p);
                if d < 1e-4 * t.max(1.0) {
                    hit = Some((p, mat));
                    break;
                }
                t += d;
                if t > 100.0 {
                    break;
                }
            }
            if let Some((p, mat)) = hit {
                let n = normal(node, p);
                set_pixel(&mut frame, px, py, shade(mat, n));
                frame.hit[py * width + px] = true;
            }
        }
    }
    frame
}

/// Render a mesh by rasterization: triangles in index order,
/// barycentric coverage at pixel centres, an f64 z-buffer in which
/// a fragment wins only if strictly closer (first triangle wins
/// ties). Shading is Gouraud: the vertex normals are interpolated
/// (perspective-correct) and normalized; the material is the
/// nearest vertex's (largest barycentric weight). Triangles with
/// any vertex on or behind the camera plane are skipped.
pub fn render_mesh(mesh: &Mesh, cam: &Camera, width: usize, height: usize) -> Frame {
    let mut frame = blank_frame(width, height);
    let mut zbuf = vec![f64::INFINITY; width * height];
    let (forward, right, true_up) = basis(cam);
    let tan_half = (cam.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = width as f64 / height as f64;

    // Project every vertex to screen space (pixel-centre coords)
    // plus its camera-space depth (distance along `forward`).
    let n = mesh.positions.len();
    let mut screen = vec![(0.0f64, 0.0f64); n];
    let mut depth = vec![0.0f64; n];
    for (i, p) in mesh.positions.iter().enumerate() {
        let rel = p.sub(cam.eye);
        let cx = rel.dot(right);
        let cy = rel.dot(true_up);
        let cz = rel.dot(forward);
        depth[i] = cz;
        if cz != 0.0 {
            let ndc_x = (cx / cz) / (tan_half * aspect);
            let ndc_y = (cy / cz) / tan_half;
            screen[i] = (
                (ndc_x + 1.0) * 0.5 * width as f64 - 0.5,
                (1.0 - ndc_y) * 0.5 * height as f64 - 0.5,
            );
        }
    }

    for tri in mesh.indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (z0, z1, z2) = (depth[i0], depth[i1], depth[i2]);
        if z0 <= 0.0 || z1 <= 0.0 || z2 <= 0.0 {
            continue;
        }
        let (x0, y0) = screen[i0];
        let (x1, y1) = screen[i1];
        let (x2, y2) = screen[i2];
        let denom = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
        if denom == 0.0 {
            continue;
        }
        let min_x = x0.min(x1).min(x2).floor().max(0.0) as usize;
        let max_x = x0.max(x1).max(x2).ceil().min((width - 1) as f64) as usize;
        let min_y = y0.min(y1).min(y2).floor().max(0.0) as usize;
        let max_y = y0.max(y1).max(y2).ceil().min((height - 1) as f64) as usize;
        if min_x > max_x || min_y > max_y {
            continue;
        }
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let (fx, fy) = (px as f64, py as f64);
                let w0 = ((y1 - y2) * (fx - x2) + (x2 - x1) * (fy - y2)) / denom;
                let w1 = ((y2 - y0) * (fx - x2) + (x0 - x2) * (fy - y2)) / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                // Perspective-correct depth and normal.
                let inv_z = w0 / z0 + w1 / z1 + w2 / z2;
                if inv_z <= 0.0 {
                    continue;
                }
                let z = 1.0 / inv_z;
                let idx = py * width + px;
                if z >= zbuf[idx] {
                    continue;
                }
                let nrm = mesh.normals[i0]
                    .scale(w0 / z0)
                    .add(mesh.normals[i1].scale(w1 / z1))
                    .add(mesh.normals[i2].scale(w2 / z2))
                    .scale(z)
                    .normalize();
                // Nearest vertex = largest barycentric weight.
                let mat = if w0 >= w1 && w0 >= w2 {
                    mesh.mats[i0]
                } else if w1 >= w2 {
                    mesh.mats[i1]
                } else {
                    mesh.mats[i2]
                };
                zbuf[idx] = z;
                set_pixel(&mut frame, px, py, shade(mat, nrm));
                frame.hit[idx] = true;
            }
        }
    }
    frame
}
