//! The store: everything the instrument writes, in one directory
//! the host chose.
//!
//! Layout under the host's data directory:
//!
//! ```text
//! events.jsonl            active probe log (JSONL, one event/line)
//! events.1.jsonl          newest rotation archive
//! events.<n-1>.jsonl      oldest kept archive
//! verdicts/
//!   verdict-<unix_ms>.json   machine verdict record
//!   verdict-<unix_ms>.md     its human twin
//! ```
//!
//! Retention is bounded and declared ([`Retention`]): the probe log
//! rotates by size with a fixed file count, and the verdict
//! directory keeps a fixed number of newest records, pruned on
//! write. A host's instrument footprint is bounded by those numbers,
//! not by how long it runs.
//!
//! `seq` in an event line is the line's 1-based index **within the
//! active file**; rotation resets it. Global order is (rotation
//! order, seq) — consumers must not treat `seq` as a primary key.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::clock;
use crate::json::JsonValue;
use crate::report;
use crate::{Error, Evaluation, MAX_EVENT_LINE_BYTES, Result, valid_slug};

/// Declared retention bounds for a [`Store`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// Maximum bytes in the active probe-log file before rotation.
    pub event_file_max_bytes: u64,
    /// Total probe-log files kept, active file included.
    pub event_files_max: usize,
    /// Verdict records kept in `verdicts/` (JSON + Markdown twins
    /// count as one record).
    pub verdict_files_max: usize,
}

impl Default for Retention {
    fn default() -> Retention {
        Retention {
            event_file_max_bytes: 1024 * 1024,
            event_files_max: 4,
            verdict_files_max: 64,
        }
    }
}

impl Retention {
    fn validate(&self) -> Result<()> {
        if self.event_file_max_bytes == 0
            || self.event_files_max == 0
            || self.verdict_files_max == 0
        {
            return Err(Error::Invalid(
                "retention bounds must all be >= 1 (a zero bound would make the store write-only)"
                    .to_string(),
            ));
        }
        Ok(())
    }
}

/// An opened store. One store serves one host on one thread at a
/// time; hosts that record from several threads serialise access
/// themselves (the crate owns no locks, per DESIGN.md §3.2).
pub struct Store {
    dir: PathBuf,
    retention: Retention,
    seq: u64,
    current_len: u64,
}

