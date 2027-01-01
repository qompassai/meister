//! Group 11: the UI reference corpus.
//!
//! A searchable corpus of game UI screens, kept as design reference
//! for the titles meister authors: sets of screens (one set per game
//! or scaffold), each screen classified by exactly one type from a
//! closed taxonomy, each set carrying the facets a search can filter
//! on (style, genre, platform, stack class, view). The corpus is a
//! sibling record family beside the project dirs: one document,
//! `<store root>/uiref.json` (format `meister-uiref/1`). Reads never
//! write; when no corpus file exists yet the reads serve the seed
//! corpus embedded from the tree (`uiref.json` at the crate root),
//! and the first enrolment writes the file (seed plus the new set)
//! through the store's `mutate` pattern, so a refused enrolment
//! leaves the corpus byte-identical.
//!
//! Media is address-only: a screen or clip names the SHA-256 of its
//! canonical record, and its resolution addresses are derived from
//! that hash, never stored. Nothing here hosts, generates, or
//! transcodes media; `media_present` reports honestly whether the
//! addressed file exists under the store root's `uiref-media/`
//! directory, and the estate seed ships records only, so its
//! addresses resolve to no file.
//!
//! Argument discipline (the uiref tools' own rule, stricter than
//! the server's general habit): an argument the tool does not
//! declare is refused by name with the accepted set, and a
//! wrong-typed argument is refused by name. Enrolment extends the
//! same rule to the fields of the set, screen, and clip records.
//!
//! Bounds: at most [`SETS_MAX`] sets, [`SCREENS_PER_SET_MAX`]
//! screens per set, [`SCREENS_TOTAL_MAX`] screens in the corpus;
//! search pages are bounded by [`LIMIT_MAX`]. Error codes:
//! `uiref_unknown_argument`, `uiref_invalid_argument`,
//! `uiref_unknown_set`, `uiref_unknown_screen`, `uiref_set_invalid`,
//! `uiref_set_duplicate`, `uiref_screen_duplicate`,
//! `uiref_type_unknown`, `uiref_facet_invalid`,
//! `generated_with_required`, `uiref_clip_source_unknown`,
//! `uiref_media_hash_invalid`, `uiref_colour_invalid`,
//! `uiref_corpus_full`, `uiref_corpus_invalid`,
//! `uiref_taxonomy_invalid`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Map, Value, json};

use crate::store::{Planned, Store, StoreError, StoreResult, read_json_file, valid_id};

/// The corpus document format this module reads and writes.
const UIREF_FORMAT: &str = "meister-uiref/1";
/// The taxonomy document format (crate-root `uiref-taxonomy.json`).
const TAXONOMY_FORMAT: &str = "meister-uiref-taxonomy/1";
/// The seed corpus, embedded from the crate root; served when no
/// corpus file exists under the store root yet.
const SEED_JSON: &str = include_str!("../uiref.json");
/// The type taxonomy, embedded from the crate root.
const TAXONOMY_JSON: &str = include_str!("../uiref-taxonomy.json");
/// The licence line every uiref answer carries.
const LICENCE: &str = "UI reference corpus: estate-owned screens recorded for design \
    reference, each with its generating tool named. Meister is Apache-2.0.";

const SETS_MAX: usize = 512;
const SCREENS_PER_SET_MAX: usize = 32;
const SCREENS_TOTAL_MAX: usize = 8192;
const LIST_PER_SET_MAX: usize = 8;
const TITLE_MAX_CHARS: usize = 200;
const LABEL_MAX_CHARS: usize = 200;
const TEXT_MAX_CHARS: usize = 500;
const QUERY_MAX_CHARS: usize = 200;
const TOOL_NAME_MAX_CHARS: usize = 100;
const VERSION_MAX_CHARS: usize = 50;
const CLIP_SECONDS_MAX: u64 = 600;
const LIMIT_DEFAULT: usize = 20;
const LIMIT_MAX: usize = 100;
/// A facet value with no close match gets no invented suggestion:
/// edit distance at most this, or a prefix/substring relation.
const SUGGEST_MAX_DISTANCE: usize = 2;

// ---- taxonomy ----

struct TypeDef {
    key: String,
    label: String,
}

struct Category {
    key: String,
    label: String,
    types: Vec<TypeDef>,
}

struct Taxonomy {
    categories: Vec<Category>,
    /// Type key -> owning category key (derived, never stored).
    type_category: BTreeMap<String, String>,
    /// Facet name -> its closed value list, in declared order.
    facets: Vec<(String, Vec<String>)>,
}

impl Taxonomy {
    fn facet_values(&self, facet: &str) -> Option<&[String]> {
        self.facets
            .iter()
            .find(|(name, _)| name == facet)
            .map(|(_, values)| values.as_slice())
    }

    fn type_keys(&self) -> Vec<&str> {
        self.categories
            .iter()
            .flat_map(|c| c.types.iter().map(|t| t.key.as_str()))
            .collect()
    }

    fn category_keys(&self) -> Vec<&str> {
        self.categories.iter().map(|c| c.key.as_str()).collect()
    }
}

fn taxonomy() -> StoreResult<&'static Taxonomy> {
    static TAXONOMY: OnceLock<Result<Taxonomy, String>> = OnceLock::new();
    match TAXONOMY.get_or_init(|| parse_taxonomy(TAXONOMY_JSON)) {
        Ok(tax) => Ok(tax),
        Err(message) => Err(StoreError::new(
            "uiref_taxonomy_invalid",
            message.clone(),
        )),
    }
}

fn tax_err(message: impl Into<String>) -> String {
    message.into()
}

