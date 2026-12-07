//! Engine gates over the shipped SFW catalogue and over
//! fixture catalogues: half validation, half adversarial.
//! (The `adv_` prefix marks the adversarial half, the
//! estate's convention.)

use std::path::{Path, PathBuf};

use meister_catalog_tui::catalogue::{CatalogueError, StackClass, load_catalogue};
use meister_catalog_tui::facets::{Filter, visible, vocabulary};
use meister_catalog_tui::select::{BrowseState, Selection, select};

fn shipped_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game-catalogue")
}

fn fixture_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("meister-catalog-tui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture dir");
    dir
}

fn write_entry(dir: &Path, file: &str, json: &str) {
    std::fs::write(dir.join(file), json).expect("write fixture entry");
}

const ONE_ENTRY: &str = r#"{
  "schema": "meister-game-catalogue/1",
  "slug": "fixture-game",
  "title": "Fixture Game",
  "kind": "title",
  "genres": ["puzzle"],
  "animation": ["2d"],
  "stack": {
    "class": "single",
    "languages": ["rust"],
    "framework": "bevy",
    "purpose": "fixture",
    "targets": ["desktop"]
  },
  "status": "available",
  "pack": null,
  "source": "fixture",
  "summary": "A fixture entry."
}"#;

// ---------- validation ----------

#[test]
fn shipped_catalogue_loads_with_nine_entries() {
    let catalogue = load_catalogue(&shipped_dir()).expect("shipped catalogue loads");
    assert_eq!(catalogue.len(), 9);
    for slug in [
        "niflheim",
        "versemend",
        "hands-on",
        "light-show",
        "pack-educational",
        "pack-role-playing",
        "pipeline-twine",
        "pipeline-godot-vn",
        "pipeline-renpy-vn",
    ] {
        assert!(catalogue.get(slug).is_some(), "missing entry {slug}");
    }
}

#[test]
fn facet_vocabulary_counts_the_shipped_catalogue() {
    let catalogue = load_catalogue(&shipped_dir()).expect("loads");
    let vocab = vocabulary(&catalogue);
    let count = |values: &[meister_catalog_tui::facets::FacetValue], name: &str| {
        values.iter().find(|v| v.value == name).map(|v| v.count)
    };
    assert_eq!(count(&vocab.genres, "educational"), Some(5));
    assert_eq!(count(&vocab.genres, "role_playing"), Some(3));
    assert_eq!(count(&vocab.genres, "narrative"), Some(3));
    assert_eq!(count(&vocab.genres, "puzzle"), Some(1));
    assert_eq!(count(&vocab.animation, "2d"), Some(6));
    assert_eq!(count(&vocab.stack_classes, "single"), Some(7));
    assert_eq!(count(&vocab.stack_classes, "hybrid"), Some(2));
    assert_eq!(count(&vocab.languages, "rust"), Some(6));
    assert_eq!(count(&vocab.languages, "python"), Some(1));
    // A category no SFW entry carries does not appear in
    // the derived vocabulary — the panel shows what exists.
    assert_eq!(count(&vocab.animation, "3d"), None);
}

#[test]
fn filter_law_or_within_axis_and_across_axes() {
    let catalogue = load_catalogue(&shipped_dir()).expect("loads");
    let slugs = |filter: &Filter| -> Vec<String> {
        visible(&catalogue, filter)
            .iter()
            .map(|e| e.slug.clone())
            .collect()
    };
    let mut by_genre = Filter::default();
    by_genre.genres.insert("educational".to_string());
    assert_eq!(slugs(&by_genre).len(), 5);

    let mut two_genres = Filter::default();
    two_genres.genres.insert("puzzle".to_string());
    two_genres.genres.insert("narrative".to_string());
    assert_eq!(slugs(&two_genres).len(), 4, "OR within the genre axis");

    let mut and_axes = Filter::default();
    and_axes.genres.insert("educational".to_string());
    and_axes.stack_classes.insert("hybrid".to_string());
    assert_eq!(
        slugs(&and_axes),
        vec!["versemend".to_string()],
        "AND across axes"
    );
}

#[test]
fn select_emits_a_build_configuration() {
    let catalogue = load_catalogue(&shipped_dir()).expect("loads");
    let selection = Selection {
        slug: "versemend".to_string(),
        require_animation: vec!["2d".to_string()],
        require_stack_class: Some(StackClass::Hybrid),
        require_targets: vec!["android".to_string()],
    };
    let config = select(&catalogue, &selection).expect("selection composes");
    assert_eq!(config.schema, "meister-build-config/1");
    assert_eq!(config.slug, "versemend");
    assert_eq!(config.stack.class, StackClass::Hybrid);
    assert_eq!(
        config.stack.languages,
        vec!["lua".to_string(), "rust".to_string()]
    );

    let pack = select(
        &catalogue,
        &Selection {
            slug: "pack-educational".to_string(),
            ..Selection::default()
        },
    )
    .expect("pack selection composes");
    assert_eq!(pack.pack.as_deref(), Some("educational"));
}

