//! Naive surface nets mesher (PART-A-PLAN §2): one vertex per
//! sign-changing cell (mean of the cell's edge crossings, refined by a
//! fixed number of gradient Newton steps), one quad per sign-changing
//! grid edge shared by four cells. Welded and 2-manifold by
//! construction on a closed grid whose surface lies strictly inside
//! the bounds.
//!
//! Sign rule: a grid corner is *inside* iff its distance is strictly
//! negative (`d < 0.0`); `d == 0.0` counts as outside.
//!
//! UVs are a deterministic world-space box projection (plan §3): the
//! two non-dominant axes of the vertex normal, scaled by `uv_scale`.
//!
//! The output is a pure function of (spec, params): vertices are
//! assigned in fixed lexicographic cell order (x fastest) and faces
//! are emitted in fixed edge order (axis x, then y, then z; grid
//! indices ascending), with no hashing or unordered iteration.

use crate::eval::{eval, gradient, normal};
use crate::spec::Node;
use crate::vec3::Vec3;

#[derive(Clone, Debug, PartialEq)]
pub struct MeshParams {
    /// Grid bounds; the surface must be strictly inside them.
    pub min: Vec3,
    pub max: Vec3,
    /// Cell counts per axis.
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    /// World units per UV tile.
    pub uv_scale: f64,
    /// Vertex projection (Newton) steps; 3 by default.
    pub newton_steps: usize,
}

