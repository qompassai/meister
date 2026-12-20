//! tables-core gates: half validation, half adversarial.
//! The planted controls are the point: a dangling reference and
//! a type violation must each be refused with their named code,
//! and the export must be byte-identical across twin runs.

use serde_json::{Value, json};

fn trial_doc() -> Value {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/trial-tables.json"
    ))
    .expect("trial example present");
    serde_json::from_str(&text).expect("trial example parses")
}

fn codes(errors: &[tables_core::TableError]) -> Vec<&str> {
    errors.iter().map(|e| e.code).collect()
}

// ---------- validation ----------

#[test]
fn trial_document_validates() {
    let report = tables_core::validate(&trial_doc()).expect("trial document is valid");
    assert_eq!(report.sheets, 2);
    assert_eq!(report.rows, 5);
}

#[test]
fn export_is_byte_identical_across_twin_runs() {
    let doc = trial_doc();
    let a = tables_core::export(&doc).expect("export a");
    let b = tables_core::export(&doc).expect("export b");
    assert_eq!(a, b, "twin-run export must be byte-identical");
    // Key and row order in the source must not matter either:
    // the same document with rows reversed exports identically.
    let mut shuffled = doc.clone();
    shuffled["data"]["items"].as_array_mut().unwrap().reverse();
    shuffled["data"]["enemies"].as_array_mut().unwrap().reverse();
    let c = tables_core::export(&shuffled).expect("export c");
    assert_eq!(a, c, "export is canonical over row order");
}

#[test]
fn consume_resolves_references_one_level() {
    let doc = trial_doc();
    let export_text = tables_core::export(&doc).expect("export");
    let export: Value = serde_json::from_str(&export_text).expect("export parses");
    let row = tables_core::consume(&export, "enemies", "dock_rat").expect("consume");
    assert_eq!(row["drop"]["id"], "brine_apple");
    assert_eq!(row["drop"]["row"]["name"], "Brine Apple");
    assert_eq!(row["bonus_drops"][0]["row"]["name"], "Lantern Oil");
    let err = tables_core::consume(&export, "enemies", "no_such").unwrap_err();
    assert_eq!(err.code, "not_found");
}

// ---------- adversarial: planted controls ----------

#[test]
fn planted_dangling_reference_is_refused() {
    let mut doc = trial_doc();
    doc["data"]["enemies"][0]["drop"] = json!("ghost_item");
    let errors = tables_core::validate(&doc).expect_err("dangling ref must refuse");
    assert!(
        codes(&errors).contains(&"dangling_ref"),
        "codes: {:?}",
        codes(&errors)
    );
}

#[test]
fn planted_type_violation_is_refused() {
    let mut doc = trial_doc();
    doc["data"]["items"][0]["value"] = json!("three");
    let errors = tables_core::validate(&doc).expect_err("type violation must refuse");
    assert!(
        codes(&errors).contains(&"type_mismatch"),
        "codes: {:?}",
        codes(&errors)
    );
    // A float in an int column is also a violation (never coerced).
    let mut doc = trial_doc();
    doc["data"]["items"][0]["value"] = json!(3.5);
    let errors = tables_core::validate(&doc).expect_err("float in int column must refuse");
    assert!(codes(&errors).contains(&"type_mismatch"));
    // And a bool is not an int.
    let mut doc = trial_doc();
    doc["data"]["items"][0]["value"] = json!(true);
    assert!(tables_core::validate(&doc).is_err());
}

#[test]
fn planted_duplicate_id_is_refused() {
    let mut doc = trial_doc();
    doc["data"]["items"][1]["id"] = json!("brine_apple");
    let errors = tables_core::validate(&doc).expect_err("duplicate id must refuse");
    assert!(codes(&errors).contains(&"duplicate_id"));
}

#[test]
fn planted_enum_and_unknown_column_are_refused() {
    let mut doc = trial_doc();
    doc["data"]["items"][0]["rarity"] = json!("legendary");
    let errors = tables_core::validate(&doc).expect_err("enum violation must refuse");
    assert!(codes(&errors).contains(&"enum_value"));

    let mut doc = trial_doc();
    doc["data"]["items"][0]["secret_stat"] = json!(99);
    let errors = tables_core::validate(&doc).expect_err("unknown column must refuse");
    assert!(codes(&errors).contains(&"unknown_column"));
}

#[test]
fn export_of_invalid_document_is_refused() {
    let mut doc = trial_doc();
    doc["data"]["enemies"][1]["bonus_drops"] = json!(["brine_apple", "missing_thing"]);
    assert!(tables_core::export(&doc).is_err());
}

#[test]
fn sha256_matches_fips_vectors() {
    assert_eq!(
        tables_core::sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        tables_core::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // 56-byte vector: exercises the two-block padding edge.
    assert_eq!(
        tables_core::sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}
