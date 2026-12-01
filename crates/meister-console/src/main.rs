//! meister-console — meister's hand surface (dual-usability
//! rewrite #2, census M4). A console over meister's own MCP:
//! it spawns the `meister` server and speaks to it through the
//! typed facade (`facade`) — the same tools, the same store,
//! the same gates as any MCP client. There is no forked logic
//! and no second write path: this binary contains no game
//! rules at all.
//!
//! Two presentations, one command grammar (`command`):
//! - **line mode** (default when stdin is not a terminal, or
//!   `--line`): commands on stdin, JSON results on stdout —
//!   scriptable, and the mode the hand-drive control drives.
//! - **full-screen mode** (a terminal, or `--screen`): a
//!   project list, the last result, and the same command line.

mod client;
mod command;
mod facade;

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use client::{ConsoleError, ServerLaunch, StdioClient};
use facade::{Envelope, Facade};

const USAGE: &str = "\
meister-console — the hand surface for meister (over meister's own MCP)

USAGE:
    meister-console [OPTIONS]

OPTIONS:
    --line               line mode (default when stdin is not a terminal)
    --screen             full-screen mode (default on a terminal)
    --server <path>      the meister server binary
                         (default: $MEISTER_BIN, then a sibling `meister`, then PATH)
    --store <path>       MEISTER_PROJECTS_ROOT for the server
                         (default: the server's own default / inherited env)
    --profile <name>     MEISTER_PROFILE for the server (default: full)
    --origin-lane <lane> provenance origin_lane for writes (default: qompass)
    --content-label <l>  provenance content_label for writes (default: sfw)
    --help               this text

Inside the console, `help` lists the command grammar.";

/// Parsed console options.
struct Options {
    line: bool,
    screen: bool,
    server: Option<PathBuf>,
    store: Option<String>,
    profile: Option<String>,
    origin_lane: String,
    content_label: String,
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        line: false,
        screen: false,
        server: None,
        store: None,
        profile: None,
        origin_lane: "qompass".to_string(),
        content_label: "sfw".to_string(),
    };
    let mut i = 0;
    while i < args.len() {
        let take = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match args[i].as_str() {
            "--line" => options.line = true,
            "--screen" => options.screen = true,
            "--server" => options.server = Some(PathBuf::from(take(&mut i, "--server")?)),
            "--store" => options.store = Some(take(&mut i, "--store")?),
            "--profile" => options.profile = Some(take(&mut i, "--profile")?),
            "--origin-lane" => options.origin_lane = take(&mut i, "--origin-lane")?,
            "--content-label" => options.content_label = take(&mut i, "--content-label")?,
            "--help" | "-h" => return Err("help".to_string()),
            other => return Err(format!("unknown option `{other}` — see --help")),
        }
        i += 1;
    }
    Ok(options)
}

/// Resolve the server binary: flag, env, sibling, PATH.
fn server_binary(options: &Options) -> PathBuf {
    if let Some(path) = &options.server {
        return path.clone();
    }
    if let Ok(path) = std::env::var("MEISTER_BIN")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        let sibling = exe.with_file_name("meister");
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from("meister")
}

/// Build the facade: launch configuration + provenance envelope.
fn build_facade(options: &Options) -> Facade {
    let mut env: Vec<(String, String)> = Vec::new();
    if let Some(store) = &options.store {
        env.push(("MEISTER_PROJECTS_ROOT".to_string(), store.clone()));
    }
    match &options.profile {
        Some(profile) => env.push(("MEISTER_PROFILE".to_string(), profile.clone())),
        None => {
            if std::env::var_os("MEISTER_PROFILE").is_none() {
                env.push(("MEISTER_PROFILE".to_string(), "full".to_string()));
            }
        }
    }
    let launch = ServerLaunch {
        binary: server_binary(options),
        env,
    };
    Facade::new(
        StdioClient::new(launch),
        Envelope::new(&options.origin_lane, &options.content_label),
    )
}