fn parse_taxonomy(text: &str) -> Result<Taxonomy, String> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| tax_err(format!("taxonomy does not parse: {e}")))?;
    if doc.get("format").and_then(Value::as_str) != Some(TAXONOMY_FORMAT) {
        return Err(tax_err(format!("taxonomy format is not {TAXONOMY_FORMAT}")));
    }
    let mut categories = Vec::new();
    let mut type_category = BTreeMap::new();
    let raw_categories = doc
        .get("categories")
        .and_then(Value::as_array)
        .ok_or_else(|| tax_err("taxonomy carries no categories"))?;
    if raw_categories.is_empty() || raw_categories.len() > 16 {
        return Err(tax_err("taxonomy category count out of bounds"));
    }
    for raw in raw_categories {
        let key = raw
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| tax_err("a taxonomy category has no key"))?
            .to_string();
        let label = raw
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| tax_err("a taxonomy category has no label"))?
            .to_string();
        let mut types = Vec::new();
        for raw_type in raw
            .get("types")
            .and_then(Value::as_array)
            .ok_or_else(|| tax_err("a taxonomy category has no types"))?
        {
            let type_key = raw_type
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| tax_err("a taxonomy type has no key"))?
                .to_string();
            let type_label = raw_type
                .get("label")
                .and_then(Value::as_str)
                .ok_or_else(|| tax_err("a taxonomy type has no label"))?
                .to_string();
            if type_category.insert(type_key.clone(), key.clone()).is_some() {
                return Err(tax_err(format!(
                    "taxonomy type {type_key:?} appears in two categories"
                )));
            }
            types.push(TypeDef {
                key: type_key,
                label: type_label,
            });
        }
        if types.is_empty() {
            return Err(tax_err("a taxonomy category has no types"));
        }
        categories.push(Category { key, label, types });
    }
    let mut facets = Vec::new();
    let raw_facets = doc
        .get("facets")
        .and_then(Value::as_object)
        .ok_or_else(|| tax_err("taxonomy carries no facets"))?;
    for (name, values) in raw_facets {
        let list: Vec<String> = values
            .as_array()
            .ok_or_else(|| tax_err("a taxonomy facet is not a list"))?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| tax_err("a taxonomy facet value is not a string"))
            })
            .collect::<Result<_, _>>()?;
        if list.is_empty() || list.len() > 64 {
            return Err(tax_err("a taxonomy facet list is out of bounds"));
        }
        facets.push((name.clone(), list));
    }
    Ok(Taxonomy {
        categories,
        type_category,
        facets,
    })
}

// ---- corpus ----

fn corpus_path(store: &Store) -> PathBuf {
    store.root().join("uiref.json")
}

/// The corpus document: the file under the store root when one
/// exists, the embedded seed otherwise. Reads never write.
fn load_corpus(store: &Store) -> StoreResult<Value> {
    match read_json_file(&corpus_path(store))? {
        Some(doc) => check_corpus(doc),
        None => {
            let doc: Value = serde_json::from_str(SEED_JSON).map_err(|e| {
                StoreError::new(
                    "uiref_corpus_invalid",
                    format!("the embedded seed corpus does not parse: {e}"),
                )
            })?;
            check_corpus(doc)
        }
    }
}

fn check_corpus(doc: Value) -> StoreResult<Value> {
    if doc.get("format").and_then(Value::as_str) != Some(UIREF_FORMAT) {
        return Err(StoreError::new(
            "uiref_corpus_invalid",
            format!("corpus format is not {UIREF_FORMAT}"),
        ));
    }
    if !doc.get("sets").is_some_and(Value::is_array) {
        return Err(StoreError::new(
            "uiref_corpus_invalid",
            "corpus carries no sets list",
        ));
    }
    Ok(doc)
}

fn sets_of(corpus: &Value) -> &[Value] {
    corpus
        .get("sets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn find_set<'a>(corpus: &'a Value, slug: &str) -> Option<&'a Value> {
    sets_of(corpus)
        .iter()
        .find(|set| set.get("slug").and_then(Value::as_str) == Some(slug))
}

fn str_field<'a>(record: &'a Value, field: &str) -> &'a str {
    record.get(field).and_then(Value::as_str).unwrap_or("")
}

fn list_field<'a>(record: &'a Value, field: &str) -> &'a [Value] {
    record
        .get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn list_contains(record: &Value, field: &str, value: &str) -> bool {
    list_field(record, field)
        .iter()
        .any(|item| item.as_str() == Some(value))
}

fn screen_count(corpus: &Value) -> usize {
    sets_of(corpus)
        .iter()
        .map(|set| list_field(set, "screens").len())
        .sum()
}

// ---- argument discipline ----

/// Refuse any argument outside the accepted set, by name. The
/// uiref tools' own discipline (see the module docs).
fn strict_args(args: &Value, accepted: &[&str]) -> StoreResult<()> {
    let Some(obj) = args.as_object() else {
        return Err(StoreError::new(
            "uiref_invalid_argument",
            "arguments must be a JSON object",
        ));
    };
    let mut names: Vec<&str> = accepted.to_vec();
    names.sort_unstable();
    for key in obj.keys() {
        if !accepted.contains(&key.as_str()) {
            return Err(StoreError::new(
                "uiref_unknown_argument",
                format!(
                    "unknown argument: {key} (accepted: {})",
                    names.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

fn opt_string(args: &Value, key: &str) -> StoreResult<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            if text.chars().count() > QUERY_MAX_CHARS {
                return Err(StoreError::new(
                    "uiref_invalid_argument",
                    format!("argument {key} exceeds {QUERY_MAX_CHARS} chars"),
                ));
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err(StoreError::new(
            "uiref_invalid_argument",
            format!("argument {key} must be a string"),
        )),
    }
}

fn req_string(args: &Value, key: &str) -> StoreResult<String> {
    opt_string(args, key)?.ok_or_else(|| {
        StoreError::new(
            "uiref_invalid_argument",
            format!("argument {key} is required"),
        )
    })
}

fn opt_bool(args: &Value, key: &str) -> StoreResult<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(StoreError::new(
            "uiref_invalid_argument",
            format!("argument {key} must be a boolean"),
        )),
    }
}

fn opt_count(args: &Value, key: &str) -> StoreResult<Option<usize>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| {
                StoreError::new(
                    "uiref_invalid_argument",
                    format!("argument {key} must be a non-negative integer"),
                )
            }),
    }
}

