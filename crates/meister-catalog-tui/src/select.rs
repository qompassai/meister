//! Selection: one entry plus the requirements the maker
//! brings to it, composed into a build configuration
//! (`meister-build-config/1`) that meister's scaffolding
//! consumes — the entry, its stack, its categories, and the
//! pack a project picks at creation when the entry is one.
//!
//! A selection whose requirements the entry does not meet
//! is REFUSED with a typed reason. Nothing is clamped,
//! substituted, or silently dropped: a build configuration
//! that does not describe the entry it names is worse than
//! no configuration.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::catalogue::{Catalogue, EntryKind, Stack, StackClass};
use crate::facets::Filter;

/// The build-configuration schema this build emits.
pub const BUILD_CONFIG_SCHEMA: &str = "meister-build-config/1";

/// A selection: an entry slug plus requirements. Every
/// requirement is optional; an unmet requirement refuses
/// the selection whole. Serialisable — this is the state
/// the code surface sends and the TUI produces.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Selection {
    pub slug: String,
    /// Animation categories the build must carry.
    #[serde(default)]
    pub require_animation: Vec<String>,
    /// The stack class the build must be, when the maker
    /// has already decided single vs hybrid.
    #[serde(default)]
    pub require_stack_class: Option<StackClass>,
    /// Targets the build must ship to.
    #[serde(default)]
    pub require_targets: Vec<String>,
}

/// The browse state as one serialisable artefact: the
/// filter in force and the selection made under it. The
/// TUI and the line mode read and write the same shape.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BrowseState {
    pub filter: Filter,
    pub selection: Option<Selection>,
}

/// The emitted build configuration: everything meister's
/// project scaffolding needs to start the title — which
/// entry, which stack, which categories, which pack.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BuildConfig {
    pub schema: String,
    pub slug: String,
    pub title: String,
    pub kind: EntryKind,
    pub genres: Vec<String>,
    pub animation: Vec<String>,
    pub stack: Stack,
    /// The meister pack slug to pick at scaffolding, when
    /// the entry carries one.
    pub pack: Option<String>,
    /// The catalogue entry's source of record, carried so
    /// the configuration stays traceable to its claims.
    pub source: String,
}

/// Why a selection was refused. Typed, so a caller (or the
/// TUI) can show exactly which requirement failed and what
/// the entry actually offers.
#[derive(Debug)]
pub enum SelectError {
    EntryNotFound {
        slug: String,
    },
    AnimationNotOffered {
        slug: String,
        requested: String,
        offered: Vec<String>,
    },
    StackClassMismatch {
        slug: String,
        requested: StackClass,
        actual: StackClass,
    },
    TargetNotOffered {
        slug: String,
        requested: String,
        offered: Vec<String>,
    },
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelectError::EntryNotFound { slug } => {
                write!(f, "no catalogue entry named `{slug}`")
            }
            SelectError::AnimationNotOffered {
                slug,
                requested,
                offered,
            } => write!(
                f,
                "entry `{slug}` does not offer animation category `{requested}` (offers: {})",
                offered.join(", ")
            ),
            SelectError::StackClassMismatch {
                slug,
                requested,
                actual,
            } => write!(
                f,
                "entry `{slug}` is a {} stack, not {}",
                actual.as_str(),
                requested.as_str()
            ),
            SelectError::TargetNotOffered {
                slug,
                requested,
                offered,
            } => write!(
                f,
                "entry `{slug}` does not ship to target `{requested}` (ships to: {})",
                offered.join(", ")
            ),
        }
    }
}

impl std::error::Error for SelectError {}

/// Compose a selection into a build configuration, or
/// refuse it whole with the typed reason.
pub fn select(catalogue: &Catalogue, selection: &Selection) -> Result<BuildConfig, SelectError> {
    let entry = catalogue
        .get(&selection.slug)
        .ok_or_else(|| SelectError::EntryNotFound {
            slug: selection.slug.clone(),
        })?;
    for category in &selection.require_animation {
        if !entry.animation.contains(category) {
            return Err(SelectError::AnimationNotOffered {
                slug: entry.slug.clone(),
                requested: category.clone(),
                offered: entry.animation.clone(),
            });
        }
    }
    if let Some(class) = selection.require_stack_class
        && class != entry.stack.class
    {
        return Err(SelectError::StackClassMismatch {
            slug: entry.slug.clone(),
            requested: class,
            actual: entry.stack.class,
        });
    }
    for target in &selection.require_targets {
        if !entry.stack.targets.contains(target) {
            return Err(SelectError::TargetNotOffered {
                slug: entry.slug.clone(),
                requested: target.clone(),
                offered: entry.stack.targets.clone(),
            });
        }
    }
    Ok(BuildConfig {
        schema: BUILD_CONFIG_SCHEMA.to_string(),
        slug: entry.slug.clone(),
        title: entry.title.clone(),
        kind: entry.kind,
        genres: entry.genres.clone(),
        animation: entry.animation.clone(),
        stack: entry.stack.clone(),
        pack: entry.pack.clone(),
        source: entry.source.clone(),
    })
}
