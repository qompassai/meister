#![forbid(unsafe_code)]
//! schisma — an in-situ self-verification instrument.
//!
//! A host surface (a game, a game maker, a pipeline stage, a CLI tool)
//! embeds this crate to answer one question about itself, in the place
//! where it is placed: **is this working as it should, here, now?**
//!
//! The host gets three mechanisms (DESIGN.md §§3–5):
//!
//! - a **probe log** ([`Store::record`]): an append-only JSONL event
//!   record in the host's own data directory — evidence of what the
//!   host did, written as it did it;
//! - a **check registry** ([`Registry`]): named invariants the host
//!   declares about itself, each with an expectation and a probe over
//!   live state, evaluated on demand — the crate owns no thread and
//!   no timer, so embedding it never changes the host's scheduling;
//! - an **inspection surface** ([`report`]): every evaluation renders
//!   as a machine verdict record (JSON, schema `schisma/verdict/1`;
//!   the reader also accepts the pre-rename `proving/verdict/1`)
//!   and as a human report that names the out-of-family items first,
//!   each with its evidence.
//!
//! Local only, by construction: the crate has **zero dependencies**
//! and never names a network API, so there is no HTTP client in its
//! dependency tree to misuse. All writes stay under a data directory
//! the host chooses ([`xdg_data_dir`] offers the XDG default), and
//! retention is bounded by declared numbers ([`Retention`]).
//!
//! The pattern is adapted, under Owner ruling 2026-12-09, from the
//! instrumentation shape of the SuperEasyAnalytics Blender add-on
//! (in-situ logging to a local structured record + inspection
//! highlighting), re-aimed from usage analytics — which does not
//! transfer — at self-verification.

pub mod checks;
pub mod clock;
pub mod json;
pub mod report;
pub mod store;

pub use checks::{Check, CheckResult, Evaluation, Expect, Outcome, Registry};
pub use json::JsonValue;
pub use store::{Retention, Store};

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Maximum checks one host may register. A host that needs more has a
/// design problem the registry should surface at startup, not a bigger
/// constant.
pub const MAX_CHECKS: usize = 256;
/// Maximum bytes in one serialised probe-log line. An event that does
/// not fit is rejected whole; events are evidence, not bulk storage.
pub const MAX_EVENT_LINE_BYTES: usize = 64 * 1024;
/// Maximum bytes of serialised observed value kept as check evidence.
/// A larger observation is replaced by a bounded summary naming its
/// size (see [`checks`]).
pub const MAX_OBSERVED_BYTES: usize = 16 * 1024;
/// Maximum length of a probe's note (error message) kept in a result.
pub const MAX_NOTE_CHARS: usize = 512;
/// Maximum length of a host name, check id, or event kind slug.
pub const MAX_SLUG_CHARS: usize = 64;

/// Everything that can go wrong, as typed errors. Invalid input and
/// I/O failure are errors; broken internal invariants are assertions.
#[derive(Debug)]
pub enum Error {
    /// An underlying I/O failure (open, write, rename, remove).
    Io(io::Error),
    /// Caller supplied something the contract rejects (bad slug,
    /// duplicate check id, malformed JSON, invalid retention).
    Invalid(String),
    /// A declared bound would be exceeded (registry full, event line
    /// oversize, JSON input oversize or too deep).
    Limit(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io error: {e}"),
            Error::Invalid(m) => write!(f, "invalid: {m}"),
            Error::Limit(m) => write!(f, "limit: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Invalid(_) | Error::Limit(_) => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, Error>;

/// A slug: lowercase ASCII letters, digits, and single hyphens; starts
/// with a letter or digit; never ends with a hyphen; bounded length.
/// Host names, check ids, and event kinds are all slugs, so every name
/// in every record is safe as a filename fragment and a grep target.
pub fn valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= MAX_SLUG_CHARS
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !s.ends_with('-')
        && !s.contains("--")
}

/// The XDG data directory for `app`: `$XDG_DATA_HOME/<app>` when
/// `XDG_DATA_HOME` is set and absolute (a relative value is ignored,
/// per the XDG base-directory specification), else
/// `$HOME/.local/share/<app>`. The crate never writes anywhere the
/// host did not choose; this helper only computes the default the
/// host may choose.
///
/// # Errors
/// [`Error::Invalid`] when `app` is not a slug, or when neither
/// `XDG_DATA_HOME` nor `HOME` yields a base directory.
pub fn xdg_data_dir(app: &str) -> Result<PathBuf> {
    if !valid_slug(app) {
        return Err(Error::Invalid(format!(
            "app name {app:?} is not a slug (lowercase, digits, single hyphens, <= {MAX_SLUG_CHARS} chars)"
        )));
    }
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        let base = PathBuf::from(&x);
        if base.is_absolute() {
            return Ok(base.join(app));
        }
    }
    let home = std::env::var("HOME").map_err(|_| {
        Error::Invalid("neither XDG_DATA_HOME (absolute) nor HOME is set".to_string())
    })?;
    if home.is_empty() {
        return Err(Error::Invalid("HOME is set but empty".to_string()));
    }
    Ok(PathBuf::from(home).join(".local").join("share").join(app))
}
