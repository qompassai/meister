#![forbid(unsafe_code)]
//! `cinematic-core` — mechanism only (Bloch law, SPEC §0): the
//! `cinematic-shot/1` document format, deterministic camera
//! evaluation, freeze/canonical form, and the
//! `cinematic-render-manifest/1` render contract. No scene
//! content, no assets, no rendering of pixels.

pub mod camera;
pub mod canonical;
pub mod error;
pub mod manifest;
pub mod validate;

pub use camera::{CameraState, evaluate, freeze_document};
pub use canonical::{canonical_bytes, canonical_hash, serialize_canonical, sha256_hex};
pub use error::{CineError, CineResult};
pub use manifest::{manifest_document, phone_mp4_contract};
pub use validate::validate;