#[test]
fn browse_state_round_trips_through_json() {
    let mut filter = Filter::default();
    filter.genres.insert("educational".to_string());
    let state = BrowseState {
        filter,
        selection: Some(Selection {
            slug: "light-show".to_string(),
            require_animation: vec!["2d".to_string()],
            require_stack_class: Some(StackClass::Single),
            require_targets: vec![],
        }),
    };
    let text = serde_json::to_string(&state).expect("serialise");
    let back: BrowseState = serde_json::from_str(&text).expect("deserialise");
    assert_eq!(state, back);
}

// ---------- adversarial ----------

#[test]
fn adv_empty_catalogue_is_empty_not_an_error() {
    let dir = fixture_dir("empty");
    let catalogue = load_catalogue(&dir).expect("an empty catalogue loads");
    assert!(catalogue.is_empty());
    let vocab = vocabulary(&catalogue);
    assert!(vocab.genres.is_empty() && vocab.animation.is_empty());
    let error = select(
        &catalogue,
        &Selection {
            slug: "anything".to_string(),
            ..Default::default()
        },
    )
    .expect_err("no entry can be selected from an empty catalogue");
    assert!(error.to_string().contains("anything"), "{error}");
}

#[test]
fn adv_no_match_facet_admits_nothing() {
    let catalogue = load_catalogue(&shipped_dir()).expect("loads");
    let mut filter = Filter::default();
    filter.animation.insert("3d".to_string());
    assert!(visible(&catalogue, &filter).is_empty());
    filter.animation.clear();
    filter.languages.insert("cobol".to_string());
    assert!(visible(&catalogue, &filter).is_empty());
}

#[test]
fn adv_mislabelled_stack_class_fails_the_load() {
    let dir = fixture_dir("mislabelled");
    write_entry(
        &dir,
        "bad.json",
        &ONE_ENTRY.replace("\"class\": \"single\"", "\"class\": \"hybrid\""),
    );
    let error = load_catalogue(&dir).expect_err("a hybrid label on one language must fail");
    assert!(
        matches!(error, CatalogueError::MislabelledStack { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("fixture-game"), "{error}");

    let dir = fixture_dir("mislabelled2");
    write_entry(
        &dir,
        "bad.json",
        &ONE_ENTRY.replace(
            "\"languages\": [\"rust\"]",
            "\"languages\": [\"rust\", \"lua\"]",
        ),
    );
    let error = load_catalogue(&dir).expect_err("a single label on two languages must fail");
    assert!(
        matches!(error, CatalogueError::MislabelledStack { .. }),
        "{error}"
    );
}

#[test]
fn adv_incompatible_selection_is_refused_whole() {
    let catalogue = load_catalogue(&shipped_dir()).expect("loads");
    let animation = select(
        &catalogue,
        &Selection {
            slug: "light-show".to_string(),
            require_animation: vec!["3d".to_string()],
            ..Selection::default()
        },
    )
    .expect_err("light-show offers no 3d");
    assert!(animation.to_string().contains("3d"), "{animation}");

    let class = select(
        &catalogue,
        &Selection {
            slug: "versemend".to_string(),
            require_stack_class: Some(StackClass::Single),
            ..Selection::default()
        },
    )
    .expect_err("versemend is hybrid, not single");
    assert!(class.to_string().contains("hybrid"), "{class}");

    let target = select(
        &catalogue,
        &Selection {
            slug: "niflheim".to_string(),
            require_targets: vec!["web".to_string()],
            ..Selection::default()
        },
    )
    .expect_err("niflheim does not ship to web");
    assert!(target.to_string().contains("web"), "{target}");
}

#[test]
fn adv_malformed_entry_fails_the_load_closed() {
    let dir = fixture_dir("malformed");
    write_entry(&dir, "good.json", ONE_ENTRY);
    write_entry(&dir, "broken.json", "{ this is not json");
    let error = load_catalogue(&dir).expect_err("a malformed sibling must fail the whole load");
    assert!(matches!(error, CatalogueError::Parse { .. }), "{error}");
    assert!(error.to_string().contains("broken.json"), "{error}");
}

#[test]
fn adv_unknown_vocabulary_and_duplicate_slug_fail_the_load() {
    let dir = fixture_dir("unknown-genre");
    write_entry(
        &dir,
        "bad.json",
        &ONE_ENTRY.replace("\"puzzle\"", "\"cooking\""),
    );
    let error = load_catalogue(&dir).expect_err("an unknown genre must fail");
    assert!(
        matches!(error, CatalogueError::UnknownGenre { .. }),
        "{error}"
    );

    let dir = fixture_dir("duplicate");
    write_entry(&dir, "a.json", ONE_ENTRY);
    write_entry(&dir, "b.json", ONE_ENTRY);
    let error = load_catalogue(&dir).expect_err("a duplicate slug must fail");
    assert!(
        matches!(error, CatalogueError::DuplicateSlug { .. }),
        "{error}"
    );
}
