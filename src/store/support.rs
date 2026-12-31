//! Engine and genre tables, store locking, and argument/field helpers. (Split from `store.rs`, 2026-12-25.)

use super::*;

/// Engines a project may be born with (README §"Tool groups").
pub(super) const ENGINES: &[&str] = &["bevy", "godot", "renpy", "unity", "unreal"];

/// The thirteen genre category slugs (README §"Genre categories").
pub(crate) const GENRE_PACKS: &[&str] = &[
    "action",
    "adventure",
    "educational",
    "fighting",
    "narrative",
    "platformer",
    "puzzle",
    "rhythm",
    "roguelike",
    "role_playing",
    "shooter",
    "simulation",
    "strategy",
];

pub(super) fn store_busy(wait: Duration) -> StoreError {
    StoreError::new(
        "store_busy",
        format!(
            "the store lock was not free within {} ms; nothing was written",
            wait.as_millis()
        ),
    )
}

/// Take the store lock for one mutation: the in-process mutex,
/// then an exclusive advisory `flock` on `<root>/.meister.lock`.
/// Both are polled against one deadline, so the whole wait is
/// bounded by `wait`; past it the answer is `store_busy`. Creates
/// the root and the (empty) lock file if absent — the caller has
/// already validated its mutation, so a write is about to follow.
pub(super) fn lock_store(root: &Path, wait: Duration) -> StoreResult<StoreGuard> {
    let deadline = Instant::now() + wait;
    let process = loop {
        match STORE_LOCK.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(StoreError::io("store lock poisoned"));
            }
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= deadline {
            return Err(store_busy(wait));
        }
        std::thread::sleep(LOCK_POLL);
    };
    fs::create_dir_all(root)
        .map_err(|e| StoreError::io(format!("cannot create {}: {e}", root.display())))?;
    let path = root.join(LOCK_FILE);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| StoreError::io(format!("cannot open {}: {e}", path.display())))?;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {}
            Err(fs::TryLockError::Error(e)) => {
                return Err(StoreError::io(format!(
                    "cannot lock {}: {e}",
                    path.display()
                )));
            }
        }
        if Instant::now() >= deadline {
            return Err(store_busy(wait));
        }
        std::thread::sleep(LOCK_POLL);
    }
    Ok(StoreGuard {
        _file: file,
        _process: process,
    })
}

pub(super) fn lock_body(
    project_id: &str,
    character_id: &str,
    file: &Path,
    lock_hash: &str,
) -> Value {
    json!({
        "project_id": project_id,
        "character_id": character_id,
        "locked": true,
        "lock_hash": lock_hash,
        "record_path": file.display().to_string(),
    })
}

pub(super) fn sprite_body(project_id: &str, character_id: &str, file: &Path) -> Value {
    json!({
        "project_id": project_id,
        "character_id": character_id,
        "status": "candidate",
        "record_path": file.display().to_string(),
    })
}

pub(super) fn map_body(project_id: &str, map_id: &str, file: &Path) -> Value {
    json!({
        "project_id": project_id,
        "map_id": map_id,
        "status": "candidate",
        "record_path": file.display().to_string(),
    })
}

/// An id: `[a-z0-9]` then up to 63 of `[a-z0-9_-]`. Ids name
/// files, so anything else — dots, slashes, uppercase — is
/// refused before it can become a path.
pub(crate) fn valid_id(raw: &str) -> StoreResult<String> {
    let mut chars = raw.chars();
    let ok = raw.len() <= MAX_ID_CHARS
        && matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if ok {
        Ok(raw.to_string())
    } else {
        Err(StoreError::invalid(format!(
            "id {raw:?} is not a valid record id (lowercase slug, max {MAX_ID_CHARS} chars)"
        )))
    }
}

pub(crate) fn arg_id(args: &Value, field: &str) -> StoreResult<String> {
    let raw = args
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::invalid(format!("{field} must be a string")))?;
    valid_id(raw)
}