fn opt_string_list(args: &Value, key: &str) -> StoreResult<Vec<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(StoreError::new(
                        "uiref_invalid_argument",
                        format!("argument {key} must be a list of strings"),
                    ));
                };
                if text.chars().count() > QUERY_MAX_CHARS {
                    return Err(StoreError::new(
                        "uiref_invalid_argument",
                        format!("argument {key} exceeds {QUERY_MAX_CHARS} chars"),
                    ));
                }
                out.push(text.to_string());
            }
            Ok(out)
        }
        Some(Value::String(text)) => Ok(vec![text.clone()]),
        Some(_) => Err(StoreError::new(
            "uiref_invalid_argument",
            format!("argument {key} must be a list of strings"),
        )),
    }
}

fn page_args(args: &Value) -> StoreResult<(usize, usize)> {
    let limit = opt_count(args, "limit")?
        .unwrap_or(LIMIT_DEFAULT)
        .clamp(1, LIMIT_MAX);
    let offset = opt_count(args, "offset")?.unwrap_or(0);
    Ok((limit, offset))
}

// ---- facets and did-you-mean ----

fn fold(text: &str) -> String {
    text.to_lowercase()
}

/// Two-row Levenshtein over chars; inputs are facet values, bounded
/// by the argument checks before this is reached.
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(curr[j] + 1);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

/// The closest closed-list value for an unrecognised one, when one
/// is genuinely close: folded edit distance at most
/// [`SUGGEST_MAX_DISTANCE`], or a prefix/substring relation. No
/// close match, no suggestion — nothing is invented.
fn suggest(values: &[String], value: &str) -> Option<String> {
    let folded = fold(value);
    let mut best: Option<(usize, &String)> = None;
    for candidate in values {
        let folded_candidate = fold(candidate);
        let distance = levenshtein(&folded, &folded_candidate);
        let related = folded.starts_with(&folded_candidate)
            || folded_candidate.starts_with(&folded)
            || folded.contains(&folded_candidate)
            || folded_candidate.contains(&folded);
        if distance <= SUGGEST_MAX_DISTANCE || related {
            let score = if related { distance.min(1) } else { distance };
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, candidate));
            }
        }
    }
    best.map(|(_, candidate)| candidate.clone())
}

/// Collected facet outcome for one search: the values that were
/// understood (canonical closed-list spellings) and the report of
/// the ones that were not.
#[derive(Default)]
struct FacetOutcome {
    understood: Vec<String>,
    not_understood: Vec<String>,
    did_you_mean: Map<String, Value>,
}

fn check_facet(tax: &Taxonomy, facet: &str, value: &str, outcome: &mut FacetOutcome) {
    let values = tax.facet_values(facet).unwrap_or(&[]);
    if let Some(canonical) = values.iter().find(|v| fold(v.as_str()) == fold(value)) {
        outcome.understood.push(canonical.clone());
    } else {
        outcome
            .not_understood
            .push(format!("{facet} \"{value}\""));
        if let Some(guess) = suggest(values, value) {
            outcome
                .did_you_mean
                .insert(value.to_string(), Value::String(guess));
        }
    }
}

fn check_types(tax: &Taxonomy, values: &[String], outcome: &mut FacetOutcome) {
    let keys: Vec<String> = tax.type_keys().into_iter().map(str::to_string).collect();
    for value in values {
        if let Some(canonical) = keys.iter().find(|k| fold(k.as_str()) == fold(value)) {
            outcome.understood.push(canonical.clone());
        } else {
            outcome
                .not_understood
                .push(format!("type \"{value}\""));
            if let Some(guess) = suggest(&keys, value) {
                outcome
                    .did_you_mean
                    .insert(value.to_string(), Value::String(guess));
            }
        }
    }
}

fn check_categories(tax: &Taxonomy, value: &str, outcome: &mut FacetOutcome) {
    let keys: Vec<String> = tax
        .category_keys()
        .into_iter()
        .map(str::to_string)
        .collect();
    if let Some(canonical) = keys.iter().find(|k| fold(k.as_str()) == fold(value)) {
        outcome.understood.push(canonical.clone());
    } else {
        outcome
            .not_understood
            .push(format!("category \"{value}\""));
        if let Some(guess) = suggest(&keys, value) {
            outcome
                .did_you_mean
                .insert(value.to_string(), Value::String(guess));
        }
    }
}

fn search_envelope(
    total_key: &str,
    total: usize,
    limit: usize,
    offset: usize,
    results: Vec<Value>,
    outcome: FacetOutcome,
) -> Value {
    let has_not_understood = !outcome.not_understood.is_empty();
    let mut body = json!({
        total_key: total,
        "limit": limit,
        "offset": offset,
        "results": results,
        "not_understood": outcome.not_understood,
        "did_you_mean": outcome.did_you_mean,
        "licence": LICENCE,
    });
    if has_not_understood {
        body["hint"] = json!(
            "some values were not understood and were excluded from the search; \
             see not_understood and did_you_mean"
        );
    }
    body
}

fn matches_query(haystacks: &[&str], query: Option<&str>) -> bool {
    let Some(query) = query else {
        return true;
    };
    let needle = fold(query.trim());
    if needle.is_empty() {
        return true;
    }
    haystacks.iter().any(|text| fold(*text).contains(&needle))
}

