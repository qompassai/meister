//! The check registry: the invariants a host declares about itself.
//!
//! A check pairs an **expectation** with a **probe** — a closure that
//! observes the host's live state and returns a [`JsonValue`] (or the
//! crate's typed [`Error`](crate::Error) when it cannot observe).
//! Evaluation is on demand only: the crate owns no thread and no
//! timer. A probe that returns an error, or panics, yields outcome
//! [`Outcome::Error`] (the instrument could not measure), kept
//! distinct from [`Outcome::Fail`] (it measured, and the value is out
//! of family). The run verdict is PASS only when every check passes.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::clock;
use crate::json::JsonValue;
use crate::{Error, MAX_CHECKS, MAX_NOTE_CHARS, MAX_OBSERVED_BYTES, Result, valid_slug};

/// The outcome of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The probe observed a value and it met the expectation.
    Pass,
    /// The probe observed a value and it did not meet the expectation.
    Fail,
    /// The probe could not observe (returned an error or panicked).
    Error,
}

impl Outcome {
    /// The estate verdict token for this outcome.
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::Error => "ERROR",
        }
    }
}

/// What a check expects of the observed value.
#[derive(Debug, Clone, PartialEq)]
pub enum Expect {
    /// The observed value equals this value exactly.
    Equals(JsonValue),
    /// The observed number lies in `[min, max]`, inclusive. Bounds
    /// are explicit because float tolerance decisions must be named,
    /// never implied.
    InRange { min: f64, max: f64 },
    /// The observed number is at least this (counts, totals).
    AtLeast(f64),
    /// The observed number is at most this (depths, error counts).
    AtMost(f64),
    /// The observed value is boolean `true`.
    IsTrue,
    /// The observed string contains this substring, or the observed
    /// array contains this string as an element.
    Contains(String),
}

impl Expect {
    /// A one-line rendering for reports and verdict records.
    pub fn describe(&self) -> String {
        match self {
            Expect::Equals(v) => format!("equals {}", v.to_json()),
            Expect::InRange { min, max } => format!("in-range [{min}, {max}]"),
            Expect::AtLeast(min) => format!("at-least {min}"),
            Expect::AtMost(max) => format!("at-most {max}"),
            Expect::IsTrue => "is true".to_string(),
            Expect::Contains(needle) => format!("contains {needle:?}"),
        }
    }

    fn judge(&self, observed: &JsonValue) -> bool {
        match (self, observed) {
            (Expect::Equals(want), got) => want == got,
            (Expect::InRange { min, max }, JsonValue::Num(n)) => n >= min && n <= max,
            (Expect::AtLeast(min), JsonValue::Num(n)) => n >= min,
            (Expect::AtMost(max), JsonValue::Num(n)) => n <= max,
            (Expect::IsTrue, JsonValue::Bool(b)) => *b,
            (Expect::Contains(needle), JsonValue::Str(s)) => s.contains(needle.as_str()),
            (Expect::Contains(needle), JsonValue::Arr(items)) => items
                .iter()
                .any(|i| matches!(i, JsonValue::Str(s) if s == needle)),
            // A numeric expectation over a non-number (and any other
            // shape mismatch) measured fine and is simply out of
            // family: FAIL, not ERROR.
            _ => false,
        }
    }
}

/// One registered invariant. Construct with [`Check::new`]; the id is
/// validated there so a malformed id can never reach a record.
pub struct Check {
    id: String,
    description: String,
    expect: Expect,
    probe: Box<dyn Fn() -> Result<JsonValue>>,
}

impl Check {
    /// # Errors
    /// [`Error::Invalid`] when `id` is not a slug.
    pub fn new(
        id: &str,
        description: &str,
        expect: Expect,
        probe: impl Fn() -> Result<JsonValue> + 'static,
    ) -> Result<Check> {
        if !valid_slug(id) {
            return Err(Error::Invalid(format!(
                "check id {id:?} is not a slug (lowercase, digits, single hyphens)"
            )));
        }
        Ok(Check {
            id: id.to_string(),
            description: description.to_string(),
            expect,
            probe: Box::new(probe),
        })
    }
}

/// The outcome of one check, with its evidence.
#[derive(Debug, Clone)]
pub struct CheckResult {
    /// The check's slug id.
    pub id: String,
    /// The host's one-line statement of the invariant.
    pub description: String,
    /// Pass / fail / error.
    pub outcome: Outcome,
    /// The expectation, rendered (see [`Expect::describe`]).
    pub expected: String,
    /// The observed value, when the probe could observe. Capped at
    /// [`MAX_OBSERVED_BYTES`] serialised; a larger observation is
    /// replaced by a summary string naming its size.
    pub observed: Option<JsonValue>,
    /// The probe's error message, when the outcome is ERROR.
    pub note: Option<String>,
}

/// One evaluation run: every check's result plus the run's times.
#[derive(Debug, Clone)]
pub struct Evaluation {
    /// The host that registered the checks.
    pub host: String,
    /// Run start, epoch milliseconds.
    pub started_unix_ms: i64,
    /// Run end, epoch milliseconds.
    pub finished_unix_ms: i64,
    /// Per-check results, in registration order.
    pub results: Vec<CheckResult>,
}