impl Store {
    /// Open (creating if needed) the store at `dir`, with the given
    /// retention bounds. Reads the existing probe log's size and line
    /// count so appends continue where the last session left off.
    ///
    /// # Errors
    /// [`Error::Invalid`] on a zero retention bound; [`Error::Io`]
    /// when the directories or the existing log cannot be read.
    pub fn open(dir: &Path, retention: Retention) -> Result<Store> {
        retention.validate()?;
        fs::create_dir_all(dir)?;
        fs::create_dir_all(dir.join("verdicts"))?;
        let active = dir.join("events.jsonl");
        let (current_len, lines) = match fs::metadata(&active) {
            Ok(md) => (md.len(), count_lines(&active)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (0, 0),
            Err(e) => return Err(Error::Io(e)),
        };
        Ok(Store {
            dir: dir.to_path_buf(),
            retention,
            seq: lines,
            current_len,
        })
    }

    /// The directory this store writes under.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The retention bounds in force.
    pub fn retention(&self) -> Retention {
        self.retention
    }

    /// Append one event to the probe log. `kind` and `host` are
    /// slugs; `data` is any JSON value (an object by convention).
    /// Rotates first when the line would overflow the active file.
    ///
    /// # Errors
    /// [`Error::Invalid`] on a non-slug host/kind;
    /// [`Error::Limit`] when the serialised line exceeds
    /// [`MAX_EVENT_LINE_BYTES`] or could never fit an empty file
    /// under the retention cap; [`Error::Io`] on write failure.
    pub fn record(&mut self, host: &str, kind: &str, data: JsonValue) -> Result<()> {
        if !valid_slug(host) {
            return Err(Error::Invalid(format!("event host {host:?} is not a slug")));
        }
        if !valid_slug(kind) {
            return Err(Error::Invalid(format!("event kind {kind:?} is not a slug")));
        }
        let ts_ms = clock::now_unix_ms();
        let mut seq = self.seq + 1;
        let mut line = event_line(host, kind, seq, ts_ms, &data);
        check_line_fits(&line, self.retention.event_file_max_bytes)?;
        if self.current_len > 0
            && self.current_len + (line.len() as u64) + 1 > self.retention.event_file_max_bytes
        {
            self.rotate()?;
            seq = 1;
            line = event_line(host, kind, seq, ts_ms, &data);
            check_line_fits(&line, self.retention.event_file_max_bytes)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("events.jsonl"))?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        self.seq = seq;
        self.current_len += (line.len() as u64) + 1;
        Ok(())
    }

    /// Write an evaluation's verdict record (JSON + Markdown twin)
    /// atomically into `verdicts/`, then prune to the retention
    /// bound. Returns the two paths written.
    ///
    /// # Errors
    /// [`Error::Io`] on write/rename/prune failure;
    /// [`Error::Limit`] if no free verdict filename exists after a
    /// bounded number of attempts.
    pub fn write_verdict(&mut self, ev: &Evaluation) -> Result<(PathBuf, PathBuf)> {
        let dir = self.dir.join("verdicts");
        let json_text = format!("{}\n", report::verdict_json(ev).to_json());
        let md_text = report::render_markdown(ev);
        let base = format!("verdict-{}", ev.started_unix_ms);
        for attempt in 0..100u32 {
            let stem = if attempt == 0 {
                base.clone()
            } else {
                format!("{base}-{}", attempt + 1)
            };
            let json_path = dir.join(format!("{stem}.json"));
            if json_path.exists() {
                continue;
            }
            let md_path = dir.join(format!("{stem}.md"));
            atomic_write(&md_path, md_text.as_bytes())?;
            if let Err(e) = atomic_write(&json_path, json_text.as_bytes()) {
                // Best-effort cleanup of the orphaned twin: the pair
                // is the record, and a lone Markdown half would read
                // as a verdict with no machine record behind it.
                let _ = fs::remove_file(&md_path);
                return Err(e);
            }
            self.prune_verdicts(&dir)?;
            return Ok((json_path, md_path));
        }
        Err(Error::Limit(format!(
            "no free verdict filename for {base} after 100 attempts"
        )))
    }

    fn rotate(&mut self) -> Result<()> {
        let files_max = self.retention.event_files_max;
        let active = self.dir.join("events.jsonl");
        if files_max <= 1 {
            remove_if_exists(&active)?;
            self.current_len = 0;
            self.seq = 0;
            return Ok(());
        }
        remove_if_exists(&self.dir.join(format!("events.{}.jsonl", files_max - 1)))?;
        for k in (2..files_max).rev() {
            let from = self.dir.join(format!("events.{}.jsonl", k - 1));
            let to = self.dir.join(format!("events.{k}.jsonl"));
            rename_if_exists(&from, &to)?;
        }
        rename_if_exists(&active, &self.dir.join("events.1.jsonl"))?;
        self.current_len = 0;
        self.seq = 0;
        Ok(())
    }

    fn prune_verdicts(&self, dir: &Path) -> Result<()> {
        let mut stems: Vec<String> = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("verdict-") && name.ends_with(".json") {
                stems.push(name.trim_end_matches(".json").to_string());
            }
        }
        stems.sort();
        if stems.len() <= self.retention.verdict_files_max {
            return Ok(());
        }
        let excess = stems.len() - self.retention.verdict_files_max;
        for stem in stems.iter().take(excess) {
            fs::remove_file(dir.join(format!("{stem}.json")))?;
            remove_if_exists(&dir.join(format!("{stem}.md")))?;
        }
        Ok(())
    }
}

fn event_line(host: &str, kind: &str, seq: u64, ts_ms: i64, data: &JsonValue) -> String {
    JsonValue::object(vec![
        ("data", data.clone()),
        ("host", JsonValue::Str(host.to_string())),
        ("kind", JsonValue::Str(kind.to_string())),
        ("seq", JsonValue::from(seq)),
        ("ts", JsonValue::Str(clock::iso8601_utc(ts_ms))),
        ("ts_ms", JsonValue::from(ts_ms)),
        ("v", JsonValue::from(1u64)),
    ])
    .to_json()
}

fn check_line_fits(line: &str, file_cap: u64) -> Result<()> {
    if line.len() > MAX_EVENT_LINE_BYTES {
        return Err(Error::Limit(format!(
            "event line {} bytes exceeds MAX_EVENT_LINE_BYTES {MAX_EVENT_LINE_BYTES}",
            line.len()
        )));
    }
    if (line.len() as u64) + 1 > file_cap {
        return Err(Error::Limit(format!(
            "event line {} bytes can never fit the retention file cap of {file_cap} bytes",
            line.len()
        )));
    }
    Ok(())
}

/// Count lines in the probe log, in bounded chunks. A torn final
/// line (no trailing newline) still counts as a line: it was an
/// event, and the next sequence number must not reuse its index.
fn count_lines(path: &Path) -> Result<u64> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; 8192];
    let mut lines: u64 = 0;
    let mut last_byte: Option<u8> = None;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count() as u64;
        last_byte = buf.get(n - 1).copied();
    }
    if last_byte.is_some() && last_byte != Some(b'\n') {
        lines += 1;
    }
    Ok(lines)
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::Io(e)),
    }
}

fn rename_if_exists(from: &Path, to: &Path) -> Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::Io(e)),
    }
}

/// Write `bytes` to `path` atomically: a temp file in the same
/// directory, synced, then renamed over the target. A crash leaves
/// either the old file or the new one, never a torn verdict.
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "verdict".to_string());
    let tmp = dir.join(format!(".tmp-{}-{name}", std::process::id()));
    let write = (|| -> Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
