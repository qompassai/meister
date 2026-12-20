//! Wall-clock time on `std` alone: Unix epoch milliseconds and a
//! deterministic ISO-8601 UTC rendering. The civil-date conversion
//! is Howard Hinnant's published `civil_from_days` algorithm — pure
//! integer arithmetic, no lookup tables, exact for the full `i64`
//! day range this instrument will ever see.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch, UTC. A system clock set before
/// the epoch clamps to 0 — the instrument records what it can and the
/// host's `clock-in-range` check (DESIGN.md §6 pattern) is what
/// catches a broken clock, not a panic here.
pub fn now_unix_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Render epoch milliseconds as `YYYY-MM-DDTHH:MM:SS.mmmZ` (UTC).
pub fn iso8601_utc(unix_ms: i64) -> String {
    let days = unix_ms.div_euclid(86_400_000);
    let day_ms = unix_ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    let hh = day_ms / 3_600_000;
    let mm = (day_ms % 3_600_000) / 60_000;
    let ss = (day_ms % 60_000) / 1000;
    let ms = day_ms % 1000;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{ms:03}Z")
}

/// (year, month, day) for a count of days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}
