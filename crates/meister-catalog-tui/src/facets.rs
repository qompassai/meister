//! The facet model: three axes (genre, animation category,
//! language/framework stack) over the catalogue.
//!
//! The stack axis carries two sub-facets — stack class
//! (single vs hybrid) and language — because "which stack"
//! is asked both ways at selection time. Facet vocabularies
//! are DERIVED from the loaded entries (each value with its
//! entry count), never hard-coded: the facet panel shows
//! what the catalogue honestly holds, and a value no entry
//! carries does not appear.
//!
//! Match law: OR within an axis, AND across axes. An axis
//! with no selected values does not constrain.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::catalogue::{Catalogue, Entry};

/// The filter state. Serialisable: this struct, with the
/// selection, is the browse state the code surface and the
/// TUI share — neither surface holds state the other
/// cannot express.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Filter {
    pub genres: BTreeSet<String>,
    pub animation: BTreeSet<String>,
    pub stack_classes: BTreeSet<String>,
    pub languages: BTreeSet<String>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.genres.is_empty()
            && self.animation.is_empty()
            && self.stack_classes.is_empty()
            && self.languages.is_empty()
    }

    pub fn clear(&mut self) {
        self.genres.clear();
        self.animation.clear();
        self.stack_classes.clear();
        self.languages.clear();
    }

    /// Toggle one value in one axis set; returns true when
    /// the value is now selected.
    pub fn toggle(set: &mut BTreeSet<String>, value: &str) -> bool {
        if set.remove(value) {
            false
        } else {
            set.insert(value.to_string());
            true
        }
    }

    /// The match law: OR within an axis, AND across axes.
    pub fn matches(&self, entry: &Entry) -> bool {
        let genre_ok =
            self.genres.is_empty() || entry.genres.iter().any(|g| self.genres.contains(g));
        let animation_ok =
            self.animation.is_empty() || entry.animation.iter().any(|a| self.animation.contains(a));
        let class_ok = self.stack_classes.is_empty()
            || self.stack_classes.contains(entry.stack.class.as_str());
        let language_ok = self.languages.is_empty()
            || entry
                .stack
                .languages
                .iter()
                .any(|l| self.languages.contains(l));
        genre_ok && animation_ok && class_ok && language_ok
    }
}

/// The facet axes, in panel order. The stack axis is one
/// axis with two groups (class, then language).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Axis {
    Genre,
    Animation,
    StackClass,
    Language,
}

impl Axis {
    pub const ALL: [Axis; 4] = [
        Axis::Genre,
        Axis::Animation,
        Axis::StackClass,
        Axis::Language,
    ];

    pub fn title(&self) -> &'static str {
        match self {
            Axis::Genre => "Genre",
            Axis::Animation => "Animation",
            Axis::StackClass => "Stack class",
            Axis::Language => "Language",
        }
    }

    /// The value set of a filter this axis edits.
    pub fn set<'f>(&self, filter: &'f mut Filter) -> &'f mut BTreeSet<String> {
        match self {
            Axis::Genre => &mut filter.genres,
            Axis::Animation => &mut filter.animation,
            Axis::StackClass => &mut filter.stack_classes,
            Axis::Language => &mut filter.languages,
        }
    }
}

/// One facet value with the number of catalogue entries
/// carrying it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FacetValue {
    pub value: String,
    pub count: usize,
}

/// The derived facet vocabulary: per axis, the values the
/// catalogue actually carries, sorted by value, each with
/// its count over the WHOLE catalogue (not the filtered
/// view — the panel describes the catalogue, the list
/// describes the filter).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct FacetVocabulary {
    pub genres: Vec<FacetValue>,
    pub animation: Vec<FacetValue>,
    pub stack_classes: Vec<FacetValue>,
    pub languages: Vec<FacetValue>,
}

impl FacetVocabulary {
    pub fn of(&self, axis: Axis) -> &[FacetValue] {
        match axis {
            Axis::Genre => &self.genres,
            Axis::Animation => &self.animation,
            Axis::StackClass => &self.stack_classes,
            Axis::Language => &self.languages,
        }
    }
}

fn count<'a>(values: impl Iterator<Item = &'a str>) -> Vec<FacetValue> {
    let mut map: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for value in values {
        *map.entry(value.to_string()).or_insert(0) += 1;
    }
    map.into_iter()
        .map(|(value, count)| FacetValue { value, count })
        .collect()
}

/// Derive the facet vocabulary from a loaded catalogue.
pub fn vocabulary(catalogue: &Catalogue) -> FacetVocabulary {
    let entries = catalogue.entries();
    FacetVocabulary {
        genres: count(
            entries
                .iter()
                .flat_map(|e| e.genres.iter().map(String::as_str)),
        ),
        animation: count(
            entries
                .iter()
                .flat_map(|e| e.animation.iter().map(String::as_str)),
        ),
        stack_classes: count(entries.iter().map(|e| e.stack.class.as_str())),
        languages: count(
            entries
                .iter()
                .flat_map(|e| e.stack.languages.iter().map(String::as_str)),
        ),
    }
}

/// The entries a filter admits, in catalogue order.
pub fn visible<'c>(catalogue: &'c Catalogue, filter: &Filter) -> Vec<&'c Entry> {
    catalogue
        .entries()
        .iter()
        .filter(|e| filter.matches(e))
        .collect()
}