// ---- media addresses ----

fn still_addresses(hash: &str) -> Value {
    json!({
        "1920": format!("uiref-media/{hash}-1920.webp"),
        "960": format!("uiref-media/{hash}-960.webp"),
        "480": format!("uiref-media/{hash}-480.webp"),
    })
}

fn clip_addresses(hash: &str) -> Value {
    json!({
        "1080": format!("uiref-media/{hash}-1080.mp4"),
        "720": format!("uiref-media/{hash}-720.mp4"),
        "480": format!("uiref-media/{hash}-480.mp4"),
        "poster": format!("uiref-media/{hash}-poster.webp"),
    })
}

fn media_present(root: &Path, address: &str) -> bool {
    root.join(address).is_file()
}

// ---- record shapes ----

fn screen_summary(root: &Path, tax: &Taxonomy, set: &Value, screen: &Value) -> Value {
    let hash = str_field(screen, "media_hash");
    let addresses = still_addresses(hash);
    let present = addresses
        .get("1920")
        .and_then(Value::as_str)
        .is_some_and(|addr| media_present(root, addr));
    json!({
        "set": str_field(set, "slug"),
        "slug": str_field(screen, "slug"),
        "type": str_field(screen, "type"),
        "category": tax.type_category.get(str_field(screen, "type")).cloned().unwrap_or_default(),
        "label": str_field(screen, "label"),
        "media": addresses,
        "media_present": present,
        "generated_with": screen.get("generated_with").cloned().unwrap_or(Value::Null),
    })
}

fn clip_body(root: &Path, clip: &Value) -> Value {
    let hash = str_field(clip, "media_hash");
    let addresses = clip_addresses(hash);
    let present = addresses
        .get("1080")
        .and_then(Value::as_str)
        .is_some_and(|addr| media_present(root, addr));
    json!({
        "source_screen": str_field(clip, "source_screen"),
        "seconds": clip.get("seconds").cloned().unwrap_or(Value::Null),
        "has_sound": clip.get("has_sound").cloned().unwrap_or(Value::Null),
        "media": addresses,
        "media_present": present,
        "generated_with": clip.get("generated_with").cloned().unwrap_or(Value::Null),
    })
}

fn set_summary(root: &Path, set: &Value) -> Value {
    let screens = list_field(set, "screens");
    let strip = screens.first().map(|first| {
        json!({"strip": format!(
            "uiref-media/{}-strip.webp",
            str_field(first, "media_hash")
        )})
    });
    json!({
        "slug": str_field(set, "slug"),
        "title": str_field(set, "title"),
        "project": set.get("project").cloned().unwrap_or(Value::Null),
        "style": str_field(set, "style"),
        "genres": set.get("genres").cloned().unwrap_or(json!([])),
        "platforms": set.get("platforms").cloned().unwrap_or(json!([])),
        "stack_class": str_field(set, "stack_class"),
        "view": str_field(set, "view"),
        "look": str_field(set, "look"),
        "avg_colour": set.get("avg_colour").cloned().unwrap_or(Value::Null),
        "screen_count": screens.len(),
        "has_video": set.get("clip").is_some_and(|clip| !clip.is_null()),
        "media": strip.unwrap_or(Value::Null),
    })
}

fn set_full(root: &Path, tax: &Taxonomy, set: &Value) -> Value {
    let mut body = set_summary(root, set);
    let screens: Vec<Value> = list_field(set, "screens")
        .iter()
        .map(|screen| screen_summary(root, tax, set, screen))
        .collect();
    body["screens"] = json!(screens);
    body["clip"] = match set.get("clip") {
        Some(clip) if !clip.is_null() => clip_body(root, clip),
        _ => Value::Null,
    };
    body["licence"] = json!(LICENCE);
    body
}

// ---- tools ----

