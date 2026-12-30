// @author kongweiguang
#![deny(unsafe_code)]

//! Unified centered Quick Open, Go-to-Line, Command Palette, and Outline Symbols state machine.

pub(crate) mod all_results;
pub(crate) mod commands_catalog;
pub(crate) mod file_results;
pub(crate) mod fuzzy_text;
pub(crate) mod index_worker;
pub(crate) mod mode;
pub(crate) mod mru;
pub(crate) mod plugin_commands;
mod symbol_parsers;
pub(crate) mod symbols;

#[cfg(test)]
#[path = "quick_open/b11_tests.rs"]
mod b11_tests;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use kode_core::WorkspaceFileIndex;
use kpui::render::IconSource;

pub(crate) use self::commands_catalog::QuickOpenAction;
#[cfg(test)]
pub(crate) use self::commands_catalog::filter_commands;
pub(crate) use self::index_worker::FileIndexCoordinator;
#[cfg(test)]
pub(crate) use self::mode::split_relative_dir_and_name;
pub(crate) use self::mode::{
    GoToLineError, GoToLinePreview, QuickOpenMode, parse_go_to_line, parse_path_with_position,
};
pub(crate) use self::symbols::{OutlineSymbol, SymbolKind, extract_symbols, filter_symbols};

/// Maximum number of result rows displayed inside the scrollable Quick Open modal window.
pub(crate) const DEFAULT_MAX_VISIBLE_ROWS: usize = 10;

/// Maximum number of ranked matches materialized per query refresh.
pub(crate) const MAX_QUERY_RESULTS: usize = 128;

/// Kind-specific payload backing one rendered Quick Open row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenItemKind {
    File {
        path: String,
    },
    Command {
        id: &'static str,
        action: QuickOpenAction,
    },
    PluginCommand {
        plugin_id: String,
        command_id: String,
        title: String,
    },
    Symbol {
        kind: SymbolKind,
        line: u64,
        col: u64,
        byte_offset: usize,
    },
}

/// Unified renderable Quick Open result row across Files, Commands, and Symbols modes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickOpenItem {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) badge: String,
    pub(crate) icon: IconSource,
    /// UTF-8 byte offsets of matched characters inside `title` (on valid char boundaries).
    pub(crate) match_positions: Vec<usize>,
    pub(crate) kind: QuickOpenItemKind,
}

/// Typed acceptance event emitted when the user presses `Enter` or clicks a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenAccept {
    OpenFile {
        path: String,
    },
    OpenFileAt {
        path: String,
        line: u64,
        col: u64,
    },
    GoToLine {
        line: u64,
        col: u64,
    },
    RunCommand {
        id: &'static str,
        action: QuickOpenAction,
    },
    RunPluginCommand {
        plugin_id: String,
        command_id: String,
        title: String,
    },
    GoToSymbol {
        name: String,
        line: u64,
        col: u64,
        byte_offset: usize,
    },
}

/// Pure presentation state for the unified Quick Open modal (`Clone + Debug + Default`).
///
/// The background [`FileIndexCoordinator`] lives on the controller (`KodeWorkbench`), mirroring
/// `GlobalSearchEngine`, and feeds immutable `Arc<WorkspaceFileIndex>` snapshots into this state.
#[derive(Clone, Debug)]
pub(crate) struct QuickOpenState {
    pub(crate) open: bool,
    pub(crate) all_mode: bool,
    pub(crate) keep_open: bool,
    pub(crate) query: String,
    pub(crate) selected: usize,
    pub(crate) scroll_offset: usize,
    pub(crate) max_visible: usize,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    pub(crate) workspace_gen: u64,
    pub(crate) index: Arc<WorkspaceFileIndex>,
    pub(crate) active_line_count: u64,
    pub(crate) active_line_max_col: u64,
    pub(crate) active_symbols: Vec<OutlineSymbol>,
    pub(crate) items: Vec<QuickOpenItem>,
    pub(crate) go_to_line: Result<GoToLinePreview, GoToLineError>,
    pub(crate) mru: mru::QuickOpenMru,
    pub(crate) keymap_preset: crate::workbench_app::picker::KeymapPreset,
    pub(crate) keymap_overrides: Vec<(String, String)>,
    pub(crate) plugin_commands: Vec<plugin_commands::PluginCommandEntry>,
}