impl MeshParams {
    /// Isotropic defaults for the given bounds and per-axis cell count:
    /// `uv_scale = 1.0`, `newton_steps = 3`.
    pub fn default_for(min: Vec3, max: Vec3, n: usize) -> MeshParams {
        MeshParams {
            min,
            max,
            nx: n,
            ny: n,
            nz: n,
            uv_scale: 1.0,
            newton_steps: 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    /// Gradient normals at the vertices.
    pub normals: Vec<Vec3>,
    /// Box-projection UVs.
    pub uvs: Vec<(f64, f64)>,
    /// Material id per vertex (eval at the vertex).
    pub mats: Vec<u32>,
    /// Triangle indices, outward winding.
    pub indices: Vec<u32>,
}

/// Box projection: project `p` onto the plane of the normal's dominant
/// axis, scaled by `uv_scale`.
fn box_uv(p: Vec3, n: Vec3, uv_scale: f64) -> (f64, f64) {
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if ax >= ay && ax >= az {
        (p.z * uv_scale, p.y * uv_scale)
    } else if ay >= az {
        (p.x * uv_scale, p.z * uv_scale)
    } else {
        (p.x * uv_scale, p.y * uv_scale)
    }
}

/// Mesh the zero level set of `node` over the grid in `params`.
pub fn mesh(node: &Node, params: &MeshParams) -> Mesh {
    let (nx, ny, nz) = (params.nx, params.ny, params.nz);
    let (gx, gy, gz) = (nx + 1, ny + 1, nz + 1);
    let cell = Vec3::new(
        (params.max.x - params.min.x) / nx as f64,
        (params.max.y - params.min.y) / ny as f64,
        (params.max.z - params.min.z) / nz as f64,
    );
    let corner_pos = |i: usize, j: usize, k: usize| -> Vec3 {
        Vec3::new(
            params.min.x + cell.x * i as f64,
            params.min.y + cell.y * j as f64,
            params.min.z + cell.z * k as f64,
        )
    };
    let gidx = |i: usize, j: usize, k: usize| i + gx * (j + gy * k);

    // Sample the field at every grid corner, in fixed index order.
    let mut dist = vec![0.0f64; gx * gy * gz];
    for k in 0..gz {
        for j in 0..gy {
            for i in 0..gx {
                dist[gidx(i, j, k)] = eval(node, corner_pos(i, j, k)).0;
            }
        }
    }
    let inside = |d: f64| d < 0.0;

    // The 12 edges of a cell as pairs of corner offsets.
    const EDGES: [((usize, usize, usize), (usize, usize, usize)); 12] = [
        ((0, 0, 0), (1, 0, 0)),
        ((0, 1, 0), (1, 1, 0)),
        ((0, 0, 1), (1, 0, 1)),
        ((0, 1, 1), (1, 1, 1)),
        ((0, 0, 0), (0, 1, 0)),
        ((1, 0, 0), (1, 1, 0)),
        ((0, 0, 1), (0, 1, 1)),
        ((1, 0, 1), (1, 1, 1)),
        ((0, 0, 0), (0, 0, 1)),
        ((1, 0, 0), (1, 0, 1)),
        ((0, 1, 0), (0, 1, 1)),
        ((1, 1, 0), (1, 1, 1)),
    ];

    let cidx = |i: usize, j: usize, k: usize| i + nx * (j + ny * k);
    // Vertex index per cell, u32::MAX = no vertex.
    let mut cell_vertex = vec![u32::MAX; nx * ny * nz];
    let mut out = Mesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        mats: Vec::new(),
        indices: Vec::new(),
    };

    // One vertex per mixed-sign cell, in lexicographic cell order
    // (x fastest, matching cidx).
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let mut sum = Vec3::zero();
                let mut count = 0usize;
                for &(a, b) in EDGES.iter() {
                    let pa = corner_pos(i + a.0, j + a.1, k + a.2);
                    let pb = corner_pos(i + b.0, j + b.1, k + b.2);
                    let da = dist[gidx(i + a.0, j + a.1, k + a.2)];
                    let db = dist[gidx(i + b.0, j + b.1, k + b.2)];
                    if inside(da) != inside(db) {
                        // Linear-interpolation crossing.
                        let t = da / (da - db);
                        sum = sum.add(pa.add(pb.sub(pa).scale(t)));
                        count += 1;
                    }
                }
                if count == 0 {
                    continue;
                }
                let mut p = sum.scale(1.0 / count as f64);
                // Newton projection toward the surface along the
                // gradient: p <- p - n_hat * d(p). A (near-)zero
                // gradient skips the step.
                for _ in 0..params.newton_steps {
                    let g = gradient(node, p);
                    let len = g.length();
                    if len < 1e-12 {
                        break;
                    }
                    let (d, _) = eval(node, p);
                    p = p.sub(g.scale(d / len));
                }
                let n = normal(node, p);
                let (_, mat) = eval(node, p);
                cell_vertex[cidx(i, j, k)] = out.positions.len() as u32;
                out.positions.push(p);
                out.normals.push(n);
                out.uvs.push(box_uv(p, n, params.uv_scale));
                out.mats.push(mat);
            }
        }
    }

    // Faces: for every grid edge whose endpoint signs differ, the four
    // cells sharing it form a quad (emitted only when all four cells
    // exist and have vertices, i.e. for interior edges).
    //
    // Winding derivation. For each axis a base cyclic order of the
    // four neighbouring cells (listed by their perpendicular offsets)
    // gives, via the cell-centre approximation, a triangle normal
    // along a known axis direction:
    //   x-edge, cells (dj,dk) = (-,-),(+,-),(+,+),(-,+):
    //     (v1-v0) x (v2-v0) ~ (+y) x (+y+z) = +x.
    //   y-edge, cells (di,dk) = (-,-),(+,-),(+,+),(-,+):
    //     (+x) x (+x+z) = -y.
    //   z-edge, cells (di,dj) = (-,-),(+,-),(+,+),(-,+):
    //     (+x) x (+x+y) = +z.
    // So the base order's normal is +axis for x and z, -axis for y.
    // The quad must face outward, i.e. along the edge's inside ->
    // outside direction: when that direction agrees with the base
    // normal's axis direction we keep the base order, otherwise we
    // reverse it (keeping the first cell fixed). The signed-volume
    // gate in the test battery proves this orientation.
    let mut emit_quad = |cells: [u32; 4], keep_order: bool, indices: &mut Vec<u32>| {
        if cells.iter().any(|&v| v == u32::MAX) {
            return;
        }
        let q = if keep_order {
            cells
        } else {
            [cells[0], cells[3], cells[2], cells[1]]
        };
        indices.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
    };
    let cell_vert = |i: isize, j: isize, k: isize| -> u32 {
        if i < 0 || j < 0 || k < 0 || i >= nx as isize || j >= ny as isize || k >= nz as isize {
            u32::MAX
        } else {
            cell_vertex[cidx(i as usize, j as usize, k as usize)]
        }
    };

    // x-edges: from (i,j,k) to (i+1,j,k); base normal +x.
    for k in 0..gz {
        for j in 0..gy {
            for i in 0..nx {
                let da = dist[gidx(i, j, k)];
                let db = dist[gidx(i + 1, j, k)];
                if inside(da) == inside(db) {
                    continue;
                }
                let (j, k) = (j as isize, k as isize);
                let cells = [
                    cell_vert(i as isize, j - 1, k - 1),
                    cell_vert(i as isize, j, k - 1),
                    cell_vert(i as isize, j, k),
                    cell_vert(i as isize, j - 1, k),
                ];
                // inside -> outside along +x iff the lower endpoint is inside.
                emit_quad(cells, inside(da), &mut out.indices);
            }
        }
    }
    // y-edges: from (i,j,k) to (i,j+1,k); base normal -y, so the base
    // order is kept iff inside -> outside runs along -y.
    for k in 0..gz {
        for j in 0..ny {
            for i in 0..gx {
                let da = dist[gidx(i, j, k)];
                let db = dist[gidx(i, j + 1, k)];
                if inside(da) == inside(db) {
                    continue;
                }
                let (i, k) = (i as isize, k as isize);
                let cells = [
                    cell_vert(i - 1, j as isize, k - 1),
                    cell_vert(i, j as isize, k - 1),
                    cell_vert(i, j as isize, k),
                    cell_vert(i - 1, j as isize, k),
                ];
                emit_quad(cells, !inside(da), &mut out.indices);
            }
        }
    }
    // z-edges: from (i,j,k) to (i,j,k+1); base normal +z.
    for k in 0..nz {
        for j in 0..gy {
            for i in 0..gx {
                let da = dist[gidx(i, j, k)];
                let db = dist[gidx(i, j, k + 1)];
                if inside(da) == inside(db) {
                    continue;
                }
                let (i, j) = (i as isize, j as isize);
                let cells = [
                    cell_vert(i - 1, j - 1, k as isize),
                    cell_vert(i, j - 1, k as isize),
                    cell_vert(i, j, k as isize),
                    cell_vert(i - 1, j, k as isize),
                ];
                emit_quad(cells, inside(da), &mut out.indices);
            }
        }
    }

    out
}
