//! The SFW game catalogue: typed entries, fail-closed loading.
//!
//! One JSON file per entry under `game-catalogue/` (schema
//! `meister-game-catalogue/1`). Loading validates every entry
//! against the estate vocabularies and the stack-class law
//! (a `single` stack names exactly one language, a `hybrid`
//! stack names two or more and says what the pairing is for).
//! Any defect fails the whole load: a partial catalogue is
//! never served, because a selection made from a silently
//! truncated catalogue is a wrong build configuration
//! delivered with confidence.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The catalogue entry schema this build reads.
pub const CATALOGUE_SCHEMA: &str = "meister-game-catalogue/1";

/// Genre vocabulary: the slugs of meister's README "Genre
/// categories" section. The facet vocabulary of the shipped
/// catalogue is derived from the entries; this list is the
/// law an entry's claims are checked against.
pub const GENRE_VOCABULARY: &[&str] = &[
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

/// Animation categories: the estate cross-medium list. An
/// entry declares the categories it honestly carries; an
/// empty list means the entry has no animation surface of
/// its own (content packs, hypertext), never "all of them".
pub const ANIMATION_VOCABULARY: &[&str] =
    &["2d", "3d", "live2d", "pixel_sprite", "cel", "composite"];

/// What an entry is: a worked title, a genre pack, or a
/// pipeline onto a foreign host.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Title,
    Pack,
    Pipeline,
}

impl EntryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EntryKind::Title => "title",
            EntryKind::Pack => "pack",
            EntryKind::Pipeline => "pipeline",
        }
    }
}

/// Single-language vs hybrid stack. The class is a claim the
/// loader checks against the language list, never a label an
/// entry may simply wear.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StackClass {
    Single,
    Hybrid,
}

impl StackClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            StackClass::Single => "single",
            StackClass::Hybrid => "hybrid",
        }
    }

    pub fn parse(text: &str) -> Option<StackClass> {
        match text {
            "single" => Some(StackClass::Single),
            "hybrid" => Some(StackClass::Hybrid),
            _ => None,
        }
    }
}

/// The language/framework stack an entry builds on.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Stack {
    pub class: StackClass,
    /// Language slugs, in the order the entry names them.
    pub languages: Vec<String>,
    /// Framework slug (`bevy`, `renpy`, `godot-dialogic`,
    /// `tweego`, `custom`, ...).
    pub framework: String,
    /// What the pairing is for. For a hybrid stack this is
    /// the load-bearing sentence; for a single stack it
    /// states what the one language carries.
    pub purpose: String,
    /// Where titles on this stack ship.
    pub targets: Vec<String>,
}

/// One catalogue entry.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Entry {
    pub schema: String,
    pub slug: String,
    pub title: String,
    pub kind: EntryKind,
    pub genres: Vec<String>,
    pub animation: Vec<String>,
    pub stack: Stack,
    /// `published`, `in_production`, or `available`.
    pub status: String,
    /// The meister pack slug, for `kind == Pack` entries
    /// (and only for them): the pack a project picks at
    /// scaffolding.
    pub pack: Option<String>,
    /// The repo or document of record the entry's claims
    /// rest on.
    pub source: String,
    pub summary: String,
}

/// A loaded, validated catalogue. Entries are held sorted by
/// slug so every derived view is deterministic.
#[derive(Clone, Debug, Default)]
pub struct Catalogue {
    entries: Vec<Entry>,
}

impl Catalogue {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, slug: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.slug == slug)
    }
}

/// Why a catalogue load failed. Every variant names the file
/// or entry at fault; the load is closed over all of them.
#[derive(Debug)]
pub enum CatalogueError {
    Io {
        path: PathBuf,
        message: String,
    },
    Parse {
        file: String,
        message: String,
    },
    Schema {
        file: String,
        message: String,
    },
    DuplicateSlug {
        slug: String,
    },
    UnknownGenre {
        slug: String,
        genre: String,
    },
    UnknownAnimation {
        slug: String,
        category: String,
    },
    MislabelledStack {
        slug: String,
        class: StackClass,
        languages: usize,
    },
    EmptyStack {
        slug: String,
    },
    PackSlugMismatch {
        slug: String,
        message: String,
    },
}

