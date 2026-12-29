// @author kongweiguang
#![deny(unsafe_code)]

//! Editable single-line text input with cursor, selection, word jump, copy/cut/paste, and IME.
//!
//! Replaces append-only `String` drafts for search query, include glob, exclude glob, and replace
//! fields so keyboard navigation, selection replacement, clipboard paste, and Unicode editing
//! behave like a native desktop editor field.

const MOD_SHIFT: u16 = 0x0001;
const MOD_CONTROL: u16 = 0x0002;
const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_DELETE: u32 = 0x2E;
const VK_A: u32 = 0x41;
const VK_C: u32 = 0x43;
const VK_V: u32 = 0x56;
const VK_X: u32 = 0x58;

/// Outcome produced when routing one keystroke into a [`SingleLineInput`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SingleLineOutcome {
    /// Key was not owned by single-line editing.
    Ignored,
    /// Text content changed and callers should re-run filtering or sync mirrors.
    Changed,
    /// Only caret or selection moved.
    Moved,
    /// Caller should place the returned string onto the OS clipboard.
    Copy(String),
    /// Selection was removed and caller should place it onto the OS clipboard.
    Cut(String),
    /// Caller should read clipboard text and call [`SingleLineInput::paste`].
    PasteRequested,
    /// User pressed `Enter`.
    Submit,
    /// User pressed `Esc`.
    Cancel,
}

/// UTF-8 safe single-line text input model with selection anchor and caret offset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SingleLineInput {
    text: String,
    /// Caret UTF-8 byte offset (`0..=text.len()`, always on a char boundary).
    cursor: usize,
    /// Selection anchor UTF-8 byte offset when a non-empty or pending selection exists.
    anchor: Option<usize>,
}

