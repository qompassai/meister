//! The Rung 1 record store: project scaffolding and cast/canon
//! records as real files on disk.
//!
//! Layout under the store root:
//!
//! ```text
//! <root>/<project_id>/project.json
//! <root>/<project_id>/cast/<character_id>.json
//! ```
//!
//! The root is `MEISTER_PROJECTS_ROOT` when set, else
//! `$XDG_DATA_HOME/meister/projects`, else
//! `$HOME/.local/share/meister/projects`. Records are JSON,
//! written atomically (temp file + rename) only after every
//! validation for the call has passed: a refused call writes
//! nothing. All work is bounded by the constants below; a record
//! or source file over its bound is refused or reported
//! unverified, never absorbed.
//!
//! Mutations are serialized twice over (STORE-01): by an
//! in-process `Mutex`, and across processes by an advisory
//! `flock` on `<root>/.meister.lock` — several Meister processes
//! (one per surface profile) can share one store. The wait for
//! both locks together is bounded by `LOCK_WAIT`; a call that
//! cannot take them in time returns `store_busy` and writes
//! nothing. The lock file is store infrastructure, not a record:
//! zero bytes, never read, never removed. Reads take no lock:
//! every record lands by atomic rename, so a reader sees the old
//! record or the new one, never a torn one.
//!
//! Canon governance mirrors the estate's character-art discipline
//! (Light Show's canon practice, encoded): one identity record
//! per character with its governing references named inside the
//! record; a `two_model` character carries exactly one canonical
//! base form and one canonical grown form, and every further
//! design is quarantined or superseded with a reason and a ruling
//! reference; media enters through a keeper chain whose entries
//! are born `candidate` and are `admitted` only with a recorded
//! verdict. The canon census (see `canon_census`) recomputes
//! every claim from the files themselves: each check names its
//! source artifact and the SHA-256 it must carry, and any claim
//! whose source is missing or mismatched is unverified — the
//! census fails closed (D-713).
//!
//! Every census also records the project's `state_hash` — one
//! SHA-256 over every record in the project (see `state_hash`) —
//! so a census names the exact state it ran against (STORE-02).
//! A census whose recorded hash no longer matches the project is
//! stale: it describes a state that is gone.

use crate::graph::{self, GraphError};
use crate::pack;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::hash::sha256_hex;

/// Environment variable naming the store root.
pub const ENV_ROOT: &str = "MEISTER_PROJECTS_ROOT";
const ENV_EMIT_ROOT: &str = "MEISTER_EMIT_ROOT";

const MAX_ID_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 500;
const MAX_PATH_CHARS: usize = 1024;
const MAX_PROJECTS_SCANNED: usize = 10_000;
const MAX_CAST_PER_PROJECT: usize = 256;
const MAX_CANON_FACTS: usize = 128;
const MAX_FORMS: usize = 16;
const MAX_REFERENCES: usize = 32;
const MAX_CHAIN_ENTRIES: usize = 64;
const MAX_PALETTE_ENTRIES: usize = 32;
const MAX_SECONDARY_PACKS: usize = 12;
const MAX_RECORD_BYTES: u64 = 1_048_576;

/// Directories under a project directory that hold records, one
/// JSON file per record, each bounded by `MAX_CAST_PER_PROJECT`.
/// `project.json` beside them is the one record outside a
/// directory. A rung that adds a record kind adds its directory
/// here, and the state hash covers it from that moment.
const RECORD_DIRS: &[&str] = &[
    "cast",
    "systems",
    "scenes",
    "levels",
    "narrative",
    "verdicts",
    "emissions",
    "assets",
    "routes",
    "custody",
    "ratings",
    "playtests",
    "defects",
    "handoffs",
    "tables",
    "sprites",
    "maps",
    "persona",
];
const MAX_SOURCE_BYTES: u64 = 33_554_432;

/// Name of the cross-process lock file under the store root. The
/// leading dot keeps it out of the id space: no project can carry
/// this name (see `valid_id`).
const LOCK_FILE: &str = ".meister.lock";

/// Bound on the whole wait for the store lock — the in-process
/// mutex and the cross-process `flock` together. Past it the call
/// returns `store_busy`.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// Interval between lock attempts while waiting.
const LOCK_POLL: Duration = Duration::from_millis(10);

/// Serializes store mutations in-process: dispatch may run calls
/// concurrently, and a create/lock pair must never interleave.
static STORE_LOCK: Mutex<()> = Mutex::new(());

/// The store lock, held for one mutation: the in-process mutex
/// and the `flock` on the lock file. Dropping it releases both —
/// the `flock` first (closing the file releases it), then the
/// mutex, the reverse of the order they were taken in.
struct StoreGuard {
    _file: File,
    _process: MutexGuard<'static, ()>,
}

/// A typed store failure. `census` carries the full census body
/// when the failure is an unverified census, so the caller sees
/// exactly which claims failed instead of a bare refusal.
#[derive(Debug)]
pub struct StoreError {
    /// Stable typed code (`invalid_input`, `not_found`,
    /// `conflict`, `invalid_record`, `identity_lock_conflict`,
    /// `canon_unverified`, `census_stale`, `store_busy`, `io`).
    pub code: &'static str,
    /// Human-readable reason, safe to return to the caller.
    pub message: String,
    /// The census body, for `canon_unverified` and `census_stale`
    /// failures only.
    pub census: Option<Value>,
}

impl StoreError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        StoreError {
            code,
            message: message.into(),
            census: None,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    pub(crate) fn invalid_record(message: impl Into<String>) -> Self {
        Self::new("invalid_record", message)
    }

    fn io(message: impl Into<String>) -> Self {
        Self::new("io", message)
    }
}

pub(crate) type StoreResult<T> = Result<T, StoreError>;

/// A mutation that has passed every validation: the record to
/// write (none when the call is an idempotent repeat) and the
/// body to answer with.
pub(crate) struct Planned {
    pub(crate) write: Option<(PathBuf, Value)>,
    pub(crate) body: Value,
}

/// The store: one root directory holding every project.
pub struct Store {
    root: PathBuf,
    /// The emit root (EMT-01): `MEISTER_EMIT_ROOT` in the
    /// serving environment; emit refuses without one.
    emit_root: Option<PathBuf>,
    /// Bound on the store-lock wait; `LOCK_WAIT` outside tests.
    lock_wait: Duration,
}

mod census;
mod descent;
mod emit;
mod files;
mod identity;
mod persona;
mod qa;
mod stage;
mod store_impl;
mod support;
mod timing;
mod validate;

pub(crate) use census::SYSTEM_KINDS;
pub(crate) use emit::{ASSET_KINDS, EMITTERS};
pub(crate) use files::read_json_file;
pub(crate) use support::GENRE_PACKS;
pub(crate) use support::{arg_id, req_text, valid_id};

#[cfg(test)]
mod tests;