impl Evaluation {
    /// PASS only when every check passed; FAIL otherwise. An ERROR
    /// outcome fails the run: "we could not measure" is never a pass.
    pub fn verdict(&self) -> &'static str {
        if self.results.iter().all(|r| r.outcome == Outcome::Pass) {
            "PASS"
        } else {
            "FAIL"
        }
    }

    /// (pass, fail, error) counts. Always reported in full; a green
    /// summary never folds away a red detail.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut counts = (0usize, 0usize, 0usize);
        for r in &self.results {
            match r.outcome {
                Outcome::Pass => counts.0 += 1,
                Outcome::Fail => counts.1 += 1,
                Outcome::Error => counts.2 += 1,
            }
        }
        counts
    }

    /// The out-of-family results (FAIL and ERROR), in registration
    /// order — what the inspection surface leads with.
    pub fn out_of_family(&self) -> impl Iterator<Item = &CheckResult> {
        self.results.iter().filter(|r| r.outcome != Outcome::Pass)
    }
}

/// A host's registry of checks. Registration is bounded
/// ([`MAX_CHECKS`]) and ids are unique; both are enforced at
/// registration time, so a malformed registry fails at startup, not
/// mid-run.
pub struct Registry {
    host: String,
    checks: Vec<Check>,
}

impl Registry {
    /// # Errors
    /// [`Error::Invalid`] when `host` is not a slug.
    pub fn new(host: &str) -> Result<Registry> {
        if !valid_slug(host) {
            return Err(Error::Invalid(format!(
                "host name {host:?} is not a slug (lowercase, digits, single hyphens)"
            )));
        }
        Ok(Registry {
            host: host.to_string(),
            checks: Vec::new(),
        })
    }

    /// The host this registry belongs to.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// How many checks are registered.
    pub fn len(&self) -> usize {
        self.checks.len()
    }

    /// Whether no checks are registered. An empty registry evaluates
    /// to a PASS over zero checks — hosts should treat registering
    /// nothing as a configuration error in their own contract; the
    /// crate reports the run honestly either way.
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    /// Register one check.
    ///
    /// # Errors
    /// [`Error::Limit`] when the registry already holds
    /// [`MAX_CHECKS`] checks; [`Error::Invalid`] on a duplicate id.
    pub fn register(&mut self, check: Check) -> Result<()> {
        if self.checks.len() >= MAX_CHECKS {
            return Err(Error::Limit(format!(
                "registry already holds {MAX_CHECKS} checks"
            )));
        }
        if self.checks.iter().any(|c| c.id == check.id) {
            return Err(Error::Invalid(format!(
                "duplicate check id {:?} for host {:?}",
                check.id, self.host
            )));
        }
        self.checks.push(check);
        Ok(())
    }

    /// Run every probe once, in registration order, and collect the
    /// evidence. Never panics: a panicking probe is caught and
    /// reported as an ERROR outcome.
    pub fn evaluate(&self) -> Evaluation {
        let started_unix_ms = clock::now_unix_ms();
        let mut results = Vec::with_capacity(self.checks.len());
        for check in &self.checks {
            results.push(run_check(check));
        }
        Evaluation {
            host: self.host.clone(),
            started_unix_ms,
            finished_unix_ms: clock::now_unix_ms(),
            results,
        }
    }
}

fn run_check(check: &Check) -> CheckResult {
    let expected = check.expect.describe();
    let probed = catch_unwind(AssertUnwindSafe(|| (check.probe)()));
    match probed {
        Ok(Ok(value)) => {
            let outcome = if check.expect.judge(&value) {
                Outcome::Pass
            } else {
                Outcome::Fail
            };
            CheckResult {
                id: check.id.clone(),
                description: check.description.clone(),
                outcome,
                expected,
                observed: Some(cap_observed(value)),
                note: None,
            }
        }
        Ok(Err(note)) => CheckResult {
            id: check.id.clone(),
            description: check.description.clone(),
            outcome: Outcome::Error,
            expected,
            observed: None,
            note: Some(cap_note(&note.to_string())),
        },
        Err(_) => CheckResult {
            id: check.id.clone(),
            description: check.description.clone(),
            outcome: Outcome::Error,
            expected,
            observed: None,
            note: Some("probe panicked".to_string()),
        },
    }
}

/// Bound the evidence: an observed value whose serialisation exceeds
/// [`MAX_OBSERVED_BYTES`] is replaced by a summary naming its size.
fn cap_observed(value: JsonValue) -> JsonValue {
    let serialised = value.to_json();
    if serialised.len() > MAX_OBSERVED_BYTES {
        JsonValue::Str(format!(
            "<oversize observed value: {} bytes, capped at {MAX_OBSERVED_BYTES}>",
            serialised.len()
        ))
    } else {
        value
    }
}

fn cap_note(note: &str) -> String {
    if note.chars().count() > MAX_NOTE_CHARS {
        let kept: String = note.chars().take(MAX_NOTE_CHARS).collect();
        format!("{kept}…")
    } else {
        note.to_string()
    }
}
