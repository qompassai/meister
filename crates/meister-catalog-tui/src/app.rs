//! The TUI state machine: browse, detail, emit.
//!
//! Pure state transitions over key codes — the terminal
//! loop in `main` only renders and forwards keys, so the
//! whole interaction is testable headlessly (the tests
//! drive this machine and render its frames through
//! ratatui's TestBackend). The state the machine holds is
//! the shared browse state (filter + selection): nothing
//! here exists that the line mode cannot express.

use crossterm::event::KeyCode;

use crate::catalogue::Catalogue;
use crate::facets::{Axis, FacetVocabulary, Filter, visible, vocabulary};
use crate::select::{BuildConfig, Selection, select};

/// Which screen the TUI is showing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Browse,
    Detail,
    Emitted,
}

/// Where key input is aimed in Browse mode: one of the
/// facet axes, or the entry list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Focus {
    Facet(Axis),
    Entries,
}

impl Focus {
    fn next(&self) -> Focus {
        match self {
            Focus::Facet(Axis::Genre) => Focus::Facet(Axis::Animation),
            Focus::Facet(Axis::Animation) => Focus::Facet(Axis::StackClass),
            Focus::Facet(Axis::StackClass) => Focus::Facet(Axis::Language),
            Focus::Facet(Axis::Language) => Focus::Entries,
            Focus::Entries => Focus::Facet(Axis::Genre),
        }
    }

    fn prev(&self) -> Focus {
        match self {
            Focus::Facet(Axis::Genre) => Focus::Entries,
            Focus::Facet(Axis::Animation) => Focus::Facet(Axis::Genre),
            Focus::Facet(Axis::StackClass) => Focus::Facet(Axis::Animation),
            Focus::Facet(Axis::Language) => Focus::Facet(Axis::StackClass),
            Focus::Entries => Focus::Facet(Axis::Language),
        }
    }
}

/// The application state.
pub struct App {
    pub catalogue: Catalogue,
    pub vocab: FacetVocabulary,
    pub filter: Filter,
    pub focus: Focus,
    pub facet_cursor: usize,
    pub entry_cursor: usize,
    pub mode: Mode,
    /// The entry open in Detail mode.
    pub detail_slug: Option<String>,
    /// The build configuration emitted by a selection.
    pub emitted: Option<BuildConfig>,
    /// A refusal or notice to show the user, verbatim.
    pub notice: Option<String>,
    pub should_quit: bool,
}

impl App {
    pub fn new(catalogue: Catalogue) -> App {
        let vocab = vocabulary(&catalogue);
        App {
            catalogue,
            vocab,
            filter: Filter::default(),
            focus: Focus::Facet(Axis::Genre),
            facet_cursor: 0,
            entry_cursor: 0,
            mode: Mode::Browse,
            detail_slug: None,
            emitted: None,
            notice: None,
            should_quit: false,
        }
    }

    /// Slugs of the entries the current filter admits, in
    /// catalogue order.
    pub fn visible_slugs(&self) -> Vec<String> {
        visible(&self.catalogue, &self.filter)
            .iter()
            .map(|e| e.slug.clone())
            .collect()
    }

    /// The entry under the entry cursor, if any.
    pub fn current_slug(&self) -> Option<String> {
        self.visible_slugs().get(self.entry_cursor).cloned()
    }

    fn clamp_cursors(&mut self) {
        let visible_len = self.visible_slugs().len();
        if visible_len == 0 {
            self.entry_cursor = 0;
        } else if self.entry_cursor >= visible_len {
            self.entry_cursor = visible_len - 1;
        }
        if let Focus::Facet(axis) = self.focus {
            let len = self.vocab.of(axis).len();
            if len == 0 {
                self.facet_cursor = 0;
            } else if self.facet_cursor >= len {
                self.facet_cursor = len - 1;
            }
        }
    }

    /// Attempt a selection of the given slug with no extra
    /// requirements: the TUI's plain "build from this
    /// entry". Refusals land in `notice`, never silently.
    pub fn select_slug(&mut self, slug: &str) {
        let selection = Selection {
            slug: slug.to_string(),
            ..Selection::default()
        };
        match select(&self.catalogue, &selection) {
            Ok(config) => {
                self.emitted = Some(config);
                self.notice = None;
                self.mode = Mode::Emitted;
            }
            Err(error) => {
                self.notice = Some(format!("selection refused: {error}"));
            }
        }
    }

    /// One key press. The complete grammar is in the
    /// footer the screens render.
    pub fn handle_key(&mut self, key: KeyCode) {
        match self.mode {
            Mode::Browse => self.key_browse(key),
            Mode::Detail => match key {
                KeyCode::Esc | KeyCode::Enter => self.mode = Mode::Browse,
                KeyCode::Char('s') => {
                    if let Some(slug) = self.detail_slug.clone() {
                        self.select_slug(&slug);
                    }
                }
                KeyCode::Char('q') => self.should_quit = true,
                _ => {}
            },
            Mode::Emitted => match key {
                KeyCode::Esc | KeyCode::Enter => self.mode = Mode::Browse,
                KeyCode::Char('q') => self.should_quit = true,
                _ => {}
            },
        }
    }

    fn key_browse(&mut self, key: KeyCode) {
        match key {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.entry_cursor = 0;
                    self.notice = None;
                } else {
                    self.should_quit = true;
                }
            }
            KeyCode::Tab => {
                self.focus = self.focus.next();
                self.facet_cursor = 0;
            }
            KeyCode::BackTab => {
                self.focus = self.focus.prev();
                self.facet_cursor = 0;
            }
            KeyCode::Up | KeyCode::Char('k') => match self.focus {
                Focus::Facet(_) => {
                    self.facet_cursor = self.facet_cursor.saturating_sub(1);
                }
                Focus::Entries => {
                    self.entry_cursor = self.entry_cursor.saturating_sub(1);
                }
            },
            KeyCode::Down | KeyCode::Char('j') => match self.focus {
                Focus::Facet(axis) => {
                    let len = self.vocab.of(axis).len();
                    if len > 0 && self.facet_cursor + 1 < len {
                        self.facet_cursor += 1;
                    }
                }
                Focus::Entries => {
                    let len = self.visible_slugs().len();
                    if len > 0 && self.entry_cursor + 1 < len {
                        self.entry_cursor += 1;
                    }
                }
            },
            KeyCode::Char(' ') | KeyCode::Enter => match self.focus {
                Focus::Facet(axis) => {
                    if let Some(value) = self.vocab.of(axis).get(self.facet_cursor) {
                        let value = value.value.clone();
                        Filter::toggle(axis.set(&mut self.filter), &value);
                        self.entry_cursor = 0;
                        self.notice = None;
                    }
                }
                Focus::Entries => {
                    if key == KeyCode::Enter
                        && let Some(slug) = self.current_slug()
                    {
                        self.detail_slug = Some(slug);
                        self.mode = Mode::Detail;
                    }
                }
            },
            KeyCode::Char('s') => {
                if let Some(slug) = self.current_slug() {
                    self.select_slug(&slug);
                }
            }
            KeyCode::Char('c') => {
                self.filter.clear();
                self.entry_cursor = 0;
                self.notice = None;
            }
            _ => {}
        }
        self.clamp_cursors();
    }
}
