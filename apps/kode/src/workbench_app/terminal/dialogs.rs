// @author kongweiguang
#![deny(unsafe_code)]

//! State and pure policy helpers for terminal tab rename, close confirm, and multiline paste.

use kode_terminal::{TerminalConfirmClose, TerminalSessionId};

/// Maximum number of preview lines displayed inside the multiline paste confirmation modal.
pub(crate) const PASTE_PREVIEW_MAX_LINES: usize = 5;
/// Maximum Unicode scalar characters kept per preview line before appending an ellipsis.
const PASTE_PREVIEW_MAX_CHARS: usize = 120;

/// Editable inline state for renaming a single terminal session tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalRenameState {
    pub(crate) session_id: TerminalSessionId,
    pub(crate) draft: String,
    pub(crate) cursor_byte: usize,
    /// Mirrors Winc's pre-selected rename input so the first edit replaces the current title.
    pub(crate) select_all: bool,
}

impl TerminalRenameState {
    /// Opens inline rename initialized with `current_label` pre-selected.
    #[must_use]
    pub(crate) fn open(session_id: TerminalSessionId, current_label: &str) -> Self {
        let draft = current_label.to_owned();
        let cursor_byte = draft.len();
        Self {
            session_id,
            draft,
            cursor_byte,
            select_all: true,
        }
    }

    /// Inserts non-control characters at the caret, clearing the draft first when pre-selected.
    pub(crate) fn insert_text(&mut self, text: &str) -> bool {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        if self.select_all {
            self.draft.clear();
            self.cursor_byte = 0;
            self.select_all = false;
        }
        let pos = clamp_char_boundary(&self.draft, self.cursor_byte);
        self.draft.insert_str(pos, &filtered);
        self.cursor_byte = pos + filtered.len();
        true
    }

    /// Deletes the pre-selected draft or the scalar immediately before the caret.
    pub(crate) fn backspace(&mut self) -> bool {
        if self.select_all {
            let had = !self.draft.is_empty();
            self.draft.clear();
            self.cursor_byte = 0;
            self.select_all = false;
            return had;
        }
        let pos = clamp_char_boundary(&self.draft, self.cursor_byte);
        let Some(prev) = prev_char_boundary(&self.draft, pos) else {
            return false;
        };
        self.draft.drain(prev..pos);
        self.cursor_byte = prev;
        true
    }

    /// Deletes the pre-selected draft or the scalar immediately after the caret.
    pub(crate) fn delete(&mut self) -> bool {
        if self.select_all {
            let had = !self.draft.is_empty();
            self.draft.clear();
            self.cursor_byte = 0;
            self.select_all = false;
            return had;
        }
        let pos = clamp_char_boundary(&self.draft, self.cursor_byte);
        let Some(next) = next_char_boundary(&self.draft, pos) else {
            return false;
        };
        self.draft.drain(pos..next);
        true
    }

    /// Moves the caret one Unicode scalar left and clears the select-all flag.
    pub(crate) fn move_left(&mut self) {
        if self.select_all {
            self.cursor_byte = 0;
            self.select_all = false;
            return;
        }
        if let Some(prev) = prev_char_boundary(&self.draft, self.cursor_byte) {
            self.cursor_byte = prev;
        }
    }

    /// Moves the caret one Unicode scalar right and clears the select-all flag.
    pub(crate) fn move_right(&mut self) {
        if self.select_all {
            self.cursor_byte = self.draft.len();
            self.select_all = false;
            return;
        }
        if let Some(next) = next_char_boundary(&self.draft, self.cursor_byte) {
            self.cursor_byte = next;
        }
    }

    /// Moves the caret to the start of the draft.
    pub(crate) fn move_home(&mut self) {
        self.cursor_byte = 0;
        self.select_all = false;
    }

    /// Moves the caret to the end of the draft.
    pub(crate) fn move_end(&mut self) {
        self.cursor_byte = self.draft.len();
        self.select_all = false;
    }

    /// Re-selects the full rename draft (`Ctrl+A`).
    pub(crate) fn select_all_text(&mut self) {
        self.cursor_byte = self.draft.len();
        self.select_all = true;
    }

