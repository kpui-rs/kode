// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `560px` Floating Picker state machine across all 8 modes with zero-IO open and rollback.

#![cfg_attr(not(test), allow(dead_code, reason = "Unified Picker state wired into input/messages during Wave F integration"))]

pub(crate) mod double_shift;
pub(crate) mod esc_stack;
pub(crate) mod key_recorder;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use self::double_shift::{DOUBLE_SHIFT_MAX_GAP_MS, DoubleShiftDetector};
#[cfg(test)]
pub(crate) use self::esc_stack::{EscContext, EscLayer, resolve_esc_target};
pub(crate) use self::key_recorder::{KeyChordRecorderState, KeymapPreset, RECORDER_MODAL_W_PX};
#[cfg(test)]
pub(crate) use self::key_recorder::{
    PresetSwitchDecision, RecordedBinding, UserKeymapFile, detect_binding_conflict,
};

/// Canonical default picker width (`kode/10` section 1).
pub(crate) const PICKER_WIDTH_PX: f32 = 560.0;
/// Total horizontal margin when clamping picker inside narrow windows (`< 600px`).
pub(crate) const PICKER_H_MARGIN_PX: f32 = 32.0;
/// Narrow window threshold switching from fixed `560px` to `window_w - 32px`.
pub(crate) const PICKER_NARROW_WINDOW_PX: f32 = 600.0;
/// Input bar height in logical pixels.
pub(crate) const PICKER_BAR_H_PX: f32 = 36.0;
/// Standard single-line result row height.
pub(crate) const PICKER_ROW_H_PX: f32 = 24.0;
/// Two-line result row height (for `RecentLocations` snippet preview).
pub(crate) const PICKER_TWO_LINE_ROW_H_PX: f32 = 38.0;
/// Outer inner padding inside the picker card.
pub(crate) const PICKER_PAD_PX: f32 = 6.0;
/// Corner radius matching `RADIUS_BAR`.
pub(crate) const PICKER_RADIUS_BAR_PX: f32 = 10.0;
/// Top anchor offset (`TOP_BAR 34.0 + 18.0`).
pub(crate) const PICKER_TOP_OFFSET_PX: f32 = 52.0;
/// Maximum simultaneously visible rows before overlay scrollbar activates.
pub(crate) const PICKER_MAX_VISIBLE_ROWS: usize = 12;

/// Computes responsive picker width (`560px` or `window_w - 32px` on narrow windows).
#[must_use]
pub(crate) fn picker_width_for(window_w: f32) -> f32 {
    if window_w < PICKER_NARROW_WINDOW_PX {
        (window_w - PICKER_H_MARGIN_PX).max(240.0)
    } else {
        PICKER_WIDTH_PX
    }
}

/// All unified Floating Picker modes routed seamlessly without flicker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PickerMode {
    /// No prefix / `Double Shift` / `Ctrl+Shift+N`.
    #[default]
    SearchEverywhere,
    /// `>` prefix / `Ctrl+Shift+A`.
    FindAction,
    /// `@` prefix / `Ctrl+F12`.
    FileStructure,
    /// `#` prefix / `Ctrl+Alt+Shift+N`.
    WorkspaceSymbol,
    /// `:` prefix / `Ctrl+G`.
    GoToLine,
    /// `Ctrl+E`.
    RecentFiles,
    /// `Ctrl+Shift+E` (2-line `38px` snippet preview).
    RecentLocations,
    /// `Shift+F11`.
    Bookmarks,
    /// Recent toast/error notifications history.
    RecentNotices,
    /// `?` prefix help overlay.
    Help,
}

impl PickerMode {
    /// Derives mode from the leading ASCII or Chinese full-width prefix character.
    #[must_use]
    pub(crate) fn from_query(query: &str) -> Self {
        let mut chars = query.chars();
        match chars.next() {
            Some('>' | '\u{ff1e}') => Self::FindAction,
            Some('@' | '\u{ff20}') => Self::FileStructure,
            Some('#' | '\u{ff03}') => Self::WorkspaceSymbol,
            Some(':' | '\u{ff1a}') => Self::GoToLine,
            Some('?' | '\u{ff1f}') => Self::Help,
            _ => Self::SearchEverywhere,
        }
    }

    /// Strips any leading ASCII or full-width mode prefix from `query`.
    #[must_use]
    pub(crate) fn strip_prefix(query: &str) -> &str {
        let mut chars = query.chars();
        match chars.next() {
            Some('>' | '\u{ff1e}' | '@' | '\u{ff20}' | '#' | '\u{ff03}' | ':' | '\u{ff1a}'
                | '?' | '\u{ff1f}') => chars.as_str(),
            _ => query,
        }
    }

