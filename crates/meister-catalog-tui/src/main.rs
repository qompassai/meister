//! meister-catalog-tui — the hand surface for meister's
//! SFW game catalogue.
//!
//! Two presentations over one engine (see the library
//! docs): screen mode (a terminal) browses by facet and
//! selects into a build configuration; line mode (a
//! subcommand, or `--line`) emits the same acts as JSON
//! for scripts. There is no forked logic: both surfaces
//! run the crate's engine, and the browse state is one
//! serialisable shape.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use meister_catalog_tui::app::App;
use meister_catalog_tui::catalogue::load_catalogue;
use meister_catalog_tui::line::run_line;
use meister_catalog_tui::screens;

const USAGE: &str = "\
meister-catalog-tui — browse meister's SFW game catalogue and select into a build configuration

USAGE:
    meister-catalog-tui [--catalogue <dir>]            screen mode (a terminal)
    meister-catalog-tui [--catalogue <dir>] <command>  line mode (JSON on stdout)

OPTIONS:
    --catalogue <dir>    the game-catalogue directory
                         (default: $MEISTER_CATALOGUE_DIR, then ./game-catalogue,
                          then the repo's game-catalogue/ relative to this binary)
    --help               this text

COMMANDS:
    facets                          the derived facet vocabulary, with counts
    list [filters]                  entries the filter admits
    show <slug>                     one entry in full
    select <slug> [requirements]    a build configuration, or a typed refusal

Filters:    --genre G --animation A --stack-class single|hybrid --language L (repeatable)
Requires:   --require-animation A --require-stack-class single|hybrid --require-target T";

/// Resolve the catalogue directory: flag, env, ./game-catalogue,
/// then the repo layout relative to the binary
/// (target/<profile>/ → the worktree root's game-catalogue/).
fn catalogue_dir(flag: &Option<PathBuf>) -> PathBuf {
    if let Some(dir) = flag {
        return dir.clone();
    }
    if let Ok(dir) = std::env::var("MEISTER_CATALOGUE_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    let local = PathBuf::from("game-catalogue");
    if local.is_dir() {
        return local;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        // <wt>/crates/meister-catalog-tui/target/<profile>/<bin>
        let candidate = parent.join("../../../../game-catalogue");
        if candidate.is_dir() {
            return candidate;
        }
    }
    local
}

fn run_screen(catalogue: meister_catalog_tui::catalogue::Catalogue) -> Result<(), String> {
    let mut app = App::new(catalogue);
    terminal::enable_raw_mode().map_err(|e| e.to_string())?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(stdout, EnterAlternateScreen).map_err(|e| e.to_string())?;
    let backend = CrosstermBackend::new(stdout);
    let mut term = Terminal::new(backend).map_err(|e| e.to_string())?;
    let result = loop {
        if let Err(e) = term.draw(|frame| screens::draw(frame, &app)) {
            break Err(e.to_string());
        }
        match event::read() {
            Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                app.handle_key(key.code);
                if app.should_quit {
                    break Ok(());
                }
            }
            Ok(_) => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    terminal::disable_raw_mode().map_err(|e| e.to_string())?;
    crossterm::execute!(std::io::stdout(), LeaveAlternateScreen).map_err(|e| e.to_string())?;
    if let Some(config) = &app.emitted {
        // The hand surface's selection lands where a script
        // can pick it up: the build configuration, as JSON,
        // on stdout after the screen closes.
        let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
        println!("{text}");
    }
    result
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut catalogue_flag: Option<PathBuf> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--catalogue" => {
                let Some(value) = args.get(i + 1) else {
                    eprintln!("--catalogue needs a value\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                catalogue_flag = Some(PathBuf::from(value));
                i += 2;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                rest.push(args[i].clone());
                i += 1;
            }
        }
    }
    let dir = catalogue_dir(&catalogue_flag);
    let catalogue = match load_catalogue(&dir) {
        Ok(catalogue) => catalogue,
        Err(error) => {
            eprintln!("meister-catalog-tui: {error}");
            return ExitCode::from(3);
        }
    };
    if !rest.is_empty() {
        let (text, code) = run_line(&catalogue, &rest);
        println!("{text}");
        return ExitCode::from(u8::try_from(code).unwrap_or(2));
    }
    if !std::io::stdout().is_terminal() {
        eprintln!("screen mode needs a terminal — use a line command instead\n\n{USAGE}");
        return ExitCode::from(2);
    }
    match run_screen(catalogue) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("meister-catalog-tui: {error}");
            ExitCode::from(3)
        }
    }
}
