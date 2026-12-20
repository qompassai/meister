//! Canonical form and hashing (SPEC §2).
//!
//! The canonical form of a document is the document minus its
//! top-level `freeze` block, serialised with sorted object keys and
//! compact separators. `serde_json` without the `preserve_order`
//! feature stores objects in a `BTreeMap`, so serialisation already
//! yields sorted keys; floats serialise in shortest-round-trip
//! decimal form (the serde_json/Ryu rule stated in SPEC §2).

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The document with its top-level `freeze` block removed.
pub fn canonical_value(doc: &Value) -> Value {
    let mut clone = doc.clone();
    if let Some(obj) = clone.as_object_mut() {
        obj.remove("freeze");
    }
    clone
}

/// Canonical bytes: sorted keys, compact separators, no whitespace.
pub fn canonical_bytes(doc: &Value) -> Vec<u8> {
    serde_json::to_vec(&canonical_value(doc)).expect("serialising a Value cannot fail")
}

/// SHA-256 of the canonical bytes of `doc`.
pub fn canonical_hash(doc: &Value) -> String {
    sha256_hex(&canonical_bytes(doc))
}

/// Serialise the full document (including any `freeze` block) in
/// canonical key order with compact separators.
pub fn serialize_canonical(doc: &Value) -> String {
    serde_json::to_string(doc).expect("serialising a Value cannot fail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_are_sorted_and_freeze_is_stripped() {
        let doc = json!({"b": 1, "a": 2, "freeze": {"hash": "x"}});
        assert_eq!(canonical_bytes(&doc), br#"{"a":2,"b":1}"#.to_vec());
    }

    #[test]
    fn hash_is_stable_and_ignores_the_freeze_block() {
        let a = json!({"format": "cinematic-shot/1", "n": 1.5});
        let mut b = a.clone();
        b["freeze"] = json!({"hash": "0".repeat(64), "tool": "t", "version": "0"});
        assert_eq!(canonical_hash(&a), canonical_hash(&b));
        assert_eq!(canonical_hash(&a).len(), 64);
    }

    #[test]
    fn floats_use_shortest_round_trip_form() {
        let doc = json!({"x": 0.1, "y": 2.0});
        assert_eq!(canonical_bytes(&doc), br#"{"x":0.1,"y":2.0}"#.to_vec());
    }
}
