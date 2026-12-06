//! tables-core — typed static game-data tables (meister-tables/1).
//!
//! Clean-room shape after CastleDB: schema-typed sheets in one
//! diffable JSON document, references between sheets resolved and
//! checked, and a deterministic export a game can consume. No
//! CastleDB code, assets, or file format are used; the document
//! grammar below is estate-authored.
//!
//! A document:
//!
//! ```json
//! {
//!   "format": "meister-tables/1",
//!   "sheets": [
//!     {"name": "items", "columns": [
//!       {"name": "id", "type": "id"},
//!       {"name": "name", "type": "string"},
//!       {"name": "value", "type": "int"}
//!     ]}
//!   ],
//!   "data": {
//!     "items": [{"id": "apple", "name": "Apple", "value": 3}]
//!   }
//! }
//! ```
//!
//! Column types: `id` (exactly one per sheet; the row key),
//! `string`, `int` (JSON integer, never a float or bool), `float`
//! (any JSON number), `bool`, `enum` (with `values`), `ref` (with
//! `sheet`; the value is a row id of that sheet), and `list` (with
//! `of`, a nested type spec for the elements; lists of lists and
//! lists of ids are refused). A column is required unless it
//! carries `"required": false`; a non-required column may be
//! absent or null.
//!
//! Validation is total: every violation in the document is
//! collected and returned, each with a stable typed code — a
//! refused document names all of its problems, never just the
//! first. Nothing is written anywhere by this crate; it is a pure
//! function library plus a thin CLI (see `main.rs`).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value, json};

/// The document format this crate reads.
pub const FORMAT: &str = "meister-tables/1";
/// The format the deterministic exporter emits.
pub const EXPORT_FORMAT: &str = "meister-tables-export/1";

// Bounds (Tiger Style: every loop and collection is bounded).
pub const MAX_SHEETS: usize = 64;
pub const MAX_COLUMNS: usize = 256;
pub const MAX_ROWS: usize = 10_000;
pub const MAX_LIST: usize = 1_024;
pub const MAX_ID_CHARS: usize = 64;
pub const MAX_ENUM_VALUES: usize = 256;

/// One validation violation: a stable code and a located message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableError {
    pub code: &'static str,
    pub message: String,
}

impl TableError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        TableError {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TableError {}

/// Counts from a successful validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport {
    pub sheets: usize,
    pub rows: usize,
}

impl ValidationReport {
    pub fn to_json(&self) -> Value {
        json!({"valid": true, "sheets": self.sheets, "rows": self.rows})
    }
}

/// SHA-256 (FIPS 180-4) of `bytes`, lowercase hex. Self-contained
/// so the crate stays dependency-free beyond serde_json; consumers
/// (the meister store, the CLI) hash export bytes with this one
/// implementation, so a digest means the same thing everywhere.
pub fn sha256_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut msg = bytes.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// A parsed column type.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ColType {
    Id,
    Str,
    Int,
    Float,
    Bool,
    Enum(Vec<String>),
    Ref(String),
    List(Box<ColType>),
}

#[derive(Debug, Clone)]
struct Column {
    name: String,
    ty: ColType,
    required: bool,
}

#[derive(Debug, Clone)]
struct Sheet {
    name: String,
    columns: Vec<Column>,
}

impl Sheet {
    fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }
}