pub(super) fn slugify(name: &str) -> StoreResult<String> {
    let mut slug = String::new();
    let mut last_dash = true; // suppresses a leading dash
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() > MAX_ID_CHARS {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    valid_id(&slug).map_err(|_| {
        StoreError::invalid(format!(
            "name {name:?} does not reduce to a valid project id; pass project_id explicitly"
        ))
    })
}

pub(crate) fn req_text(args: &Value, field: &str, max_chars: usize) -> StoreResult<String> {
    let text = args
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= max_chars)
        .ok_or_else(|| {
            StoreError::invalid(format!(
                "{field} must be a non-empty string of at most {max_chars} chars"
            ))
        })?;
    Ok(text.to_string())
}

pub(super) fn opt_text(obj: &Value, field: &str, max_chars: usize) -> StoreResult<String> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= max_chars)
        .map(str::to_string)
        .ok_or_else(|| {
            StoreError::invalid_record(format!(
                "{field} must be a non-empty string of at most {max_chars} chars"
            ))
        })
}

pub(super) fn req_arr<'a>(obj: &'a Value, field: &str, max: usize) -> StoreResult<&'a Vec<Value>> {
    let arr = obj
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record(format!("{field} must be an array")))?;
    if arr.len() > max {
        return Err(StoreError::invalid_record(format!(
            "{field} exceeds its bound of {max} entries"
        )));
    }
    Ok(arr)
}

pub(super) fn is_hex64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

pub(super) fn req_sha256(obj: &Value, field: &str) -> StoreResult<String> {
    let raw = obj
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::invalid_record(format!("{field} must be a string")))?;
    if is_hex64(raw) {
        Ok(raw.to_string())
    } else {
        Err(StoreError::invalid_record(format!(
            "{field} must be 64 lowercase hex characters"
        )))
    }
}

/// Deterministic JSON text for hashing: serde_json's map is
/// key-sorted, so the same record always hashes identically.
pub(super) fn canonical_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

pub(super) fn secondary_packs(args: &Value, primary: &str) -> StoreResult<Vec<Value>> {
    let Some(raw) = args.get("secondary_genre_packs") else {
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid("secondary_genre_packs must be an array"))?;
    if arr.len() > MAX_SECONDARY_PACKS {
        return Err(StoreError::invalid(
            "secondary_genre_packs exceeds its bound",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for pack in arr {
        let pack = pack
            .as_str()
            .ok_or_else(|| StoreError::invalid("secondary genre pack must be a string"))?;
        if !GENRE_PACKS.contains(&pack) {
            return Err(StoreError::invalid(format!(
                "unknown secondary genre_pack {pack}"
            )));
        }
        if pack == primary || !seen.insert(pack.to_string()) {
            return Err(StoreError::invalid(format!(
                "secondary genre_pack {pack} duplicates the primary or itself"
            )));
        }
        out.push(json!(pack));
    }
    Ok(out)
}

/// Validate the canon facts carried at project birth. Structure
/// only: whether a fact's source artifact actually carries the
/// recorded hash is the census's job, not birth's.
pub(super) fn canon_facts(raw: Option<&Value>) -> StoreResult<Vec<Value>> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid("canon must be an array of fact objects"))?;
    if arr.len() > MAX_CANON_FACTS {
        return Err(StoreError::invalid("canon exceeds its fact bound"));
    }
    let mut seen = BTreeSet::new();
    for fact in arr {
        if !fact.is_object() {
            return Err(StoreError::invalid_record("canon fact must be an object"));
        }
        let id = valid_id(fact.get("id").and_then(Value::as_str).unwrap_or_default())
            .map_err(|_| StoreError::invalid_record("canon fact id is not a valid id"))?;
        if !seen.insert(id) {
            return Err(StoreError::invalid_record("duplicate canon fact id"));
        }
        opt_text(fact, "statement", MAX_TEXT_CHARS)
            .map_err(|_| StoreError::invalid_record("canon fact statement is required"))?;
        if fact.get("value").is_none() {
            return Err(StoreError::invalid_record(
                "canon fact value is required (null is a value; absence is not)",
            ));
        }
        opt_text(fact, "source_artifact", MAX_PATH_CHARS)
            .map_err(|_| StoreError::invalid_record("canon fact source_artifact is required"))?;
        req_sha256(fact, "source_sha256")
            .map_err(|_| StoreError::invalid_record("canon fact source_sha256 must be hex64"))?;
    }
    Ok(arr.clone())
}
