// @author kongweiguang
#![deny(unsafe_code)]

//! Unified cross-source navigation history (`path, line, col, scroll_line`), `typeDefinition`
//! shortcut routing, and `Ctrl+Alt+L` formatting dispatch.

use std::cell::RefCell;
use std::path::PathBuf;

use crate::workbench_app::messages::WorkbenchState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavSource {
    Lsp,
    Tab,
}

thread_local! {
    /// Tracks exact LIFO back/forward source order so `Alt+Left/Right` traverses both
    /// `lsp_bridge.nav` and `tabs_ui.nav_history` seamlessly in chronological order.
    static NAV_FORWARD_ORDER: RefCell<Vec<NavSource>> = const { RefCell::new(Vec::new()) };
    static NAV_BACK_ORDER: RefCell<Vec<NavSource>> = const { RefCell::new(Vec::new()) };
}

/// Resets per-thread unified navigation source order (used by deterministic tests).
#[cfg(test)]
pub(crate) fn reset_nav_order_for_test() {
    NAV_FORWARD_ORDER.with(|s| s.borrow_mut().clear());
    NAV_BACK_ORDER.with(|s| s.borrow_mut().clear());
}

/// Maximum entries retained in each direction of the unified navigation stack.
#[cfg(test)]
pub(crate) const MAX_UNIFIED_NAV_ENTRIES: usize = 128;

/// One navigation history point preserving exact cursor coordinates and viewport scroll line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnifiedNavEntry {
    pub(crate) path: PathBuf,
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) scroll_line: u64,
}

impl UnifiedNavEntry {
    /// Creates a 1-based `(line, col)` navigation entry paired with its viewport `scroll_line`.
    #[must_use]
    pub(crate) fn new(path: impl Into<PathBuf>, line: u64, col: u64, scroll_line: u64) -> Self {
        Self {
            path: path.into(),
            line: line.max(1),
            col: col.max(1),
            scroll_line,
        }
    }

    #[cfg(test)]
    fn is_same_spot(&self, other: &Self) -> bool {
        self.path == other.path && self.line == other.line && self.col == other.col
    }
}

/// Single back/forward navigation stack unifying Quick Open and LSP jump origins.
#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UnifiedNavigationHistory {
    back: Vec<UnifiedNavEntry>,
    forward: Vec<UnifiedNavEntry>,
}

#[cfg(test)]
impl UnifiedNavigationHistory {
    /// Creates an empty unified navigation history.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    /// Records a jump origin (Quick Open or LSP) and clears the forward stack.
    pub(crate) fn push(&mut self, entry: UnifiedNavEntry) {
        if self.back.last().is_some_and(|last| last.is_same_spot(&entry)) {
            if let Some(last) = self.back.last_mut() {
                last.scroll_line = entry.scroll_line;
            }
            return;
        }
        if self.back.len() >= MAX_UNIFIED_NAV_ENTRIES {
            self.back.remove(0);
        }
        self.back.push(entry);
        self.forward.clear();
    }

    /// Steps backward, pushing `current` onto the forward stack.
    pub(crate) fn go_back(&mut self, current: Option<UnifiedNavEntry>) -> Option<UnifiedNavEntry> {
        let target = self.back.pop()?;
        if let Some(cur) = current {
            if self.forward.len() >= MAX_UNIFIED_NAV_ENTRIES {
                self.forward.remove(0);
            }
            self.forward.push(cur);
        }
        Some(target)
    }

    /// Steps forward, pushing `current` back onto the back stack.
    pub(crate) fn go_forward(
        &mut self,
        current: Option<UnifiedNavEntry>,
    ) -> Option<UnifiedNavEntry> {
        let target = self.forward.pop()?;
        if let Some(cur) = current {
            if self.back.len() >= MAX_UNIFIED_NAV_ENTRIES {
                self.back.remove(0);
            }
            self.back.push(cur);
        }
        Some(target)
    }

    /// Returns the number of backward frames retained.
    #[must_use]
    pub(crate) fn back_len(&self) -> usize {
        self.back.len()
    }

    /// Returns the number of forward frames retained.
    #[must_use]
    pub(crate) fn forward_len(&self) -> usize {
        self.forward.len()
    }
}

/// Captures the active editor's exact `(path, line, col, scroll_line)` snapshot.
pub(super) fn capture_current_nav_entry(state: &WorkbenchState) -> Option<UnifiedNavEntry> {
    let controller = state.controller.try_borrow().ok()?;
    let (path, line, col) = controller.active_nav_location()?;
    let scroll_line = controller.active_view_state().scroll_line;
    Some(UnifiedNavEntry::new(path, line, col, scroll_line))
}