fn valid_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.chars().count() <= MAX_ID_CHARS
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Parse one type spec (a column object, or a list's `of` object).
/// `nested` is true inside a list element spec, where `id` and
/// `list` are refused.
fn parse_type(spec: &Value, nested: bool, errors: &mut Vec<TableError>, ctx: &str) -> Option<ColType> {
    let obj = spec.as_object()?;
    let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "id" if !nested => Some(ColType::Id),
        "string" => Some(ColType::Str),
        "int" => Some(ColType::Int),
        "float" => Some(ColType::Float),
        "bool" => Some(ColType::Bool),
        "enum" => {
            let values: Vec<String> = obj
                .get("values")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if values.is_empty() || values.len() > MAX_ENUM_VALUES {
                errors.push(TableError::new(
                    "schema_error",
                    format!("{ctx}: enum needs 1..={MAX_ENUM_VALUES} string values"),
                ));
                return None;
            }
            let mut seen = BTreeSet::new();
            for v in &values {
                if !seen.insert(v.clone()) {
                    errors.push(TableError::new(
                        "schema_error",
                        format!("{ctx}: duplicate enum value {v}"),
                    ));
                    return None;
                }
            }
            Some(ColType::Enum(values))
        }
        "ref" => {
            let sheet = obj.get("sheet").and_then(Value::as_str).unwrap_or("");
            if !valid_id(sheet) {
                errors.push(TableError::new(
                    "schema_error",
                    format!("{ctx}: ref needs a valid target sheet name"),
                ));
                return None;
            }
            Some(ColType::Ref(sheet.to_string()))
        }
        "list" if !nested => {
            let of = obj.get("of")?;
            let inner = parse_type(of, true, errors, ctx)?;
            Some(ColType::List(Box::new(inner)))
        }
        other => {
            errors.push(TableError::new(
                "schema_error",
                format!("{ctx}: unknown or misplaced column type {other:?}"),
            ));
            None
        }
    }
}

/// Parse and check the schema half of a document. Ref targets are
/// checked against the declared sheet names in a second pass.
fn parse_schema(doc: &Value, errors: &mut Vec<TableError>) -> Vec<Sheet> {
    let mut sheets: Vec<Sheet> = Vec::new();
    let Some(list) = doc.get("sheets").and_then(Value::as_array) else {
        errors.push(TableError::new(
            "schema_error",
            "document needs a \"sheets\" array",
        ));
        return sheets;
    };
    if list.is_empty() || list.len() > MAX_SHEETS {
        errors.push(TableError::new(
            "bound_exceeded",
            format!("sheet count must be 1..={MAX_SHEETS}"),
        ));
    }
    let mut names = BTreeSet::new();
    for sheet_spec in list {
        let name = sheet_spec
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !valid_id(&name) {
            errors.push(TableError::new(
                "schema_error",
                format!("sheet name {name:?} is not a valid id"),
            ));
            continue;
        }
        if !names.insert(name.clone()) {
            errors.push(TableError::new(
                "duplicate_sheet",
                format!("sheet {name} is declared twice"),
            ));
            continue;
        }
        let mut columns: Vec<Column> = Vec::new();
        let mut col_names = BTreeSet::new();
        let mut id_count = 0usize;
        let col_specs = sheet_spec
            .get("columns")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if col_specs.is_empty() || col_specs.len() > MAX_COLUMNS {
            errors.push(TableError::new(
                "bound_exceeded",
                format!("sheet {name}: column count must be 1..={MAX_COLUMNS}"),
            ));
        }
        for col_spec in &col_specs {
            let col_name = col_spec
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !valid_id(&col_name) {
                errors.push(TableError::new(
                    "schema_error",
                    format!("sheet {name}: column name {col_name:?} is not a valid id"),
                ));
                continue;
            }
            if !col_names.insert(col_name.clone()) {
                errors.push(TableError::new(
                    "duplicate_column",
                    format!("sheet {name}: column {col_name} is declared twice"),
                ));
                continue;
            }
            let ctx = format!("sheet {name} column {col_name}");
            let Some(ty) = parse_type(col_spec, false, errors, &ctx) else {
                continue;
            };
            if ty == ColType::Id {
                id_count += 1;
            }
            let required = col_spec
                .get("required")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            columns.push(Column {
                name: col_name,
                ty,
                required,
            });
        }
        if id_count != 1 {
            errors.push(TableError::new(
                "schema_error",
                format!("sheet {name}: exactly one id column is required, found {id_count}"),
            ));
        }
        sheets.push(Sheet { name, columns });
    }
    // Ref targets must name declared sheets.
    let declared: BTreeSet<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
    for sheet in &sheets {
        for col in &sheet.columns {
            let mut check = |ty: &ColType| {
                if let ColType::Ref(target) = ty {
                    if !declared.contains(target.as_str()) {
                        errors.push(TableError::new(
                            "schema_error",
                            format!(
                                "sheet {} column {}: ref target sheet {target} is not declared",
                                sheet.name, col.name
                            ),
                        ));
                    }
                }
            };
            check(&col.ty);
            if let ColType::List(inner) = &col.ty {
                check(inner);
            }
        }
    }
    sheets
}

