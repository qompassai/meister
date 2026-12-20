//! sdf-core: an exact analytic SDF kernel — spec tree, canonical JSON,
//! freeze hash, and evaluation. Zero external dependencies (std only).

pub mod census;
pub mod eval;
pub mod mcsg;
pub mod glb;
pub mod json;
pub mod mesh;
pub mod png;
pub mod render;
pub mod sha256;
pub mod spec;
pub mod vec3;

pub use eval::{eval, gradient, normal};
pub use mcsg::{map_document, parse_document, MapOutcome, McsgDoc, McsgStroke};
pub use mesh::{mesh, Mesh, MeshParams};
pub use spec::{Axis, Node};
pub use vec3::Vec3;