impl Default for QuickOpenState {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickOpenState {
    /// Creates a closed Quick Open state with an empty index and 10-row viewport cap.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            open: false,
            all_mode: false,
            keep_open: false,
            query: String::new(),
            selected: 0,
            scroll_offset: 0,
            max_visible: DEFAULT_MAX_VISIBLE_ROWS,
            loading: false,
            error: None,
            workspace_gen: 0,
            index: Arc::new(WorkspaceFileIndex::default()),
            active_line_count: 1,
            active_line_max_col: 0,
            active_symbols: Vec::new(),
            items: Vec::new(),
            go_to_line: Err(GoToLineError::Empty),
            mru: mru::QuickOpenMru::default(),
            keymap_preset: crate::workbench_app::picker::KeymapPreset::default(),
            keymap_overrides: Vec::new(),
            plugin_commands: Vec::new(),
        }
    }

    /// Syncs the active keymap preset and refreshes Command Palette badges immediately.
    pub(crate) fn set_keymap_preset(&mut self, preset: crate::workbench_app::picker::KeymapPreset) {
        self.keymap_preset = preset;
        if self.open && self.mode() == QuickOpenMode::Commands {
            self.refresh_results();
        }
    }

    /// Returns the active mode derived from `self.query`'s prefix or `all_mode`.
    #[must_use]
    pub(crate) fn mode(&self) -> QuickOpenMode {
        let parsed = QuickOpenMode::from_query(&self.query);
        if self.all_mode && parsed == QuickOpenMode::Files {
            QuickOpenMode::All
        } else {
            parsed
        }
    }

    /// Opens the modal in the requested mode and refreshes its result list immediately.
    ///
    /// `Ctrl+E` opens `RecentFiles`, which preselects the previous file so repeated `Ctrl+E` taps
    /// bounce between the two most-recently-used files without any extra arrow-key work.
    pub(crate) fn open_with_mode(&mut self, mode: QuickOpenMode) {
        self.open = true;
        self.all_mode = mode == QuickOpenMode::All;
        self.query = mode.prefix().to_owned();
        self.selected = 0;
        self.scroll_offset = 0;
        self.error = None;
        self.refresh_results();
        if mode == QuickOpenMode::RecentFiles {
            self.selected = usize::from(self.items.len() > 1);
            self.ensure_selected_visible();
        }
    }

    /// Closes the modal cleanly and resets selection and scroll window state.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.all_mode = false;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.error = None;
        self.items.clear();
        self.go_to_line = Err(GoToLineError::Empty);
    }

    /// Switches mode while keeping the modal open.
    pub(crate) fn switch_mode(&mut self, mode: QuickOpenMode) {
        self.all_mode = mode == QuickOpenMode::All;
        let inner = QuickOpenMode::strip_prefix(&self.query).to_owned();
        let next = if mode == QuickOpenMode::GoToLine {
            mode.prefix().to_owned()
        } else {
            format!("{}{}", mode.prefix(), inner)
        };
        self.set_query(next);
    }

    /// Replaces the query, resets selection/scroll to `0`, and recomputes visible matches.
    pub(crate) fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.scroll_offset = 0;
        self.error = None;
        self.refresh_results();
    }

    /// Appends committed text (filtering control chars) and resets selection to `0`.
    pub(crate) fn push_text(&mut self, text: &str) -> bool {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        self.query.push_str(&filtered);
        self.selected = 0;
        self.scroll_offset = 0;
        self.error = None;
        self.refresh_results();
        true
    }

    /// Deletes the trailing scalar character from the query and resets selection to `0`.
    pub(crate) fn pop_char(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.selected = 0;
        self.scroll_offset = 0;
        self.error = None;
        self.refresh_results();
        true
    }

    /// Installs a generation-checked file index snapshot, discarding stale generations.
    pub(crate) fn apply_index_snapshot(&mut self, snapshot: Arc<WorkspaceFileIndex>) -> bool {
        if snapshot.workspace_gen() < self.workspace_gen {
            return false;
        }
        self.workspace_gen = snapshot.workspace_gen();
        self.index = snapshot;
        self.loading = false;
        if self.open && matches!(self.mode(), QuickOpenMode::All | QuickOpenMode::Files) {
            self.refresh_results();
        }
        true
    }

    /// Resets workspace generation and clears stale file results when switching workspaces.
    pub(crate) fn set_workspace_gen(&mut self, workspace_gen: u64) {
        if self.workspace_gen == workspace_gen {
            return;
        }
        self.workspace_gen = workspace_gen;
        self.index = Arc::new(WorkspaceFileIndex::from_paths(Vec::new(), workspace_gen));
        self.loading = true;
        self.selected = 0;
        self.scroll_offset = 0;
        if self.open && matches!(self.mode(), QuickOpenMode::All | QuickOpenMode::Files) {
            self.refresh_results();
        }
    }

    /// Updates active document metadata used by `:line[:col]` clamping and `@` symbols.
    pub(crate) fn set_active_document_context(
        &mut self,
        path: &str,
        source: &str,
        line_count: u64,
    ) {
        self.active_line_count = line_count.max(1);
        self.active_line_max_col = source.lines().map(|l| l.len() as u64).max().unwrap_or(0);
        self.active_symbols = extract_symbols(path, source);
        if self.open
            && matches!(
                self.mode(),
                QuickOpenMode::GoToLine | QuickOpenMode::Symbols
            )
        {
            self.refresh_results();
        }
    }

    /// Moves selection down by one with wrap-around and keeps it inside the scroll window.
    pub(crate) fn select_next(&mut self) {
        if self.items.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = if self.selected + 1 >= self.items.len() {
            0
        } else {
            self.selected + 1
        };
        self.ensure_selected_visible();
    }

    /// Moves selection up by one with wrap-around and keeps it inside the scroll window.
    pub(crate) fn select_prev(&mut self) {
        if self.items.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = if self.selected == 0 {
            self.items.len() - 1
        } else {
            self.selected - 1
        };
        self.ensure_selected_visible();
    }

    /// Moves selection by one page (`max_visible` rows), clamping at list bounds.
    pub(crate) fn select_page(&mut self, forward: bool) {
        if self.items.is_empty() {
            return;
        }
        let step = self.max_visible.max(1);
        let max_idx = self.items.len() - 1;
        self.selected = if forward {
            self.selected.saturating_add(step).min(max_idx)
        } else {
            self.selected.saturating_sub(step)
        };
        self.ensure_selected_visible();
    }

    /// Jumps selection directly to the first or last row.
    pub(crate) fn select_edge(&mut self, to_end: bool) {
        if self.items.is_empty() {
            return;
        }
        self.selected = if to_end { self.items.len() - 1 } else { 0 };
        self.ensure_selected_visible();
    }

    /// Returns `(scroll_offset, visible_items)` capped at `max_visible`.
    #[must_use]
    pub(crate) fn visible_window(&self) -> (usize, &[QuickOpenItem]) {
        let cap = self.max_visible.max(1);
        let start = self.scroll_offset.min(self.items.len());
        let end = start.saturating_add(cap).min(self.items.len());
        (start, &self.items[start..end])
    }

    /// Accepts the currently selected entry (or active `:line[:col]` preview).
    pub(crate) fn accept_selected(&mut self) -> Option<QuickOpenAccept> {
        self.accept_selected_with_keep_open(self.keep_open)
    }

    /// Accepts the currently selected entry, keeping the modal open when `keep_open` is `true`.
    pub(crate) fn accept_selected_with_keep_open(
        &mut self,
        keep_open: bool,
    ) -> Option<QuickOpenAccept> {
        if self.mode() == QuickOpenMode::GoToLine {
            let preview = self.go_to_line.as_ref().ok()?.clone();
            if !keep_open {
                self.close();
            }
            return Some(QuickOpenAccept::GoToLine {
                line: preview.line,
                col: preview.col,
            });
        }
        self.accept_index_with_keep_open(self.selected, keep_open)
    }

    /// Accepts a specific row index, keeping the modal open when `keep_open` is `true`.
    pub(crate) fn accept_index_with_keep_open(
        &mut self,
        index: usize,
        keep_open: bool,
    ) -> Option<QuickOpenAccept> {
        let item = self.items.get(index)?.clone();
        let accepted = match item.kind {
            QuickOpenItemKind::File { path } => {
                let target = parse_path_with_position(QuickOpenMode::strip_prefix(&self.query));
                if let Some(line) = target.line {
                    QuickOpenAccept::OpenFileAt {
                        path,
                        line,
                        col: target.col.unwrap_or(1),
                    }
                } else {
                    QuickOpenAccept::OpenFile { path }
                }
            }
            QuickOpenItemKind::Command { id, action } => QuickOpenAccept::RunCommand { id, action },
            QuickOpenItemKind::PluginCommand { plugin_id, command_id, title } => QuickOpenAccept::RunPluginCommand { plugin_id, command_id, title },
            QuickOpenItemKind::Symbol {
                line,
                col,
                byte_offset,
                ..
            } => QuickOpenAccept::GoToSymbol {
                name: item.title,
                line,
                col,
                byte_offset,
            },
        };
        if !keep_open {
            self.close();
        }
        Some(accepted)
    }

    /// Recomputes `items` or `go_to_line` from the active prefix mode and filter text.
    pub(crate) fn refresh_results(&mut self) {
        let inner = QuickOpenMode::strip_prefix(&self.query).to_owned();
        self.items.clear();
        match self.mode() {
            QuickOpenMode::All => self.refresh_all_results(&inner),
            QuickOpenMode::Files | QuickOpenMode::RecentFiles => self.refresh_file_results(&inner),
            QuickOpenMode::GoToLine => {
                let max_col = self.active_line_max_col;
                self.go_to_line = parse_go_to_line(&inner, self.active_line_count, |_| max_col);
            }
            QuickOpenMode::Commands => {
                self.items = commands_catalog::build_command_items(&inner, MAX_QUERY_RESULTS, self.keymap_preset, &self.keymap_overrides);
                plugin_commands::merge_into_commands(&mut self.items, &self.plugin_commands, &inner, MAX_QUERY_RESULTS);
                self.mru.sort_command_items(&mut self.items);
            }
            QuickOpenMode::Symbols => {
                self.items = filter_symbols(&self.active_symbols, &inner, MAX_QUERY_RESULTS)
                    .into_iter()
                    .map(|m| QuickOpenItem {
                        title: m.symbol.name.clone(),
                        subtitle: crate::workbench_app::i18n::tr_args(
                            "cmd-qo-symbol-loc",
                            &[
                                ("line", kode_core::i18n::ArgValue::Int(m.symbol.line as i64)),
                                ("col", kode_core::i18n::ArgValue::Int(m.symbol.col as i64)),
                            ],
                        ),
                        badge: m.symbol.kind.badge(),
                        icon: m.symbol.kind.icon_source(),
                        match_positions: m.match_positions,
                        kind: QuickOpenItemKind::Symbol {
                            kind: m.symbol.kind,
                            line: m.symbol.line,
                            col: m.symbol.col,
                            byte_offset: m.symbol.byte_offset,
                        },
                    })
                    .collect();
            }
        }
        if self.selected >= self.items.len() {
            self.selected = 0;
        }
        self.ensure_selected_visible();
    }

    /// Adjusts `scroll_offset` so `selected` always remains inside the visible row window.
    fn ensure_selected_visible(&mut self) {
        let cap = self.max_visible.max(1);
        if self.items.is_empty() { self.scroll_offset = 0; return; }
        if self.selected < self.scroll_offset { self.scroll_offset = self.selected; }
        else if self.selected >= self.scroll_offset.saturating_add(cap) { self.scroll_offset = self.selected + 1 - cap; }
    }
}