    /// Returns the row height for this mode (`38px` for `RecentLocations`, `24px` otherwise).
    #[must_use]
    pub(crate) const fn row_height_px(self) -> f32 {
        match self {
            Self::RecentLocations => PICKER_TWO_LINE_ROW_H_PX,
            _ => PICKER_ROW_H_PX,
        }
    }

    /// Returns the localized placeholder hint shown inside the `36px` input bar.
    #[must_use]
    pub(crate) const fn placeholder(self) -> &'static str {
        match self {
            Self::SearchEverywhere => "Search files, symbols, or type >, @, #, :",
            Self::FindAction => "Find action (>)",
            Self::FileStructure => "Go to symbol in file (@)",
            Self::WorkspaceSymbol => "Go to workspace symbol (#)",
            Self::GoToLine => "Line[:Col] or +N / -N (:)",
            Self::RecentFiles => "Recent files and projects",
            Self::RecentLocations => "Recent locations",
            Self::Bookmarks => "Bookmarks",
            Self::RecentNotices => "Recent notifications",
            Self::Help => "Prefixes: > action, @ file symbol, # workspace symbol, : line",
        }
    }
}

/// Parsed Go-to-Line target supporting `line`, `line:col`, `+delta`, and `-delta`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineJumpTarget {
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) clamped: bool,
}

/// Parses `:line[:col]` or relative `:+N` / `:-N` without touching file contents.
#[must_use]
pub(crate) fn parse_go_to_target(
    raw: &str,
    current_line: u64,
    max_line: u64,
) -> Option<LineJumpTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let safe_max = max_line.max(1);
    if let Some(rel) = trimmed.strip_prefix('+') {
        let delta: u64 = rel.trim().parse().ok()?;
        let target = current_line.saturating_add(delta).clamp(1, safe_max);
        return Some(LineJumpTarget {
            line: target,
            col: 1,
            clamped: current_line.saturating_add(delta) > safe_max,
        });
    }
    if let Some(rel) = trimmed.strip_prefix('-') {
        let delta: u64 = rel.trim().parse().ok()?;
        let target = current_line.saturating_sub(delta).clamp(1, safe_max);
        return Some(LineJumpTarget {
            line: target,
            col: 1,
            clamped: current_line <= delta,
        });
    }
    let mut parts = trimmed.split([':', '\u{ff1a}']);
    let line_raw: u64 = parts.next()?.trim().parse().ok()?;
    let col_raw: u64 = match parts.next() {
        Some(c) if !c.trim().is_empty() => c.trim().parse().ok()?,
        _ => 1,
    };
    if parts.next().is_some() || line_raw == 0 {
        return None;
    }
    let clamped_line = line_raw.clamp(1, safe_max);
    let clamped_col = col_raw.max(1);
    Some(LineJumpTarget {
        line: clamped_line,
        col: clamped_col,
        clamped: clamped_line != line_raw,
    })
}

/// Captures exact editor state before live line/symbol preview for lossless `Esc` rollback.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewRollbackGuard {
    pub(crate) tab_id: u64,
    pub(crate) orig_line: u64,
    pub(crate) orig_col: u64,
    pub(crate) orig_scroll_line: f64,
    pub(crate) orig_selection: Option<(usize, usize)>,
}

/// Lightweight picker row carrying optional keycap pill, Git badge, and inline gear action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerRow {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) badge: Option<String>,
    pub(crate) keycap: Option<String>,
    pub(crate) allows_rebind_gear: bool,
}

/// Outcome returned when accepting or dismissing the unified Floating Picker.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PickerDismissOutcome {
    /// Restores editor viewport/caret to saved `PreviewRollbackGuard`.
    RolledBack(Option<PreviewRollbackGuard>),
    /// Commits jump and returns original location to push onto `NavHistory`.
    Committed { nav_origin: Option<PreviewRollbackGuard> },
}

/// Pure presentation state for the unified `560px` Floating Picker (never calls `read_text()`).
#[derive(Clone, Debug, Default)]
pub(crate) struct PickerState {
    pub(crate) open: bool,
    pub(crate) mode: PickerMode,
    pub(crate) query: String,
    pub(crate) rows: Vec<PickerRow>,
    pub(crate) selected: usize,
    pub(crate) scroll_offset: usize,
    pub(crate) active_line_count: u64,
    pub(crate) active_cursor_line: u64,
    pub(crate) preview_guard: Option<PreviewRollbackGuard>,
    pub(crate) recorder: KeyChordRecorderState,
}

