//! Headless TUI gates: the state machine driven by keys,
//! frames rendered through ratatui's TestBackend — the
//! same frames a terminal shows. The scripted session is
//! run twice and the transcripts must be byte-identical
//! (twin-run).

use std::path::PathBuf;

use crossterm::event::KeyCode;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use meister_catalog_tui::app::{App, Mode};
use meister_catalog_tui::catalogue::load_catalogue;
use meister_catalog_tui::screens;

fn shipped_app() -> App {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game-catalogue");
    App::new(load_catalogue(&dir).expect("shipped catalogue loads"))
}

fn frame_text(app: &App) -> String {
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal
        .draw(|frame| screens::draw(frame, app))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let width = buffer.area().width as usize;
    let mut out = String::new();
    for (index, cell) in buffer.content().iter().enumerate() {
        if index > 0 && index % width == 0 {
            out.push('\n');
        }
        out.push_str(cell.symbol());
    }
    out
}

fn press(app: &mut App, keys: &[KeyCode]) {
    for key in keys {
        app.handle_key(*key);
    }
}

/// The scripted session: browse → facet-filter to
/// educational → open Versemend's detail → select it.
/// Returns every frame, concatenated.
fn scripted_session() -> (String, App) {
    let mut app = shipped_app();
    let mut transcript = String::new();
    transcript.push_str(&frame_text(&app));
    // Facet focus starts on Genre; the first value is
    // `educational`. Toggle it on.
    press(&mut app, &[KeyCode::Char(' ')]);
    transcript.push_str(&frame_text(&app));
    // Across the remaining axes to the entry list.
    press(
        &mut app,
        &[KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab],
    );
    // Visible under educational, in slug order: hands-on,
    // light-show, niflheim, pack-educational, versemend.
    press(
        &mut app,
        &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Down],
    );
    press(&mut app, &[KeyCode::Enter]);
    transcript.push_str(&frame_text(&app));
    press(&mut app, &[KeyCode::Char('s')]);
    transcript.push_str(&frame_text(&app));
    (transcript, app)
}

#[test]
fn browse_frame_shows_facets_and_entries() {
    let app = shipped_app();
    let text = frame_text(&app);
    assert!(text.contains("meister catalogue"), "{text}");
    assert!(text.contains("Genre"), "{text}");
    assert!(text.contains("Animation"), "{text}");
    assert!(text.contains("Stack class"), "{text}");
    assert!(text.contains("Versemend"), "{text}");
    assert!(text.contains("9 of 9 entries"), "{text}");
}

#[test]
fn scripted_session_filters_details_and_selects() {
    let (transcript, app) = scripted_session();
    assert!(
        transcript.contains("5 of 9 entries"),
        "the educational filter admits five"
    );
    assert!(
        transcript.contains("failing magic"),
        "the detail screen shows Versemend's summary"
    );
    assert!(
        transcript.contains("Lua carries"),
        "the detail screen shows the stack purpose"
    );
    assert!(
        transcript.contains("meister-build-config/1"),
        "the emitted screen shows the config"
    );
    assert_eq!(app.mode, Mode::Emitted);
    let config = app.emitted.expect("a configuration was emitted");
    assert_eq!(config.slug, "versemend");
    assert_eq!(config.schema, "meister-build-config/1");
}

#[test]
fn scripted_session_is_byte_identical_across_runs() {
    let (first, _) = scripted_session();
    let (second, _) = scripted_session();
    assert_eq!(
        first, second,
        "twin-run: the same keys must render the same frames"
    );
}

#[test]
fn adv_no_match_filter_renders_the_empty_state() {
    let mut app = shipped_app();
    app.filter.animation.insert("3d".to_string());
    let text = frame_text(&app);
    assert!(
        text.contains("no entries match the current filter"),
        "{text}"
    );
    assert!(text.contains("0 of 9 entries"), "{text}");
    // And the empty state cannot be selected out of.
    press(&mut app, &[KeyCode::Char('s')]);
    assert_eq!(app.mode, Mode::Browse);
    assert!(app.emitted.is_none());
}