    /// Finalizes the draft; whitespace-only input yields `None` to restore the default tab name.
    #[must_use]
    pub(crate) fn commit(self) -> (TerminalSessionId, Option<String>) {
        let trimmed = self.draft.trim();
        let custom = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        (self.session_id, custom)
    }
}

/// Confirmation state for closing a single terminal tab under `TerminalConfirmClose`.
///
/// Defaults keyboard focus to `Cancel` so an accidental `Enter` never kills a busy session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingCloseConfirm {
    pub(crate) session_id: TerminalSessionId,
    pub(crate) label: String,
    pub(crate) has_foreground_child: bool,
    pub(crate) focus_cancel: bool,
}

impl PendingCloseConfirm {
    /// Creates a close confirmation modal with safe default focus on `Cancel`.
    #[must_use]
    pub(crate) const fn new(
        session_id: TerminalSessionId,
        label: String,
        has_foreground_child: bool,
    ) -> Self {
        Self {
            session_id,
            label,
            has_foreground_child,
            focus_cancel: true,
        }
    }
}

/// Confirmation state for pasting multiline text into a non-bracketed terminal session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingMultilinePaste {
    pub(crate) session_id: TerminalSessionId,
    pub(crate) text: String,
    pub(crate) line_count: usize,
    pub(crate) preview_lines: Vec<String>,
    pub(crate) suppress_for_session: bool,
}

impl PendingMultilinePaste {
    /// Builds a compact confirmation preview capturing the line count and up to 5 leading lines.
    #[must_use]
    pub(crate) fn new(session_id: TerminalSessionId, text: String) -> Self {
        let line_count = count_paste_lines(&text);
        let preview_lines = build_paste_preview_lines(&text, PASTE_PREVIEW_MAX_LINES);
        Self {
            session_id,
            text,
            line_count,
            preview_lines,
            suppress_for_session: false,
        }
    }
}

/// Evaluates whether closing a single terminal tab requires user confirmation.
#[must_use]
pub(crate) const fn should_confirm_close(
    policy: TerminalConfirmClose,
    has_foreground_child: bool,
) -> bool {
    match policy {
        TerminalConfirmClose::Always => true,
        TerminalConfirmClose::Running => has_foreground_child,
        TerminalConfirmClose::Never => false,
        _ => has_foreground_child,
    }
}

/// Guard flags governing whether multiline clipboard text needs confirmation before PTY write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PasteGuard {
    pub(crate) bracketed_paste: bool,
    pub(crate) suppressed: bool,
}

/// Returns `true` when pasting `text` risks accidental execution without `DEC ?2004h`.
#[must_use]
pub(crate) fn needs_multiline_paste_confirm(text: &str, guard: PasteGuard) -> bool {
    !guard.suppressed && !guard.bracketed_paste && (text.contains('\n') || text.contains('\r'))
}

/// Counts logical lines in clipboard text, treating CRLF, LF, and CR uniformly.
#[must_use]
pub(crate) fn count_paste_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized.lines().count().max(1)
}

/// Extracts up to `max_lines` compact single-line previews truncated to `PASTE_PREVIEW_MAX_CHARS`.
#[must_use]
pub(crate) fn build_paste_preview_lines(text: &str, max_lines: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .lines()
        .take(max_lines)
        .map(|line| {
            let mut chars = line.chars();
            let collected: String = chars.by_ref().take(PASTE_PREVIEW_MAX_CHARS).collect();
            if chars.next().is_some() {
                format!("{collected}\u{2026}")
            } else {
                collected
            }
        })
        .collect()
}

/// Clamps `byte_idx` downward onto a valid UTF-8 character boundary in `text`.
pub(crate) fn clamp_char_boundary(text: &str, byte_idx: usize) -> usize {
    let mut pos = byte_idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Returns the start byte of the scalar immediately before `pos`.
pub(crate) fn prev_char_boundary(text: &str, pos: usize) -> Option<usize> {
    let clamped = clamp_char_boundary(text, pos);
    if clamped == 0 {
        return None;
    }
    text[..clamped].char_indices().next_back().map(|(i, _)| i)
}

/// Returns the end byte of the scalar immediately after `pos`.
pub(crate) fn next_char_boundary(text: &str, pos: usize) -> Option<usize> {
    let clamped = clamp_char_boundary(text, pos);
    let ch = text[clamped..].chars().next()?;
    Some(clamped + ch.len_utf8())
}
