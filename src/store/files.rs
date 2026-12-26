//! File primitives: bounded JSON reads and atomic JSON writes. (Split from `store.rs`, 2026-12-25.)

use super::*;

// ---------------------------------------------------------------
// File primitives
// ---------------------------------------------------------------

pub(crate) fn read_json_file(path: &Path) -> StoreResult<Option<Value>> {
    let metadata = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(StoreError::io(format!(
                "cannot stat {}: {e}",
                path.display()
            )));
        }
    };
    if metadata.len() > MAX_RECORD_BYTES {
        return Err(StoreError::invalid_record(format!(
            "record {} exceeds the byte bound",
            path.display()
        )));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| StoreError::io(format!("cannot read {}: {e}", path.display())))?;
    let value = serde_json::from_str(&text).map_err(|e| {
        StoreError::invalid_record(format!("record {} is not valid JSON: {e}", path.display()))
    })?;
    Ok(Some(value))
}

/// Write one record atomically: temp file in the same directory,
/// then rename. A crash leaves the old record or nothing, never
/// a torn record.
pub(super) fn write_json_atomic(path: &Path, value: &Value) -> StoreResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| StoreError::io("record path has no parent"))?;
    fs::create_dir_all(parent)
        .map_err(|e| StoreError::io(format!("cannot create {}: {e}", parent.display())))?;
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| StoreError::io(format!("cannot serialize record: {e}")))?;
    if text.len() as u64 > MAX_RECORD_BYTES {
        return Err(StoreError::invalid_record(
            "record exceeds the byte bound; refused before writing",
        ));
    }
    let temp = parent.join(format!(
        ".{}-{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("record"),
        std::process::id()
    ));
    fs::write(&temp, format!("{text}\n"))
        .map_err(|e| StoreError::io(format!("cannot write {}: {e}", temp.display())))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        StoreError::io(format!("cannot commit {}: {e}", path.display()))
    })?;
    Ok(())
}