/// `meister_uiref_list_types`: the taxonomy (categories, types,
/// facets) plus the live corpus counts.
pub fn list_types(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(args, &[])?;
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let categories: Vec<Value> = tax
        .categories
        .iter()
        .map(|category| {
            json!({
                "key": category.key,
                "label": category.label,
                "types": category.types.iter()
                    .map(|t| json!({"key": t.key, "label": t.label}))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut facets = Map::new();
    for (name, values) in &tax.facets {
        facets.insert(name.clone(), json!(values));
    }
    Ok(json!({
        "format": TAXONOMY_FORMAT,
        "categories": categories,
        "facets": facets,
        "counts": {
            "sets": sets_of(&corpus).len(),
            "screens": screen_count(&corpus),
            "sets_with_video": sets_of(&corpus).iter()
                .filter(|set| set.get("clip").is_some_and(|clip| !clip.is_null()))
                .count(),
        },
        "licence": LICENCE,
    }))
}

/// `meister_uiref_search_sets`: folded free-text query plus
/// conjunctive facet filters over the set records.
pub fn search_sets(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(
        args,
        &[
            "query",
            "style",
            "genre",
            "platform",
            "view",
            "stack_class",
            "has_video",
            "limit",
            "offset",
        ],
    )?;
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let query = opt_string(args, "query")?;
    let has_video = opt_bool(args, "has_video")?;
    let (limit, offset) = page_args(args)?;
    let mut singles: Vec<(&str, FacetOutcome)> = Vec::new();
    for facet in ["style", "view", "stack_class"] {
        let mut outcome = FacetOutcome::default();
        if let Some(value) = opt_string(args, facet)? {
            check_facet(tax, facet, &value, &mut outcome);
        }
        singles.push((facet, outcome));
    }
    let mut genre_outcome = FacetOutcome::default();
    if let Some(value) = opt_string(args, "genre")? {
        check_facet(tax, "genre", &value, &mut genre_outcome);
    }
    let mut platform_outcome = FacetOutcome::default();
    if let Some(value) = opt_string(args, "platform")? {
        check_facet(tax, "platform", &value, &mut platform_outcome);
    }
    let mut merged = FacetOutcome::default();
    for (_, outcome) in &singles {
        merged.not_understood.extend(outcome.not_understood.iter().cloned());
        for (key, value) in &outcome.did_you_mean {
            merged.did_you_mean.insert(key.clone(), value.clone());
        }
    }
    for outcome in [&genre_outcome, &platform_outcome] {
        merged.not_understood.extend(outcome.not_understood.iter().cloned());
        for (key, value) in &outcome.did_you_mean {
            merged.did_you_mean.insert(key.clone(), value.clone());
        }
    }
    fn single_filter<'a>(
        singles: &'a [(&str, FacetOutcome)],
        facet: &str,
    ) -> Option<&'a str> {
        singles
            .iter()
            .find(|(name, _)| *name == facet)
            .and_then(|(_, outcome)| outcome.understood.first())
            .map(String::as_str)
    }
    let mut matched: Vec<&Value> = Vec::new();
    for set in sets_of(&corpus) {
        if !matches_query(
            &[
                str_field(set, "title"),
                str_field(set, "look"),
                str_field(set, "slug"),
            ],
            query.as_deref(),
        ) {
            continue;
        }
        if let Some(want) = single_filter(&singles, "style")
            && str_field(set, "style") != want
        {
            continue;
        }
        if let Some(want) = single_filter(&singles, "view")
            && str_field(set, "view") != want
        {
            continue;
        }
        if let Some(want) = single_filter(&singles, "stack_class")
            && str_field(set, "stack_class") != want
        {
            continue;
        }
        if let Some(want) = genre_outcome.understood.first()
            && !list_contains(set, "genres", want)
        {
            continue;
        }
        if let Some(want) = platform_outcome.understood.first()
            && !list_contains(set, "platforms", want)
        {
            continue;
        }
        if let Some(want) = has_video
            && set.get("clip").is_some_and(|clip| !clip.is_null()) != want
        {
            continue;
        }
        matched.push(set);
    }
    let total = matched.len();
    let root = store.root().to_path_buf();
    let results: Vec<Value> = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|set| set_summary(&root, set))
        .collect();
    Ok(search_envelope(
        "total_sets",
        total,
        limit,
        offset,
        results,
        merged,
    ))
}

/// `meister_uiref_search_screens`: folded free-text query plus
/// type/category/facet filters over every screen in the corpus.
pub fn search_screens(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(
        args,
        &[
            "query",
            "type",
            "category",
            "style",
            "genre",
            "limit",
            "offset",
        ],
    )?;
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let query = opt_string(args, "query")?;
    let (limit, offset) = page_args(args)?;
    let mut type_outcome = FacetOutcome::default();
    let type_values = opt_string_list(args, "type")?;
    check_types(tax, &type_values, &mut type_outcome);
    let mut category_outcome = FacetOutcome::default();
    if let Some(value) = opt_string(args, "category")? {
        check_categories(tax, &value, &mut category_outcome);
    }
    let mut style_outcome = FacetOutcome::default();
    if let Some(value) = opt_string(args, "style")? {
        check_facet(tax, "style", &value, &mut style_outcome);
    }
    let mut genre_outcome = FacetOutcome::default();
    if let Some(value) = opt_string(args, "genre")? {
        check_facet(tax, "genre", &value, &mut genre_outcome);
    }
    let mut merged = FacetOutcome::default();
    for outcome in [
        &type_outcome,
        &category_outcome,
        &style_outcome,
        &genre_outcome,
    ] {
        merged.not_understood.extend(outcome.not_understood.iter().cloned());
        for (key, value) in &outcome.did_you_mean {
            merged.did_you_mean.insert(key.clone(), value.clone());
        }
    }
    let root = store.root().to_path_buf();
    let mut matched: Vec<Value> = Vec::new();
    for set in sets_of(&corpus) {
        if let Some(want) = style_outcome.understood.first()
            && str_field(set, "style") != want.as_str()
        {
            continue;
        }
        if let Some(want) = genre_outcome.understood.first()
            && !list_contains(set, "genres", want)
        {
            continue;
        }
        for screen in list_field(set, "screens") {
            if !type_outcome.understood.is_empty()
                && !type_outcome
                    .understood
                    .iter()
                    .any(|t| t.as_str() == str_field(screen, "type"))
            {
                continue;
            }
            if let Some(want) = category_outcome.understood.first()
                && tax
                    .type_category
                    .get(str_field(screen, "type"))
                    .map(String::as_str)
                    != Some(want.as_str())
            {
                continue;
            }
            if !matches_query(
                &[
                    str_field(screen, "label"),
                    str_field(screen, "slug"),
                    str_field(set, "title"),
                ],
                query.as_deref(),
            ) {
                continue;
            }
            matched.push(screen_summary(&root, tax, set, screen));
        }
    }
    let total = matched.len();
    let results: Vec<Value> = matched.into_iter().skip(offset).take(limit).collect();
    Ok(search_envelope(
        "total_screens",
        total,
        limit,
        offset,
        results,
        merged,
    ))
}

/// `meister_uiref_get_set`: one set in full.
pub fn get_set(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(args, &["set"])?;
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let slug = req_string(args, "set")?;
    let set = find_set(&corpus, &slug).ok_or_else(|| {
        StoreError::new("uiref_unknown_set", format!("no uiref set named {slug:?}"))
    })?;
    Ok(set_full(store.root(), tax, set))
}

/// `meister_uiref_get_screen`: one screen in full.
pub fn get_screen(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(args, &["set", "screen"])?;
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let set_slug = req_string(args, "set")?;
    let screen_slug = req_string(args, "screen")?;
    let set = find_set(&corpus, &set_slug).ok_or_else(|| {
        StoreError::new(
            "uiref_unknown_set",
            format!("no uiref set named {set_slug:?}"),
        )
    })?;
    let screen = list_field(set, "screens")
        .iter()
        .find(|screen| str_field(screen, "slug") == screen_slug)
        .ok_or_else(|| {
            StoreError::new(
                "uiref_unknown_screen",
                format!("set {set_slug:?} has no screen named {screen_slug:?}"),
            )
        })?;
    let mut body = screen_summary(store.root(), tax, set, screen);
    body["licence"] = json!(LICENCE);
    Ok(body)
}

// ---- enrolment ----

const SET_FIELDS: &[&str] = &[
    "slug",
    "title",
    "project",
    "style",
    "genres",
    "platforms",
    "stack_class",
    "view",
    "look",
    "avg_colour",
    "clip",
    "screens",
];
const SCREEN_FIELDS: &[&str] = &["slug", "type", "label", "media_hash", "generated_with"];
const CLIP_FIELDS: &[&str] = &[
    "source_screen",
    "media_hash",
    "seconds",
    "has_sound",
    "generated_with",
];

fn set_invalid(message: impl Into<String>) -> StoreError {
    StoreError::new("uiref_set_invalid", message)
}

fn check_record_keys(record: &Value, accepted: &[&str], what: &str) -> StoreResult<()> {
    let Some(obj) = record.as_object() else {
        return Err(set_invalid(format!("the {what} record must be an object")));
    };
    let mut names: Vec<&str> = accepted.to_vec();
    names.sort_unstable();
    for key in obj.keys() {
        if !accepted.contains(&key.as_str()) {
            return Err(set_invalid(format!(
                "unknown {what} field: {key} (accepted: {})",
                names.join(", ")
            )));
        }
    }
    Ok(())
}

fn rec_string(record: &Value, field: &str, max_chars: usize, what: &str) -> StoreResult<String> {
    let Some(text) = record.get(field).and_then(Value::as_str) else {
        return Err(set_invalid(format!("{what} field {field} must be a string")));
    };
    if text.chars().count() > max_chars {
        return Err(set_invalid(format!(
            "{what} field {field} exceeds {max_chars} chars"
        )));
    }
    Ok(text.to_string())
}

fn rec_id(record: &Value, field: &str, what: &str) -> StoreResult<String> {
    let raw = rec_string(record, field, TEXT_MAX_CHARS, what)?;
    valid_id(&raw).map_err(|e| set_invalid(e.message))
}

fn facet_member(tax: &Taxonomy, facet: &str, value: &str) -> StoreResult<String> {
    let values = tax.facet_values(facet).unwrap_or(&[]);
    if values.iter().any(|v| v == value) {
        Ok(value.to_string())
    } else {
        Err(StoreError::new(
            "uiref_facet_invalid",
            format!(
                "{facet} value {value:?} is not one of: {}",
                values.join(", ")
            ),
        ))
    }
}

fn rec_facet_list(
    tax: &Taxonomy,
    record: &Value,
    field: &str,
    facet: &str,
) -> StoreResult<Vec<String>> {
    let Some(items) = record.get(field).and_then(Value::as_array) else {
        return Err(set_invalid(format!("set field {field} must be a list")));
    };
    if items.is_empty() || items.len() > LIST_PER_SET_MAX {
        return Err(set_invalid(format!(
            "set field {field} must name 1..={LIST_PER_SET_MAX} values"
        )));
    }
    let mut out: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(set_invalid(format!(
                "set field {field} must be a list of strings"
            )));
        };
        let value = facet_member(tax, facet, text)?;
        if out.contains(&value) {
            return Err(set_invalid(format!(
                "set field {field} names {value:?} twice"
            )));
        }
        out.push(value);
    }
    Ok(out)
}

