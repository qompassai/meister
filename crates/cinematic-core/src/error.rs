//! Typed refusals (SPEC §8). Every code in the SPEC table is a
//! constructor here and is reachable from validation, freeze
//! verification, or evaluation.

use std::fmt;

/// A typed refusal: a stable `CINE-*` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CineError {
    pub code: &'static str,
    pub message: String,
}

impl CineError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        CineError {
            code,
            message: message.into(),
        }
    }

    pub fn format(message: impl Into<String>) -> Self {
        Self::new("CINE-FORMAT", message)
    }
    pub fn range(message: impl Into<String>) -> Self {
        Self::new("CINE-RANGE", message)
    }
    pub fn source_kind(message: impl Into<String>) -> Self {
        Self::new("CINE-SOURCE-KIND", message)
    }
    pub fn source_format(message: impl Into<String>) -> Self {
        Self::new("CINE-SOURCE-FORMAT", message)
    }
    pub fn source_freeze(message: impl Into<String>) -> Self {
        Self::new("CINE-SOURCE-FREEZE", message)
    }
    pub fn camera_fov(message: impl Into<String>) -> Self {
        Self::new("CINE-CAMERA-FOV", message)
    }
    pub fn camera_volume(message: impl Into<String>) -> Self {
        Self::new("CINE-CAMERA-VOLUME", message)
    }
    pub fn camera_frame(message: impl Into<String>) -> Self {
        Self::new("CINE-CAMERA-FRAME", message)
    }
    pub fn cut_setup(message: impl Into<String>) -> Self {
        Self::new("CINE-CUT-SETUP", message)
    }
    pub fn slot_category(message: impl Into<String>) -> Self {
        Self::new("CINE-SLOT-CATEGORY", message)
    }
    pub fn slot_state(message: impl Into<String>) -> Self {
        Self::new("CINE-SLOT-STATE", message)
    }
    pub fn slot_state_required(message: impl Into<String>) -> Self {
        Self::new("CINE-SLOT-STATE-REQUIRED", message)
    }
    pub fn slot_frame(message: impl Into<String>) -> Self {
        Self::new("CINE-SLOT-FRAME", message)
    }
    pub fn slot_name(message: impl Into<String>) -> Self {
        Self::new("CINE-SLOT-NAME", message)
    }
    pub fn render(message: impl Into<String>) -> Self {
        Self::new("CINE-RENDER", message)
    }
    pub fn freeze_mismatch(message: impl Into<String>) -> Self {
        Self::new("CINE-FREEZE-MISMATCH", message)
    }
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new("CINE-LIMIT", message)
    }
}

impl fmt::Display for CineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CineError {}

pub type CineResult<T> = Result<T, CineError>;