/// Records an explicit 1-based `(path, line, col)` origin and viewport scroll offset.
pub(crate) fn record_nav_origin_entry(
    state: &mut WorkbenchState,
    path: impl Into<PathBuf>,
    line: u64,
    col: u64,
    scroll_line: u64,
) {
    let path = path.into();
    let scroll_key = kode_lsp::NavLocation {
        path: path.to_string_lossy().replace('\\', "/"),
        line: line.max(1),
        col: col.max(1),
    };
    state
        .lsp_bridge
        .remember_origin_scroll(scroll_key, scroll_line);
    state
        .shell
        .w6
        .tabs_ui
        .nav_history
        .record(path, (line.max(1) as u32, col.max(1) as u32));
    NAV_BACK_ORDER.with(|s| s.borrow_mut().push(NavSource::Tab));
}

/// Records the active editor's exact 1-based `(path, line, col)` location and scroll offset.
pub(crate) fn record_nav_location(state: &mut WorkbenchState) {
    let Some(cur) = capture_current_nav_entry(state) else {
        return;
    };
    record_nav_origin_entry(state, cur.path, cur.line, cur.col, cur.scroll_line);
}

fn is_near_lsp(a: &kode_lsp::NavLocation, b: &UnifiedNavEntry) -> bool {
    let pb = b.path.to_string_lossy().replace('\\', "/");
    a.path == pb && a.line.abs_diff(b.line) < u64::from(crate::workbench_app::tabs_state::NAV_DEDUP_LINE_DISTANCE)
}

fn try_step_lsp(
    state: &mut WorkbenchState,
    current: Option<&UnifiedNavEntry>,
    forward: bool,
) -> Option<bool> {
    let cur = current?;
    let loc = kode_lsp::NavLocation {
        path: cur.path.to_string_lossy().replace('\\', "/"),
        line: cur.line,
        col: cur.col,
    };
    let checkpoint = state.lsp_bridge.navigation_checkpoint();
    let scroll_checkpoint = state.lsp_bridge.scroll_marks_snapshot();
    loop {
        let dest = if forward {
            state.lsp_bridge.navigate_forward(loc.clone())
        } else {
            state.lsp_bridge.navigate_back(loc.clone())
        };
        let Some(target) = dest else {
            state.lsp_bridge.restore_navigation_checkpoint(checkpoint);
            state.lsp_bridge.restore_scroll_marks(scroll_checkpoint);
            return None;
        };
        if is_near_lsp(&target, cur) {
            continue;
        }
        let saved_scroll = state.lsp_bridge.saved_scroll_for(&target);
        let open_res = state
            .controller
            .try_borrow_mut()
            .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
            .and_then(|mut c| {
                c.open_lsp_location(&target)?;
                if let Some(line) = saved_scroll {
                    c.restore_lsp_scroll_line(line);
                } else {
                    c.center_active_cursor_in_viewport();
                }
                Ok(c.active_view_state().scroll_line)
            });
        match open_res {
            Ok(next_scroll) => {
                state.shell.editor_scroll_line = next_scroll;
                return Some(true);
            }
            Err(err) if err == crate::workbench_app::i18n::tr("dialog-lsp-controller-busy") => {
                state.lsp_bridge.restore_navigation_checkpoint(checkpoint);
                state.lsp_bridge.restore_scroll_marks(scroll_checkpoint);
                state.shell.notice = Some(err);
                return Some(true);
            }
            Err(_) => {
                // Gracefully skip deleted or moved files without corrupting the history stack.
                continue;
            }
        }
    }
}