fn check_media_hash(record: &Value, what: &str) -> StoreResult<String> {
    let Some(hash) = record.get("media_hash").and_then(Value::as_str) else {
        return Err(StoreError::new(
            "uiref_media_hash_invalid",
            format!("{what} media_hash must be a string"),
        ));
    };
    let ok = hash.len() == 64
        && hash
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if !ok {
        return Err(StoreError::new(
            "uiref_media_hash_invalid",
            format!("{what} media_hash is not a lowercase SHA-256 hex digest"),
        ));
    }
    Ok(hash.to_string())
}

/// Every screen and clip names the tool that generated it; a
/// missing or empty stamp is refused as `generated_with_required`.
fn check_generated_with(record: &Value, what: &str) -> StoreResult<Value> {
    let Some(stamp) = record.get("generated_with") else {
        return Err(StoreError::new(
            "generated_with_required",
            format!("{what} carries no generated_with stamp"),
        ));
    };
    let tool = stamp.get("tool").and_then(Value::as_str).unwrap_or("");
    let version = stamp.get("version").and_then(Value::as_str).unwrap_or("");
    if tool.trim().is_empty() || version.trim().is_empty() {
        return Err(StoreError::new(
            "generated_with_required",
            format!("{what} generated_with must name a tool and a version"),
        ));
    }
    if tool.chars().count() > TOOL_NAME_MAX_CHARS || version.chars().count() > VERSION_MAX_CHARS {
        return Err(set_invalid(format!(
            "{what} generated_with stamp exceeds its bounds"
        )));
    }
    Ok(json!({"tool": tool, "version": version}))
}

