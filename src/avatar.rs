//! Avatar-to-avatar transfer (Group 7): the folded
//! `avatar-transfer-core` (crates/avatar-transfer-core, this tree)
//! served as a pure document transform. One JSON transfer document
//! in — `{assets, source, target, options?}` in the core's document
//! format — and the transfer report, the adapted target, and the
//! adapted asset table out.
//!
//! The tool is stateless: it touches no store and writes nothing;
//! the lane gate does not apply (no record is carried). Ardor
//! serves the same capability from its own in-tree copy of the
//! core (engine separation: no cross-org dependency); the shared
//! conformance fixture and expectations run in both trees.

use serde_json::Value;

/// Run one transfer. The error is the core document error's
/// message; dispatch wraps it in the typed `document_invalid`
/// envelope.
pub fn transfer(args: &Value) -> Result<Value, String> {
    avatar_transfer_core::run_transfer_document(args).map_err(|e| e.0)
}
