//! avatar-transfer-core — clean-room avatar-to-avatar transfer.
//!
//! Estate-original implementation of the mechanism recovered in the
//! Dayzuke Avatar Data Transfer decompile census, written from the
//! estate restatement of that specification (SPEC.md in the programme
//! record `~/workspace/dayzuke-dat-adapt-20261219/`). No vendor code,
//! and none of the vendor's trial/licensing machinery, is reproduced.
//!
//! The pipeline: hierarchy matching by path with a unique-name
//! fallback, structural reconciliation (extra-node removal with rig
//! protection, missing-node creation), transform / active-state /
//! component transfer with target-binding preservation, renderer and
//! blendshape transfer by name, reference remapping into the target
//! hierarchy, animation controller/clip cloning with binding-path
//! remapping, and a humanoid rig autofix driven by the recovered
//! 100/50/1 name-scoring ladder.

pub mod document;
pub mod humanoid;
pub mod matching;
pub mod model;
pub mod transfer;

pub use document::{DocumentError, run_transfer_document};

pub use humanoid::{
    AutofixResult, HumanEntry, ScaleDiagnosis, armature_scale_diagnosis, build_valid_human_mapping,
    find_armature, mapping_score, normalize_bone_name,
};
pub use matching::{Matches, build_matches};
pub use model::{
    Assets, Avatar, Binding, Clip, CompKind, Component, Controller, FieldValue, Layer, Mesh,
    MeshOrigin, Motion, Node, Ref, State, StateMachine,
};
pub use transfer::{Options, TransferReport, transfer};