fn validate_screen(tax: &Taxonomy, raw: &Value, seen: &mut Vec<String>) -> StoreResult<Value> {
    check_record_keys(raw, SCREEN_FIELDS, "screen")?;
    let slug = rec_id(raw, "slug", "screen")?;
    if seen.contains(&slug) {
        return Err(StoreError::new(
            "uiref_screen_duplicate",
            format!("screen slug {slug:?} appears twice in the set"),
        ));
    }
    seen.push(slug.clone());
    let kind = rec_string(raw, "type", QUERY_MAX_CHARS, "screen")?;
    if !tax.type_category.contains_key(&kind) {
        return Err(StoreError::new(
            "uiref_type_unknown",
            format!(
                "screen type {kind:?} is not in the taxonomy (see meister_uiref_list_types)"
            ),
        ));
    }
    let label = rec_string(raw, "label", LABEL_MAX_CHARS, "screen")?;
    if label.trim().is_empty() {
        return Err(set_invalid("screen field label must not be empty"));
    }
    let media_hash = check_media_hash(raw, "screen")?;
    let generated_with = check_generated_with(raw, "screen")?;
    Ok(json!({
        "slug": slug,
        "type": kind,
        "label": label,
        "media_hash": media_hash,
        "generated_with": generated_with,
    }))
}

fn validate_clip(raw: &Value, screen_slugs: &[String]) -> StoreResult<Value> {
    if raw.is_null() {
        return Ok(Value::Null);
    }
    check_record_keys(raw, CLIP_FIELDS, "clip")?;
    let source = rec_string(raw, "source_screen", TEXT_MAX_CHARS, "clip")?;
    if !screen_slugs.iter().any(|slug| slug == &source) {
        return Err(StoreError::new(
            "uiref_clip_source_unknown",
            format!("clip source_screen {source:?} is not a screen of this set"),
        ));
    }
    let seconds = raw.get("seconds").and_then(Value::as_u64).unwrap_or(0);
    if seconds == 0 || seconds > CLIP_SECONDS_MAX {
        return Err(set_invalid(format!(
            "clip seconds must be within 1..={CLIP_SECONDS_MAX}"
        )));
    }
    let Some(has_sound) = raw.get("has_sound").and_then(Value::as_bool) else {
        return Err(set_invalid("clip field has_sound must be a boolean"));
    };
    let media_hash = check_media_hash(raw, "clip")?;
    let generated_with = check_generated_with(raw, "clip")?;
    Ok(json!({
        "source_screen": source,
        "media_hash": media_hash,
        "seconds": seconds,
        "has_sound": has_sound,
        "generated_with": generated_with,
    }))
}

fn validate_set(tax: &Taxonomy, corpus: &Value, raw: &Value) -> StoreResult<Value> {
    check_record_keys(raw, SET_FIELDS, "set")?;
    let slug = rec_id(raw, "slug", "set")?;
    if find_set(corpus, &slug).is_some() {
        return Err(StoreError::new(
            "uiref_set_duplicate",
            format!("a uiref set named {slug:?} already exists"),
        ));
    }
    let title = rec_string(raw, "title", TITLE_MAX_CHARS, "set")?;
    if title.trim().is_empty() {
        return Err(set_invalid("set field title must not be empty"));
    }
    let project = match raw.get("project") {
        None | Some(Value::Null) => Value::Null,
        Some(_) => Value::String(rec_id(raw, "project", "set")?),
    };
    let style = facet_member(tax, "style", &rec_string(raw, "style", QUERY_MAX_CHARS, "set")?)?;
    let view = facet_member(tax, "view", &rec_string(raw, "view", QUERY_MAX_CHARS, "set")?)?;
    let stack_class = facet_member(
        tax,
        "stack_class",
        &rec_string(raw, "stack_class", QUERY_MAX_CHARS, "set")?,
    )?;
    let genres = rec_facet_list(tax, raw, "genres", "genre")?;
    let platforms = rec_facet_list(tax, raw, "platforms", "platform")?;
    let look = rec_string(raw, "look", TEXT_MAX_CHARS, "set")?;
    let avg_colour = match raw.get("avg_colour") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => {
            let hex_ok = text.len() == 7
                && text.starts_with('#')
                && text[1..].chars().all(|c| c.is_ascii_hexdigit());
            if !hex_ok {
                return Err(StoreError::new(
                    "uiref_colour_invalid",
                    format!("avg_colour {text:?} is not a #rrggbb colour"),
                ));
            }
            Value::String(text.clone())
        }
        Some(_) => {
            return Err(StoreError::new(
                "uiref_colour_invalid",
                "avg_colour must be a #rrggbb string or null",
            ));
        }
    };
    let Some(raw_screens) = raw.get("screens").and_then(Value::as_array) else {
        return Err(set_invalid("set field screens must be a list"));
    };
    if raw_screens.is_empty() || raw_screens.len() > SCREENS_PER_SET_MAX {
        return Err(set_invalid(format!(
            "a set carries 1..={SCREENS_PER_SET_MAX} screens"
        )));
    }
    let mut seen: Vec<String> = Vec::with_capacity(raw_screens.len());
    let mut screens = Vec::with_capacity(raw_screens.len());
    for raw_screen in raw_screens {
        screens.push(validate_screen(tax, raw_screen, &mut seen)?);
    }
    let clip = validate_clip(raw.get("clip").unwrap_or(&Value::Null), &seen)?;
    if sets_of(corpus).len() >= SETS_MAX {
        return Err(StoreError::new(
            "uiref_corpus_full",
            format!("the corpus already holds the maximum of {SETS_MAX} sets"),
        ));
    }
    if screen_count(corpus) + screens.len() > SCREENS_TOTAL_MAX {
        return Err(StoreError::new(
            "uiref_corpus_full",
            format!("the corpus screen cap of {SCREENS_TOTAL_MAX} would be exceeded"),
        ));
    }
    Ok(json!({
        "slug": slug,
        "title": title,
        "project": project,
        "style": style,
        "genres": genres,
        "platforms": platforms,
        "stack_class": stack_class,
        "view": view,
        "look": look,
        "avg_colour": avg_colour,
        "clip": clip,
        "screens": screens,
    }))
}