/// Print one command outcome the line-mode way: bodies as
/// pretty JSON on stdout; tool error bodies too (they are the
/// server's typed answers); transport/usage failures on stderr.
fn print_outcome(outcome: &Result<Option<serde_json::Value>, ConsoleError>) -> bool {
    match outcome {
        Ok(Some(body)) => {
            println!(
                "{}",
                serde_json::to_string_pretty(body).unwrap_or_else(|_| body.to_string())
            );
            true
        }
        Ok(None) => true,
        Err(ConsoleError::Tool(body)) => {
            println!(
                "{}",
                serde_json::to_string_pretty(body).unwrap_or_else(|_| body.to_string())
            );
            false
        }
        Err(error) => {
            eprintln!("error: {error}");
            false
        }
    }
}

/// Line mode: commands from stdin until EOF or `quit`.
fn line_mode(facade: &mut Facade) -> ExitCode {
    let stdin = std::io::stdin();
    let interactive = stdin.is_terminal();
    let mut all_ok = true;
    let mut input = stdin.lock();
    loop {
        if interactive {
            eprint!("meister> ");
            let _ = std::io::stderr().flush();
        }
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("error: cannot read stdin: {error}");
                return ExitCode::FAILURE;
            }
        }
        let parsed = match command::parse(&line) {
            Ok(Some(parsed)) => parsed,
            Ok(None) => continue,
            Err(usage) => {
                eprintln!("{usage}");
                all_ok = false;
                continue;
            }
        };
        match parsed {
            command::Command::Help => println!("{}", command::HELP),
            command::Command::Quit => break,
            ref cmd => {
                if !print_outcome(&command::run(facade, cmd)) {
                    all_ok = false;
                }
            }
        }
    }
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Full-screen mode: the same grammar on a terminal screen.
fn screen_mode(facade: &mut Facade) -> ExitCode {
    match screen::run(facade) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

mod screen {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use crossterm::execute;
    use crossterm::terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    };
    use ratatui::Terminal;
    use ratatui::backend::CrosstermBackend;
    use ratatui::layout::{Constraint, Direction, Layout};
    use ratatui::text::Line;
    use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};

    use super::command;
    use super::facade::Facade;
    use crate::client::ConsoleError;

    /// Screen state: the project list, the last command's
    /// output (the same JSON line mode prints), the input line.
    struct App {
        projects: Vec<String>,
        output: String,
        input: String,
        status: String,
        scroll: u16,
    }

    impl App {
        fn refresh_projects(&mut self, facade: &mut Facade) {
            match facade.project_list() {
                Ok(body) => {
                    self.projects = body["projects"]
                        .as_array()
                        .map(|rows| {
                            rows.iter()
                                .filter_map(|row| row["project_id"].as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    self.status = format!("{} project(s)", self.projects.len());
                }
                Err(error) => {
                    self.status = format!("project list failed: {error}");
                }
            }
        }

        fn run_line(&mut self, facade: &mut Facade, line: &str) {
            let parsed = match command::parse(line) {
                Ok(Some(parsed)) => parsed,
                Ok(None) => return,
                Err(usage) => {
                    self.output = usage.to_string();
                    return;
                }
            };
            match parsed {
                command::Command::Help => {
                    self.output = command::HELP.to_string();
                }
                command::Command::Quit => {}
                ref cmd => match command::run(facade, cmd) {
                    Ok(Some(body)) => {
                        self.output = serde_json::to_string_pretty(&body)
                            .unwrap_or_else(|_| body.to_string());
                        self.scroll = 0;
                        self.refresh_projects(facade);
                    }
                    Ok(None) => {}
                    Err(ConsoleError::Tool(body)) => {
                        self.output = serde_json::to_string_pretty(&body)
                            .unwrap_or_else(|_| body.to_string());
                        self.scroll = 0;
                    }
                    Err(error) => {
                        self.output = format!("error: {error}");
                    }
                },
            }
        }
    }

    pub fn run(facade: &mut Facade) -> Result<(), String> {
        facade
            .connect()
            .map_err(|e| format!("cannot reach the meister server: {e}"))?;
        let (name, version) = facade
            .server_info()
            .cloned()
            .unwrap_or_else(|| ("meister".to_string(), String::new()));
        let mut app = App {
            projects: Vec::new(),
            output: "Type `help` for the command grammar.".to_string(),
            input: String::new(),
            status: String::new(),
            scroll: 0,
        };
        app.refresh_projects(facade);

        enable_raw_mode().map_err(|e| format!("cannot enter raw mode: {e}"))?;
        let mut stdout = std::io::stdout();
        execute!(stdout, EnterAlternateScreen)
            .map_err(|e| format!("cannot enter the alternate screen: {e}"))?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal =
            Terminal::new(backend).map_err(|e| format!("cannot start the terminal: {e}"))?;

        let mut exit = false;
        while !exit {
            terminal
                .draw(|frame| {
                    let chunks = Layout::default()
                        .direction(Direction::Vertical)
                        .constraints([
                            Constraint::Length(1),
                            Constraint::Min(5),
                            Constraint::Length(3),
                            Constraint::Length(1),
                        ])
                        .split(frame.area());
                    let header = Paragraph::new(format!(
                        "meister-console — server {name} {version} · Esc/Ctrl-C quit · Ctrl-R refresh"
                    ));
                    frame.render_widget(header, chunks[0]);
                    let body = Layout::default()
                        .direction(Direction::Horizontal)
                        .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
                        .split(chunks[1]);
                    let items: Vec<ListItem> = app
                        .projects
                        .iter()
                        .map(|p| ListItem::new(Line::from(p.clone())))
                        .collect();
                    let list = List::new(items)
                        .block(Block::default().borders(Borders::ALL).title("projects"));
                    frame.render_widget(list, body[0]);
                    let output = Paragraph::new(app.output.clone())
                        .block(Block::default().borders(Borders::ALL).title("result"))
                        .wrap(Wrap { trim: false })
                        .scroll((app.scroll, 0));
                    frame.render_widget(output, body[1]);
                    let input = Paragraph::new(format!("> {}", app.input)).block(
                        Block::default()
                            .borders(Borders::ALL)
                            .title("command (same grammar as line mode)"),
                    );
                    frame.render_widget(input, chunks[2]);
                    frame.render_widget(Paragraph::new(app.status.clone()), chunks[3]);
                })
                .map_err(|e| format!("cannot draw: {e}"))?;

            if event::poll(std::time::Duration::from_millis(200))
                .map_err(|e| format!("cannot poll events: {e}"))?
                && let Event::Key(key) = event::read().map_err(|e| format!("cannot read: {e}"))?
            {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => exit = true,
                    (KeyCode::Char('c'), KeyModifiers::CONTROL) => exit = true,
                    (KeyCode::Char('r'), KeyModifiers::CONTROL) => app.refresh_projects(facade),
                    (KeyCode::Enter, _) => {
                        let line = std::mem::take(&mut app.input);
                        if matches!(command::parse(&line), Ok(Some(command::Command::Quit))) {
                            exit = true;
                        } else {
                            app.run_line(facade, &line);
                        }
                    }
                    (KeyCode::Backspace, _) => {
                        app.input.pop();
                    }
                    (KeyCode::Up, _) => {
                        app.scroll = app.scroll.saturating_sub(1);
                    }
                    (KeyCode::Down, _) => {
                        app.scroll = app.scroll.saturating_add(1);
                    }
                    (KeyCode::PageUp, _) => {
                        app.scroll = app.scroll.saturating_sub(10);
                    }
                    (KeyCode::PageDown, _) => {
                        app.scroll = app.scroll.saturating_add(10);
                    }
                    (KeyCode::Char(c), _) => {
                        app.input.push(c);
                    }
                    _ => {}
                }
            }
        }

        disable_raw_mode().map_err(|e| format!("cannot leave raw mode: {e}"))?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)
            .map_err(|e| format!("cannot leave the alternate screen: {e}"))?;
        terminal
            .show_cursor()
            .map_err(|e| format!("cannot restore the cursor: {e}"))?;
        Ok(())
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_options(&args) {
        Ok(options) => options,
        Err(message) => {
            if message == "help" {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    let mut facade = build_facade(&options);
    let want_screen = options.screen || (!options.line && std::io::stdin().is_terminal());
    if want_screen {
        screen_mode(&mut facade)
    } else {
        // Announce the session on stderr; stdout stays a pure
        // stream of JSON results.
        match facade.connect() {
            Ok(()) => {
                if let Some((name, version)) = facade.server_info() {
                    eprintln!("meister-console: connected to {name} {version}");
                }
            }
            Err(error) => {
                eprintln!("error: cannot reach the meister server: {error}");
                return ExitCode::FAILURE;
            }
        }
        line_mode(&mut facade)
    }
}