impl SingleLineInput {
    /// Creates an empty single-line input.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Creates a single-line input initialized with `text` and caret placed at end.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_text(text: impl Into<String>) -> Self {
        let cleaned = sanitize_single_line(&text.into());
        let cursor = cleaned.len();
        Self {
            text: cleaned,
            cursor,
            anchor: None,
        }
    }

    /// Returns the live single-line text.
    #[must_use]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Returns the caret UTF-8 byte offset.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns the normalized `(start, end)` selection byte range when non-empty.
    #[must_use]
    pub(crate) fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let start = anchor.min(self.cursor).min(self.text.len());
        let end = anchor.max(self.cursor).min(self.text.len());
        (start < end).then_some((start, end))
    }

    /// Returns the currently selected text slice, if any.
    #[must_use]
    pub(crate) fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection_range()?;
        self.text.get(start..end)
    }

    /// Replaces the entire buffer content, placing the caret at end and clearing selection.
    pub(crate) fn set_text(&mut self, text: &str) {
        let cleaned = sanitize_single_line(text);
        self.text = cleaned;
        self.cursor = self.text.len();
        self.anchor = None;
    }

    /// Synchronizes `self` if an external mirror string mutated out-of-band.
    pub(crate) fn sync_from_external(&mut self, external: &str) {
        if self.text != external {
            self.set_text(external);
        }
    }

    /// Selects the entire field content.
    pub(crate) fn select_all(&mut self) {
        if self.text.is_empty() {
            self.cursor = 0;
            self.anchor = None;
        } else {
            self.anchor = Some(0);
            self.cursor = self.text.len();
        }
    }

    /// Inserts sanitized single-line text at the caret, replacing any active selection.
    pub(crate) fn insert_text(&mut self, raw: &str) -> bool {
        let cleaned = sanitize_single_line(raw);
        if cleaned.is_empty() {
            return false;
        }
        self.delete_selection_internal();
        let insert_at = clamp_char_boundary(&self.text, self.cursor);
        self.text.insert_str(insert_at, &cleaned);
        self.cursor = insert_at.saturating_add(cleaned.len());
        self.anchor = None;
        true
    }

    /// Pastes clipboard text by collapsing newlines into spaces and replacing active selection.
    #[cfg(test)]
    pub(crate) fn paste(&mut self, clipboard: &str) -> bool {
        let collapsed = clipboard.replace("\r\n", " ").replace(['\r', '\n'], " ");
        self.insert_text(&collapsed)
    }

    /// Deletes the active selection or the single scalar character before the caret.
    pub(crate) fn backspace(&mut self) -> bool {
        if self.delete_selection_internal() {
            return true;
        }
        let cursor = clamp_char_boundary(&self.text, self.cursor);
        if cursor == 0 {
            return false;
        }
        let prev = prev_char_boundary(&self.text, cursor);
        self.text.replace_range(prev..cursor, "");
        self.cursor = prev;
        self.anchor = None;
        true
    }

    /// Deletes the active selection or the single scalar character after the caret.
    pub(crate) fn delete(&mut self) -> bool {
        if self.delete_selection_internal() {
            return true;
        }
        let cursor = clamp_char_boundary(&self.text, self.cursor);
        if cursor >= self.text.len() {
            return false;
        }
        let next = next_char_boundary(&self.text, cursor);
        self.text.replace_range(cursor..next, "");
        self.cursor = cursor;
        self.anchor = None;
        true
    }

    /// Deletes the active selection or the previous word boundary.
    pub(crate) fn backspace_word(&mut self) -> bool {
        if self.delete_selection_internal() {
            return true;
        }
        let cursor = clamp_char_boundary(&self.text, self.cursor);
        if cursor == 0 {
            return false;
        }
        let prev = prev_word_boundary(&self.text, cursor);
        self.text.replace_range(prev..cursor, "");
        self.cursor = prev;
        self.anchor = None;
        true
    }

    /// Copies the active selection (or entire field when empty) without mutating text.
    #[must_use]
    pub(crate) fn copy_selection(&self) -> Option<String> {
        self.selected_text()
            .map(str::to_owned)
            .filter(|s| !s.is_empty())
    }

    /// Cuts the active selection, returning the removed text.
    pub(crate) fn cut_selection(&mut self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        let removed = self.text[start..end].to_owned();
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = None;
        Some(removed)
    }

    /// Returns `(prefix, selected, suffix)` slices for rendering caret and selection highlight.
    #[must_use]
    pub(crate) fn render_parts(&self) -> (&str, &str, &str) {
        if let Some((start, end)) = self.selection_range() {
            (&self.text[..start], &self.text[start..end], &self.text[end..])
        } else {
            let caret = clamp_char_boundary(&self.text, self.cursor);
            (&self.text[..caret], "", &self.text[caret..])
        }
    }

    /// Dispatches a Win32 key-down event into full single-line editing commands.
    pub(crate) fn handle_key(&mut self, virtual_key: u32, modifiers: u16) -> SingleLineOutcome {
        let shift = modifiers & MOD_SHIFT != 0;
        let ctrl = modifiers & MOD_CONTROL != 0;
        match virtual_key {
            VK_ESCAPE => SingleLineOutcome::Cancel,
            VK_RETURN => SingleLineOutcome::Submit,
            VK_A if ctrl => {
                self.select_all();
                SingleLineOutcome::Moved
            }
            VK_C if ctrl => self
                .copy_selection()
                .map_or(SingleLineOutcome::Moved, SingleLineOutcome::Copy),
            VK_X if ctrl => self
                .cut_selection()
                .map_or(SingleLineOutcome::Moved, SingleLineOutcome::Cut),
            VK_V if ctrl => SingleLineOutcome::PasteRequested,
            VK_BACK if ctrl => {
                if self.backspace_word() {
                    SingleLineOutcome::Changed
                } else {
                    SingleLineOutcome::Moved
                }
            }
            VK_BACK => {
                if self.backspace() {
                    SingleLineOutcome::Changed
                } else {
                    SingleLineOutcome::Moved
                }
            }
            VK_DELETE => {
                if self.delete() {
                    SingleLineOutcome::Changed
                } else {
                    SingleLineOutcome::Moved
                }
            }
            VK_LEFT => {
                let target = if ctrl {
                    prev_word_boundary(&self.text, self.cursor)
                } else if !shift && let Some((start, _)) = self.selection_range() {
                    start
                } else {
                    prev_char_boundary(&self.text, self.cursor)
                };
                self.update_caret(target, shift);
                SingleLineOutcome::Moved
            }
            VK_RIGHT => {
                let target = if ctrl {
                    next_word_boundary(&self.text, self.cursor)
                } else if !shift && let Some((_, end)) = self.selection_range() {
                    end
                } else {
                    next_char_boundary(&self.text, self.cursor)
                };
                self.update_caret(target, shift);
                SingleLineOutcome::Moved
            }
            VK_HOME => {
                self.update_caret(0, shift);
                SingleLineOutcome::Moved
            }
            VK_END => {
                let end = self.text.len();
                self.update_caret(end, shift);
                SingleLineOutcome::Moved
            }
            _ => SingleLineOutcome::Ignored,
        }
    }

    fn update_caret(&mut self, next: usize, extend_selection: bool) {
        let clamped = clamp_char_boundary(&self.text, next);
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            if self.anchor == Some(clamped) {
                self.anchor = None;
            }
        } else {
            self.anchor = None;
        }
        self.cursor = clamped;
    }

    fn delete_selection_internal(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = None;
        true
    }
}