impl fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogueError::Io { path, message } => {
                write!(f, "catalogue io error at {}: {message}", path.display())
            }
            CatalogueError::Parse { file, message } => {
                write!(f, "catalogue entry {file} does not parse: {message}")
            }
            CatalogueError::Schema { file, message } => {
                write!(f, "catalogue entry {file}: {message}")
            }
            CatalogueError::DuplicateSlug { slug } => {
                write!(f, "duplicate catalogue slug `{slug}`")
            }
            CatalogueError::UnknownGenre { slug, genre } => {
                write!(f, "entry `{slug}` names unknown genre `{genre}`")
            }
            CatalogueError::UnknownAnimation { slug, category } => {
                write!(
                    f,
                    "entry `{slug}` names unknown animation category `{category}`"
                )
            }
            CatalogueError::MislabelledStack {
                slug,
                class,
                languages,
            } => write!(
                f,
                "entry `{slug}` is labelled {} but names {languages} language(s)",
                class.as_str()
            ),
            CatalogueError::EmptyStack { slug } => {
                write!(f, "entry `{slug}` names no languages")
            }
            CatalogueError::PackSlugMismatch { slug, message } => {
                write!(f, "entry `{slug}`: {message}")
            }
        }
    }
}

impl std::error::Error for CatalogueError {}

fn validate(entry: &Entry, file: &str) -> Result<(), CatalogueError> {
    if entry.schema != CATALOGUE_SCHEMA {
        return Err(CatalogueError::Schema {
            file: file.to_string(),
            message: format!(
                "schema is `{}`, this build reads `{CATALOGUE_SCHEMA}`",
                entry.schema
            ),
        });
    }
    for genre in &entry.genres {
        if !GENRE_VOCABULARY.contains(&genre.as_str()) {
            return Err(CatalogueError::UnknownGenre {
                slug: entry.slug.clone(),
                genre: genre.clone(),
            });
        }
    }
    for category in &entry.animation {
        if !ANIMATION_VOCABULARY.contains(&category.as_str()) {
            return Err(CatalogueError::UnknownAnimation {
                slug: entry.slug.clone(),
                category: category.clone(),
            });
        }
    }
    let languages = entry.stack.languages.len();
    if languages == 0 {
        return Err(CatalogueError::EmptyStack {
            slug: entry.slug.clone(),
        });
    }
    let honest = match entry.stack.class {
        StackClass::Single => languages == 1,
        StackClass::Hybrid => languages >= 2,
    };
    if !honest {
        return Err(CatalogueError::MislabelledStack {
            slug: entry.slug.clone(),
            class: entry.stack.class,
            languages,
        });
    }
    match (entry.kind, &entry.pack) {
        (EntryKind::Pack, None) => {
            return Err(CatalogueError::PackSlugMismatch {
                slug: entry.slug.clone(),
                message: "a pack entry must name its meister pack slug".to_string(),
            });
        }
        (EntryKind::Pack, Some(_)) => {}
        (_, Some(_)) => {
            return Err(CatalogueError::PackSlugMismatch {
                slug: entry.slug.clone(),
                message: "only a pack entry may name a pack slug".to_string(),
            });
        }
        (_, None) => {}
    }
    Ok(())
}

/// Load and validate every `*.json` entry in `dir`. Files are
/// read in file-name order and entries held sorted by slug,
/// so the same directory always yields the same catalogue.
pub fn load_catalogue(dir: &Path) -> Result<Catalogue, CatalogueError> {
    let read = std::fs::read_dir(dir).map_err(|e| CatalogueError::Io {
        path: dir.to_path_buf(),
        message: e.to_string(),
    })?;
    let mut files: Vec<PathBuf> = Vec::new();
    for item in read {
        let path = item
            .map_err(|e| CatalogueError::Io {
                path: dir.to_path_buf(),
                message: e.to_string(),
            })?
            .path();
        if path.extension().is_some_and(|ext| ext == "json") {
            files.push(path);
        }
    }
    files.sort();
    let mut entries: Vec<Entry> = Vec::new();
    let mut slugs: BTreeSet<String> = BTreeSet::new();
    for path in &files {
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = std::fs::read_to_string(path).map_err(|e| CatalogueError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
        let entry: Entry = serde_json::from_str(&text).map_err(|e| CatalogueError::Parse {
            file: file.clone(),
            message: e.to_string(),
        })?;
        validate(&entry, &file)?;
        if !slugs.insert(entry.slug.clone()) {
            return Err(CatalogueError::DuplicateSlug {
                slug: entry.slug.clone(),
            });
        }
        entries.push(entry);
    }
    entries.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(Catalogue { entries })
}