/// Check one value against a column type. Ref values are checked
/// for shape here and for integrity by the caller (which owns the
/// id sets).
fn check_scalar(
    ty: &ColType,
    value: &Value,
    errors: &mut Vec<TableError>,
    ctx: &str,
) -> Option<String> {
    match ty {
        ColType::Id | ColType::Str => {
            if value.as_str().is_none() {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected a string"),
                ));
            }
            None
        }
        ColType::Int => {
            if !(value.is_i64() || value.is_u64()) {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected an integer"),
                ));
            }
            None
        }
        ColType::Float => {
            if !value.is_number() {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected a number"),
                ));
            }
            None
        }
        ColType::Bool => {
            if !value.is_boolean() {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected a boolean"),
                ));
            }
            None
        }
        ColType::Enum(values) => {
            match value.as_str() {
                Some(v) if values.iter().any(|x| x == v) => {}
                Some(v) => errors.push(TableError::new(
                    "enum_value",
                    format!("{ctx}: {v:?} is not one of the declared enum values"),
                )),
                None => errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected an enum string"),
                )),
            }
            None
        }
        ColType::Ref(target) => match value.as_str() {
            Some(id) => Some(format!("{target}\u{1f}{id}")),
            None => {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: expected a row id string (ref to {target})"),
                ));
                None
            }
        },
        ColType::List(_) => None, // handled by check_value
    }
}

/// Check one cell, recursing into lists. Returns the ref keys
/// (`sheet<US>id`) the cell carries, for the integrity pass.
fn check_value(
    ty: &ColType,
    value: &Value,
    errors: &mut Vec<TableError>,
    ctx: &str,
) -> Vec<String> {
    if let ColType::List(inner) = ty {
        let Some(arr) = value.as_array() else {
            errors.push(TableError::new(
                "type_mismatch",
                format!("{ctx}: expected an array"),
            ));
            return Vec::new();
        };
        if arr.len() > MAX_LIST {
            errors.push(TableError::new(
                "bound_exceeded",
                format!("{ctx}: list exceeds {MAX_LIST} elements"),
            ));
        }
        let mut refs = Vec::new();
        for (i, elem) in arr.iter().enumerate() {
            if let Some(key) = check_scalar(inner, elem, errors, &format!("{ctx}[{i}]")) {
                refs.push(key);
            }
        }
        return refs;
    }
    check_scalar(ty, value, errors, ctx).into_iter().collect()
}