/// Strips control characters (including CR/LF) so pasted or IME text remains single-line.
fn sanitize_single_line(raw: &str) -> String {
    raw.chars().filter(|ch| !ch.is_control()).collect()
}

fn clamp_char_boundary(text: &str, mut byte: usize) -> usize {
    byte = byte.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn prev_char_boundary(text: &str, byte: usize) -> usize {
    let clamped = clamp_char_boundary(text, byte);
    text[..clamped]
        .char_indices()
        .next_back()
        .map_or(0, |(idx, _)| idx)
}

fn next_char_boundary(text: &str, byte: usize) -> usize {
    let clamped = clamp_char_boundary(text, byte);
    text[clamped..]
        .chars()
        .next()
        .map_or(text.len(), |ch| clamped + ch.len_utf8())
}

fn prev_word_boundary(text: &str, byte: usize) -> usize {
    let mut idx = clamp_char_boundary(text, byte);
    while idx > 0 {
        let p = prev_char_boundary(text, idx);
        let ch = text[p..idx].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        idx = p;
    }
    while idx > 0 {
        let p = prev_char_boundary(text, idx);
        let ch = text[p..idx].chars().next().unwrap_or(' ');
        if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        idx = p;
    }
    idx
}

fn next_word_boundary(text: &str, byte: usize) -> usize {
    let mut idx = clamp_char_boundary(text, byte);
    while idx < text.len() {
        let n = next_char_boundary(text, idx);
        let ch = text[idx..n].chars().next().unwrap_or(' ');
        if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        idx = n;
    }
    while idx < text.len() {
        let n = next_char_boundary(text, idx);
        let ch = text[idx..n].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        idx = n;
    }
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_selection_copy_cut_and_paste_work_end_to_end() {
        let mut input = SingleLineInput::with_text("alpha beta gamma");
        assert_eq!(input.cursor(), 16);
        assert_eq!(input.handle_key(VK_LEFT, MOD_CONTROL), SingleLineOutcome::Moved);
        assert_eq!(input.cursor(), 11);
        assert_eq!(
            input.handle_key(VK_RIGHT, MOD_CONTROL | MOD_SHIFT),
            SingleLineOutcome::Moved
        );
        assert_eq!(input.selected_text(), Some("gamma"));
        assert_eq!(
            input.handle_key(VK_C, MOD_CONTROL),
            SingleLineOutcome::Copy("gamma".to_owned())
        );
        assert_eq!(
            input.handle_key(VK_X, MOD_CONTROL),
            SingleLineOutcome::Cut("gamma".to_owned())
        );
        assert_eq!(input.text(), "alpha beta ");
        assert!(input.paste("delta\nepsilon"));
        assert_eq!(input.text(), "alpha beta delta epsilon");
    }

    #[test]
    fn home_end_select_all_and_multibyte_backspace_stay_utf8_safe() {
        let mut input = SingleLineInput::with_text("你好世界");
        assert_eq!(input.handle_key(VK_HOME, 0), SingleLineOutcome::Moved);
        assert_eq!(input.cursor(), 0);
        assert_eq!(input.handle_key(VK_RIGHT, 0), SingleLineOutcome::Moved);
        assert!(input.insert_text("中"));
        assert_eq!(input.text(), "你中好世界");
        assert_eq!(input.handle_key(VK_A, MOD_CONTROL), SingleLineOutcome::Moved);
        assert_eq!(input.selected_text(), Some("你中好世界"));
        assert_eq!(input.handle_key(VK_BACK, 0), SingleLineOutcome::Changed);
        assert_eq!(input.text(), "");
        assert_eq!(input.cursor(), 0);
    }
}