fn try_step_tab(
    state: &mut WorkbenchState,
    current: Option<&UnifiedNavEntry>,
    forward: bool,
) -> Option<bool> {
    let tab_cur = current.map(|cur| (cur.path.clone(), cur.line as u32, cur.col as u32));
    loop {
        let candidate = if forward {
            state.shell.w6.tabs_ui.nav_history.pop_forward_raw()
        } else {
            state.shell.w6.tabs_ui.nav_history.pop_back_raw()
        };
        let (path, line, col) = candidate?;
        if tab_cur.as_ref().is_some_and(|cur| {
            crate::workbench_app::tabs_state::NavigationHistory::is_near(
                &(path.clone(), line, col),
                cur,
            )
        }) {
            continue;
        }
        let scroll_key = kode_lsp::NavLocation {
            path: path.to_string_lossy().replace('\\', "/"),
            line: u64::from(line.max(1)),
            col: u64::from(col.max(1)),
        };
        let saved_scroll = state.lsp_bridge.saved_scroll_for(&scroll_key);
        let opened = state.controller.try_borrow_mut().ok().and_then(|mut c| {
            c.open_file_at(&scroll_key.path, scroll_key.line, scroll_key.col).ok()?;
            if let Some(scroll_line) = saved_scroll {
                c.restore_lsp_scroll_line(scroll_line);
            } else {
                c.center_active_cursor_in_viewport();
            }
            Some(c.active_view_state().scroll_line)
        });
        let Some(next_scroll) = opened else {
            // Gracefully skip deleted or unreadable files and continue walking history.
            continue;
        };
        state.shell.editor_scroll_line = next_scroll;
        if let Some(cur) = tab_cur {
            if forward {
                state.shell.w6.tabs_ui.nav_history.push_back_dedup(cur);
            } else {
                state.shell.w6.tabs_ui.nav_history.push_forward_dedup(cur);
            }
        }
        return Some(true);
    }
}

/// Navigates backward or forward across both `lsp_bridge.nav` and `tabs_ui.nav_history`,
/// preserving exact LIFO ordering, centering vertically, skipping missing files, and notifying
/// when already at the oldest or newest entry.
pub(crate) fn navigate_unified_history(state: &mut WorkbenchState, forward: bool) -> bool {
    let current = capture_current_nav_entry(state);
    if let Some(cur) = &current {
        let origin = kode_lsp::NavLocation {
            path: cur.path.to_string_lossy().replace('\\', "/"),
            line: cur.line,
            col: cur.col,
        };
        state
            .lsp_bridge
            .remember_origin_scroll(origin, cur.scroll_line);
    }

    let preferred = if forward {
        NAV_FORWARD_ORDER.with(|s| s.borrow_mut().pop())
    } else {
        NAV_BACK_ORDER.with(|s| s.borrow_mut().pop())
    };
    let order = match preferred {
        Some(NavSource::Tab) => [NavSource::Tab, NavSource::Lsp],
        Some(NavSource::Lsp) | None => [NavSource::Lsp, NavSource::Tab],
    };

    for source in order {
        let stepped = match source {
            NavSource::Lsp => try_step_lsp(state, current.as_ref(), forward),
            NavSource::Tab => try_step_tab(state, current.as_ref(), forward),
        };
        if let Some(handled) = stepped {
            if forward {
                NAV_BACK_ORDER.with(|s| s.borrow_mut().push(source));
            } else {
                NAV_FORWARD_ORDER.with(|s| s.borrow_mut().push(source));
            }
            return handled;
        }
    }
    let key = if forward {
        "editor-nav-history-newest"
    } else {
        "editor-nav-history-oldest"
    };
    state.shell.notice = Some(crate::workbench_app::i18n::tr(key));
    false
}

/// Returns whether the editor currently owns keyboard focus (not Explorer or a blocking overlay).
pub(super) fn editor_has_rename_focus(state: &WorkbenchState) -> bool {
    !super::super::has_blocking_overlay(state)
        && state.shell.active_input == crate::workbench_app::shell_state::ActiveInput::Editor
        && !state.shell.w6.explorer_tree_focused
        && !state.shell.w6.explorer_filter_focused
}

/// Triggers `Shift+F6` LSP Rename Symbol with preflight prepare check when editor is focused.
pub(super) fn trigger_editor_rename_symbol(state: &mut WorkbenchState) -> bool {
    let prepare = state
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|c| c.lsp_prepare_rename_snapshot());
    match prepare {
        Ok(_snap) => crate::workbench_app::input::diff_lsp_events::handle_rename_preview(state),
        Err(err) => {
            state.shell.notice = Some(err);
            true
        }
    }
}

/// Triggers `textDocument/typeDefinition` (`Ctrl+Shift+B`) using the live LSP navigation lane.
pub(super) fn trigger_type_definition(state: &mut WorkbenchState) -> bool {
    let has_lsp = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.lsp_is_running());
    if !has_lsp {
        state.shell.notice = Some("Type Definition requires an active language server".to_owned());
        return true;
    }
    crate::workbench_app::input::diff_lsp_events::handle_go_to_type_definition(state)
}

/// Triggers formatting (`Ctrl+Alt+L` / `Shift+Alt+F`), supporting selection range formatting
/// and external CLI formatter fallback when no LSP formatter is active.
pub(super) fn trigger_format_shortcut(state: &mut WorkbenchState) -> bool {
    crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state)
}