fn plan_enrol(store: &Store, args: &Value) -> StoreResult<Planned> {
    let tax = taxonomy()?;
    let corpus = load_corpus(store)?;
    let Some(raw_set) = args.get("set") else {
        return Err(StoreError::new(
            "uiref_invalid_argument",
            "argument set is required",
        ));
    };
    if !raw_set.is_object() {
        return Err(set_invalid("argument set must be an object"));
    }
    let set = validate_set(tax, &corpus, raw_set)?;
    let slug = str_field(&set, "slug").to_string();
    let screens = list_field(&set, "screens").len();
    let mut sets: Vec<Value> = sets_of(&corpus).to_vec();
    sets.push(set);
    let doc = json!({"format": UIREF_FORMAT, "sets": sets});
    Ok(Planned {
        write: Some((corpus_path(store), doc)),
        body: json!({
            "slug": slug,
            "screens": screens,
            "status": "enrolled",
            "licence": LICENCE,
        }),
    })
}

/// `meister_uiref_enrol_set`: enrol one new set, fully validated
/// before anything is written; a refusal writes nothing. Record-
/// carrying: the lane gate has already run on the envelope.
pub fn enrol_set(store: &Store, args: &Value) -> StoreResult<Value> {
    strict_args(args, &["envelope", "set"])?;
    store.mutate(|| plan_enrol(store, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taxonomy_loads_with_29_types_in_8_categories() {
        let tax = taxonomy().expect("the embedded taxonomy loads");
        assert_eq!(tax.categories.len(), 8);
        assert_eq!(tax.type_keys().len(), 29);
        assert_eq!(
            tax.type_category.get("inventory").map(String::as_str),
            Some("gear")
        );
        assert_eq!(
            tax.type_category.get("dialogue").map(String::as_str),
            Some("in-play")
        );
        assert_eq!(tax.facet_values("genre").map(<[String]>::len), Some(13));
        assert!(
            tax.facet_values("style")
                .is_some_and(|values| values.iter().any(|v| v == "text"))
        );
    }

    #[test]
    fn seed_corpus_is_valid_against_the_taxonomy() {
        let tax = taxonomy().expect("the embedded taxonomy loads");
        let corpus = check_corpus(serde_json::from_str(SEED_JSON).expect("seed parses"))
            .expect("seed carries the corpus format");
        assert_eq!(sets_of(&corpus).len(), 13, "seed set count");
        assert_eq!(screen_count(&corpus), 76, "seed screen count");
        let clips = sets_of(&corpus)
            .iter()
            .filter(|set| set.get("clip").is_some_and(|clip| !clip.is_null()))
            .count();
        assert_eq!(clips, 3, "seed clip count");
        let mut covered: Vec<&str> = Vec::new();
        for set in sets_of(&corpus) {
            for facet in ["style", "view", "stack_class"] {
                assert!(
                    tax.facet_values(facet)
                        .is_some_and(|values| values.iter().any(|v| v.as_str() == str_field(set, facet))),
                    "seed set {} has an out-of-list {facet}",
                    str_field(set, "slug")
                );
            }
            for facet in ["genre", "platform"] {
                for value in list_field(set, if facet == "genre" { "genres" } else { "platforms" })
                {
                    let value = value.as_str().unwrap_or("");
                    assert!(
                        tax.facet_values(facet)
                            .is_some_and(|values| values.iter().any(|v| v.as_str() == value)),
                        "seed set {} has an out-of-list {facet} {value}",
                        str_field(set, "slug")
                    );
                }
            }
            let mut seen: Vec<&str> = Vec::new();
            for screen in list_field(set, "screens") {
                let kind = str_field(screen, "type");
                assert!(
                    tax.type_category.contains_key(kind),
                    "seed screen type {kind} is not in the taxonomy"
                );
                assert!(
                    !seen.contains(&str_field(screen, "slug")),
                    "seed screen slug repeats inside a set"
                );
                seen.push(str_field(screen, "slug"));
                covered.push(kind);
                check_generated_with(screen, "screen").expect("seed screen carries its stamp");
                check_media_hash(screen, "screen").expect("seed screen hash is a digest");
            }
            if let Some(clip) = set.get("clip").filter(|clip| !clip.is_null()) {
                check_generated_with(clip, "clip").expect("seed clip carries its stamp");
                check_media_hash(clip, "clip").expect("seed clip hash is a digest");
            }
        }
        for kind in tax.type_keys() {
            assert!(covered.contains(&kind), "seed leaves type {kind} uncovered");
        }
    }

    #[test]
    fn suggestion_is_close_only() {
        let values = vec!["inventory".to_string(), "garage".to_string()];
        assert_eq!(suggest(&values, "inventori").as_deref(), Some("inventory"));
        assert_eq!(suggest(&values, "zzzzzz"), None);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
    }

    #[test]
    fn strict_args_refuses_by_name_with_the_accepted_set() {
        let args = json!({"q": "x"});
        let err = strict_args(&args, &["query"]).expect_err("an undeclared argument refuses");
        assert_eq!(err.code, "uiref_unknown_argument");
        assert!(
            err.message.contains("unknown argument: q (accepted: query)"),
            "the refusal names the argument and the accepted set: {}",
            err.message
        );
        let wrong_type = json!({"limit": "twenty"});
        let args_ok = strict_args(&wrong_type, &["limit"]);
        assert!(args_ok.is_ok(), "strict_args checks names, not types");
        let err = opt_count(&wrong_type, "limit").expect_err("a wrong-typed argument refuses");
        assert_eq!(err.code, "uiref_invalid_argument");
    }
}
