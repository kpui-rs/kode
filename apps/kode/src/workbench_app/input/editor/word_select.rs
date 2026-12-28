// @author kongweiguang
#![deny(unsafe_code)]

//! Word/line-wise selection extension shared by IDEA Ctrl+W.

use crate::workbench_app::messages::WorkbenchState;
/// Extends the editor selection by one word/line step for IDEA `Ctrl+W`.
pub(super) fn extend_selection_by_word(state: &mut WorkbenchState) -> bool {
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let Ok(text) = controller.active_buffer_text() else {
        return false;
    };
    let view = controller.active_view_state();
    let offset = (view.offset as usize).min(text.len());
    let (start, end) = match view.selection_range() {
        Some((s, e)) => {
            let s = (s as usize).min(text.len());
            let e = (e as usize).min(text.len());
            (s, next_word_boundary(&text, e))
        }
        None => {
            let s = prev_word_boundary(&text, offset);
            (s, next_word_boundary(&text, offset.max(s)))
        }
    };
    let start = floor_char_boundary(&text, start);
    let end = floor_char_boundary(&text, end.max(start));
    controller.select_byte_range(start as u64, end as u64);
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    true
}

/// Returns the character class used by word-wise selection extension.
fn word_class(ch: char) -> u8 {
    if ch.is_alphanumeric() || ch == '_' {
        1
    } else if ch.is_whitespace() {
        2
    } else {
        3
    }
}

/// Moves backward from `offset` to the start of the current or previous token.
fn prev_word_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    let mut start = offset;
    for (idx, ch) in text[..offset].char_indices().rev() {
        if idx >= start || word_class(ch) == 2 {
            break;
        }
        start = idx;
    }
    if start == offset && offset > 0 {
        let idx = text[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let cls = text[idx..].chars().next().map_or(0, word_class);
        for (i, ch) in text[..idx].char_indices().rev() {
            if word_class(ch) != cls {
                break;
            }
            start = i;
        }
    }
    start
}

/// Moves forward from `offset` to the end of the current or next token.
fn next_word_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    let mut iter = text[offset..].char_indices();
    let Some((_, first)) = iter.next() else {
        return offset;
    };
    let mut end = offset + first.len_utf8();
    let cls = word_class(first);
    for (idx, ch) in iter {
        if word_class(ch) != cls {
            break;
        }
        end = offset + idx + ch.len_utf8();
    }
    end
}

/// Clamps an arbitrary byte offset down to a valid UTF-8 character boundary.
fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}