/// Validate a whole document: schema, row types, id uniqueness,
/// and reference integrity. All violations are collected.
pub fn validate(doc: &Value) -> Result<ValidationReport, Vec<TableError>> {
    let mut errors: Vec<TableError> = Vec::new();
    if !doc.is_object() {
        return Err(vec![TableError::new(
            "format_error",
            "a tables document must be a JSON object",
        )]);
    }
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        errors.push(TableError::new(
            "format_error",
            format!("document format must be {FORMAT}"),
        ));
    }
    let sheets = parse_schema(doc, &mut errors);
    let empty = Map::new();
    let data = doc.get("data").and_then(Value::as_object).unwrap_or(&empty);
    if doc.get("data").is_some_and(|d| !d.is_object()) {
        errors.push(TableError::new(
            "schema_error",
            "\"data\" must be an object keyed by sheet name",
        ));
    }
    // Data keys must name declared sheets.
    let declared: BTreeSet<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
    for key in data.keys() {
        if !declared.contains(key.as_str()) {
            errors.push(TableError::new(
                "unknown_sheet",
                format!("data carries rows for undeclared sheet {key}"),
            ));
        }
    }
    // First pass: ids per sheet (needed before refs resolve).
    let mut ids: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut total_rows = 0usize;
    for sheet in &sheets {
        let mut set = BTreeSet::new();
        let rows = data
            .get(&sheet.name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if rows.len() > MAX_ROWS {
            errors.push(TableError::new(
                "bound_exceeded",
                format!("sheet {}: row count exceeds {MAX_ROWS}", sheet.name),
            ));
        }
        total_rows += rows.len();
        for (i, row) in rows.iter().enumerate() {
            let ctx = format!("sheet {} row {i}", sheet.name);
            let Some(obj) = row.as_object() else {
                errors.push(TableError::new(
                    "type_mismatch",
                    format!("{ctx}: a row must be an object"),
                ));
                continue;
            };
            for key in obj.keys() {
                if sheet.column(key).is_none() {
                    errors.push(TableError::new(
                        "unknown_column",
                        format!("{ctx}: column {key} is not declared"),
                    ));
                }
            }
            for col in &sheet.columns {
                if col.ty == ColType::Id {
                    match obj.get(&col.name).and_then(Value::as_str) {
                        Some(id) if valid_id(id) => {
                            if !set.insert(id.to_string()) {
                                errors.push(TableError::new(
                                    "duplicate_id",
                                    format!("sheet {}: duplicate row id {id}", sheet.name),
                                ));
                            }
                        }
                        _ => errors.push(TableError::new(
                            "missing_id",
                            format!("{ctx}: the id column needs a valid id string"),
                        )),
                    }
                }
            }
        }
        ids.insert(sheet.name.clone(), set);
    }
    // Second pass: cell types and reference integrity.
    for sheet in &sheets {
        let rows = data
            .get(&sheet.name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for row in rows.iter() {
            let Some(obj) = row.as_object() else { continue };
            let row_id = sheet
                .columns
                .iter()
                .find(|c| c.ty == ColType::Id)
                .and_then(|c| obj.get(&c.name))
                .and_then(Value::as_str)
                .unwrap_or("?");
            for col in &sheet.columns {
                if col.ty == ColType::Id {
                    continue;
                }
                let ctx = format!("sheet {} row {row_id} column {}", sheet.name, col.name);
                match obj.get(&col.name) {
                    None | Some(Value::Null) => {
                        if col.required {
                            errors.push(TableError::new(
                                "type_mismatch",
                                format!("{ctx}: required column is missing or null"),
                            ));
                        }
                    }
                    Some(value) => {
                        for key in check_value(&col.ty, value, &mut errors, &ctx) {
                            let (target, target_id) =
                                key.split_once('\u{1f}').expect("ref key shape");
                            if !ids
                                .get(target)
                                .is_some_and(|set| set.contains(target_id))
                            {
                                errors.push(TableError::new(
                                    "dangling_ref",
                                    format!(
                                        "{ctx}: references {target} row {target_id}, which does not exist"
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(ValidationReport {
            sheets: sheets.len(),
            rows: total_rows,
        })
    } else {
        Err(errors)
    }
}

/// The canonical export of a valid document: sheets keyed by
/// name, rows sorted by id, every object key sorted (serde_json's
/// default map order), pretty-printed with a trailing newline.
/// Byte-identical for identical documents, always.
pub fn export(doc: &Value) -> Result<String, Vec<TableError>> {
    validate(doc)?;
    let sheets = parse_schema(doc, &mut Vec::new());
    let empty = Map::new();
    let data = doc.get("data").and_then(Value::as_object).unwrap_or(&empty);
    let mut out_sheets = Map::new();
    for sheet in &sheets {
        let id_col = sheet
            .columns
            .iter()
            .find(|c| c.ty == ColType::Id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let mut rows: Vec<Value> = data
            .get(&sheet.name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        rows.sort_by(|a, b| {
            let ka = a.get(&id_col).and_then(Value::as_str).unwrap_or("");
            let kb = b.get(&id_col).and_then(Value::as_str).unwrap_or("");
            ka.cmp(kb)
        });
        let columns: Vec<Value> = doc
            .get("sheets")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|s| s.get("name").and_then(Value::as_str) == Some(sheet.name.as_str()))
            })
            .and_then(|s| s.get("columns"))
            .cloned()
            .map(|c| vec![c])
            .unwrap_or_default();
        let columns = columns.into_iter().next().unwrap_or(Value::Null);
        out_sheets.insert(
            sheet.name.clone(),
            json!({"columns": columns, "rows": rows}),
        );
    }
    let out = json!({"format": EXPORT_FORMAT, "sheets": out_sheets});
    let mut text = serde_json::to_string_pretty(&out).expect("export serialization cannot fail");
    text.push('\n');
    Ok(text)
}

/// Consume one row of an export: the row with every `ref` cell
/// (and every ref element of a list cell) resolved one level —
/// the referenced row is embedded beside the id. This is the
/// consumption contract a game-side loader builds on.
pub fn consume(export_doc: &Value, sheet: &str, id: &str) -> Result<Value, TableError> {
    if export_doc.get("format").and_then(Value::as_str) != Some(EXPORT_FORMAT) {
        return Err(TableError::new(
            "format_error",
            format!("consume needs a {EXPORT_FORMAT} document"),
        ));
    }
    let sheets = export_doc
        .get("sheets")
        .and_then(Value::as_object)
        .ok_or_else(|| TableError::new("format_error", "export carries no sheets"))?;
    let find_row = |sheet_name: &str, row_id: &str| -> Option<Value> {
        sheets
            .get(sheet_name)?
            .get("rows")?
            .as_array()?
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(row_id))
            .cloned()
    };
    let row = find_row(sheet, id).ok_or_else(|| {
        TableError::new("not_found", format!("no row {id} in sheet {sheet}"))
    })?;
    let columns: Vec<(String, ColType)> = sheets
        .get(sheet)
        .and_then(|s| s.get("columns"))
        .and_then(Value::as_array)
        .map(|cols| {
            let mut sink = Vec::new();
            cols.iter()
                .filter_map(|c| {
                    let name = c.get("name")?.as_str()?.to_string();
                    let ty = parse_type(c, false, &mut sink, "consume")?;
                    Some((name, ty))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut resolved = row.as_object().cloned().unwrap_or_default();
    for (name, ty) in &columns {
        let Some(cell) = row.get(name).cloned() else {
            continue;
        };
        match ty {
            ColType::Ref(target) => {
                if let Some(target_id) = cell.as_str() {
                    let target_row = find_row(target, target_id).ok_or_else(|| {
                        TableError::new(
                            "dangling_ref",
                            format!("row {id} references missing {target} row {target_id}"),
                        )
                    })?;
                    resolved.insert(
                        name.clone(),
                        json!({"id": target_id, "row": target_row}),
                    );
                }
            }
            ColType::List(inner) => {
                if let ColType::Ref(target) = inner.as_ref() {
                    if let Some(arr) = cell.as_array() {
                        let mut out = Vec::new();
                        for elem in arr {
                            let Some(target_id) = elem.as_str() else {
                                out.push(elem.clone());
                                continue;
                            };
                            let target_row = find_row(target, target_id).ok_or_else(|| {
                                TableError::new(
                                    "dangling_ref",
                                    format!(
                                        "row {id} references missing {target} row {target_id}"
                                    ),
                                )
                            })?;
                            out.push(json!({"id": target_id, "row": target_row}));
                        }
                        resolved.insert(name.clone(), Value::Array(out));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Value::Object(resolved))
}