impl PickerState {
    /// Opens the picker using O(1) metadata only — strictly zero `read_text()` disk I/O.
    pub(crate) fn open_zero_io(
        &mut self,
        mode: PickerMode,
        active_line_count: u64,
        guard: Option<PreviewRollbackGuard>,
    ) {
        self.open = true;
        self.mode = mode;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.active_line_count = active_line_count.max(1);
        self.active_cursor_line = guard.as_ref().map_or(1, |g| g.orig_line);
        self.preview_guard = guard;
    }

    /// Updates query text and switches mode seamlessly based on leading prefix.
    pub(crate) fn set_query(&mut self, query: String) {
        let has_prefix = matches!(
            query.chars().next(),
            Some('>' | '\u{ff1e}' | '@' | '\u{ff20}' | '#' | '\u{ff03}' | ':' | '\u{ff1a}'
                | '?' | '\u{ff1f}')
        );
        if has_prefix {
            self.mode = PickerMode::from_query(&query);
        }
        self.query = query;
        self.selected = 0;
        self.scroll_offset = 0;
    }

    /// Computes live Go-to-Line preview target when in `PickerMode::GoToLine`.
    #[must_use]
    pub(crate) fn live_line_target(&self) -> Option<LineJumpTarget> {
        if self.mode != PickerMode::GoToLine {
            return None;
        }
        let body = PickerMode::strip_prefix(&self.query);
        parse_go_to_target(body, self.active_cursor_line, self.active_line_count)
    }

    /// Cancels preview and closes the picker, returning the guard to restore exact editor state.
    pub(crate) fn dismiss_with_rollback(&mut self) -> PickerDismissOutcome {
        self.open = false;
        self.recorder.cancel();
        PickerDismissOutcome::RolledBack(self.preview_guard.take())
    }

    /// Commits acceptance and returns the original origin to push onto `NavHistory`.
    pub(crate) fn accept_and_commit(&mut self) -> PickerDismissOutcome {
        self.open = false;
        PickerDismissOutcome::Committed {
            nav_origin: self.preview_guard.take(),
        }
    }

    /// Removes the currently selected entry (used by `Delete` in `RecentFiles`).
    pub(crate) fn remove_selected_row(&mut self) -> Option<PickerRow> {
        if self.selected >= self.rows.len() {
            return None;
        }
        let removed = self.rows.remove(self.selected);
        if self.selected >= self.rows.len() && !self.rows.is_empty() {
            self.selected = self.rows.len() - 1;
        }
        Some(removed)
    }

    /// Opens the inline keybind recorder for a command row's hover `⚙` button.
    pub(crate) fn open_inline_recorder(&mut self, action_id: String, current_chord: String) {
        self.recorder.begin(action_id, current_chord);
    }
}

/// Computes fuzzy file/command ranking score per `kode/10` section 5.1.
#[must_use]
pub(crate) fn fuzzy_score_path(
    query: &str,
    path: &str,
    is_open_tab: bool,
    recency_bonus: i32,
) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    let lower = path.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(lower.as_str());
    let depth = lower.bytes().filter(|&b| b == b'/').count() as i32;
    let mut score = if q.is_empty() {
        10
    } else if basename == q || basename.starts_with(&format!("{q}.")) {
        120
    } else if let Some(pos) = lower.find(&q) {
        let boundary = pos == 0 || matches!(lower.as_bytes()[pos - 1], b'/' | b'_' | b'-' | b'.');
        let base = 60 + if boundary { 15 } else { 0 };
        base - (pos.min(40) as i32)
    } else {
        subsequence_score(&q, &lower)?
    };
    if is_open_tab {
        score += 40;
    }
    score += recency_bonus.clamp(0, 30);
    score -= depth * 2;
    Some(score)
}

fn subsequence_score(needle: &str, haystack: &str) -> Option<i32> {
    let mut hay = haystack.bytes().enumerate();
    let mut score = 0_i32;
    let mut prev: Option<usize> = None;
    for target in needle.bytes() {
        let (idx, _) = hay.find(|&(_, b)| b == target)?;
        score += 4;
        if idx == 0 || matches!(haystack.as_bytes()[idx - 1], b'/' | b'_' | b'-' | b'.') {
            score += 15;
        }
        if let Some(p) = prev
            && idx == p + 1
        {
            score += 6;
        }
        prev = Some(idx);
    }
    Some(score)
}
