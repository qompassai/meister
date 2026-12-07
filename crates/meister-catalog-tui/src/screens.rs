//! Rendering: browse (facets + entries), detail, emitted.
//!
//! Pure functions of `App` state onto a ratatui frame, so
//! the headless tests render the same frames a terminal
//! shows. Text is built from the catalogue's own data —
//! nothing on screen is a string the data cannot support.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::app::{App, Focus, Mode};
use crate::catalogue::Entry;
use crate::facets::Axis;

fn header(app: &App) -> Line<'static> {
    let visible = app.visible_slugs().len();
    Line::from(vec![
        Span::styled(
            "meister catalogue",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            " — SFW game-making · {visible} of {} entries",
            app.catalogue.len()
        )),
    ])
}

fn footer(app: &App) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Some(notice) = &app.notice {
        lines.push(Line::from(Span::styled(
            notice.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )));
    }
    let keys = match app.mode {
        Mode::Browse => {
            "tab focus · ↑/↓ move · space toggle facet · enter detail · s select · c clear filter · q quit"
        }
        Mode::Detail => "s select this entry · enter/esc back · q quit",
        Mode::Emitted => "enter/esc back to browse · q quit",
    };
    lines.push(Line::from(keys.to_string()));
    lines
}

fn facet_lines(app: &App) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    for axis in Axis::ALL {
        let focused = app.focus == Focus::Facet(axis);
        let marker = if focused { ">" } else { " " };
        lines.push(Line::from(Span::styled(
            format!("{marker} {}", axis.title()),
            Style::default().add_modifier(Modifier::BOLD),
        )));
        let selected = match axis {
            Axis::Genre => &app.filter.genres,
            Axis::Animation => &app.filter.animation,
            Axis::StackClass => &app.filter.stack_classes,
            Axis::Language => &app.filter.languages,
        };
        for (index, value) in app.vocab.of(axis).iter().enumerate() {
            let cursor = if focused && app.facet_cursor == index {
                ">"
            } else {
                " "
            };
            let mark = if selected.contains(&value.value) {
                "x"
            } else {
                " "
            };
            lines.push(Line::from(format!(
                " {cursor} [{mark}] {} ({})",
                value.value, value.count
            )));
        }
        lines.push(Line::from(""));
    }
    lines
}

fn entry_line(entry: &Entry, cursor: bool) -> Line<'static> {
    let marker = if cursor { ">" } else { " " };
    Line::from(format!(
        "{marker} {} — {} · {} · {}",
        entry.title,
        entry.kind.as_str(),
        entry.stack.class.as_str(),
        entry.stack.languages.join("+"),
    ))
}

fn browse_body(app: &App) -> Vec<Line<'static>> {
    let slugs = app.visible_slugs();
    if slugs.is_empty() {
        return vec![Line::from("no entries match the current filter")];
    }
    slugs
        .iter()
        .enumerate()
        .map(|(index, slug)| {
            let entry = app
                .catalogue
                .get(slug)
                .expect("visible slugs come from the catalogue");
            entry_line(
                entry,
                app.focus == Focus::Entries && app.entry_cursor == index,
            )
        })
        .collect()
}

fn detail_body(app: &App) -> Vec<Line<'static>> {
    let Some(slug) = &app.detail_slug else {
        return vec![Line::from("no entry open")];
    };
    let Some(entry) = app.catalogue.get(slug) else {
        return vec![Line::from("entry no longer in the catalogue")];
    };
    vec![
        Line::from(Span::styled(
            entry.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("slug: {}", entry.slug)),
        Line::from(format!(
            "kind: {} · status: {}",
            entry.kind.as_str(),
            entry.status
        )),
        Line::from(format!("genres: {}", entry.genres.join(", "))),
        Line::from(format!(
            "animation: {}",
            if entry.animation.is_empty() {
                "none".to_string()
            } else {
                entry.animation.join(", ")
            }
        )),
        Line::from(format!(
            "stack: {} · {} · framework {}",
            entry.stack.class.as_str(),
            entry.stack.languages.join(" + "),
            entry.stack.framework,
        )),
        Line::from(format!("stack purpose: {}", entry.stack.purpose)),
        Line::from(format!("targets: {}", entry.stack.targets.join(", "))),
        Line::from(format!(
            "pack: {}",
            entry.pack.clone().unwrap_or_else(|| "none".to_string())
        )),
        Line::from(format!("source: {}", entry.source)),
        Line::from(""),
        Line::from(entry.summary.clone()),
    ]
}

fn emitted_body(app: &App) -> Vec<Line<'static>> {
    match &app.emitted {
        Some(config) => {
            let text = serde_json::to_string_pretty(config)
                .unwrap_or_else(|_| "build configuration does not serialise".to_string());
            text.lines()
                .map(|line| Line::from(line.to_string()))
                .collect()
        }
        None => vec![Line::from("no build configuration emitted yet")],
    }
}

/// Draw one frame of the application.
pub fn draw(frame: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(frame.area());
    frame.render_widget(Paragraph::new(header(app)), chunks[0]);
    match app.mode {
        Mode::Browse => {
            let body = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(32), Constraint::Percentage(68)])
                .split(chunks[1]);
            frame.render_widget(
                Paragraph::new(facet_lines(app))
                    .block(Block::default().borders(Borders::ALL).title("facets")),
                body[0],
            );
            frame.render_widget(
                Paragraph::new(browse_body(app))
                    .block(Block::default().borders(Borders::ALL).title("entries"))
                    .wrap(Wrap { trim: false }),
                body[1],
            );
        }
        Mode::Detail => {
            frame.render_widget(
                Paragraph::new(detail_body(app))
                    .block(Block::default().borders(Borders::ALL).title("entry"))
                    .wrap(Wrap { trim: false }),
                chunks[1],
            );
        }
        Mode::Emitted => {
            frame.render_widget(
                Paragraph::new(emitted_body(app))
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .title("build configuration"),
                    )
                    .wrap(Wrap { trim: false }),
                chunks[1],
            );
        }
    }
    frame.render_widget(Paragraph::new(footer(app)), chunks[2]);
}
