// @author kongweiguang
#![deny(unsafe_code)]

//! Progressive smart selection (`Extend Selection` / `Shrink Selection`) and word navigation.

use crate::workbench_app::messages::WorkbenchState;

/// Progressively expands the active editor selection (`Ctrl+W`) and records history for shrinking.
pub(crate) fn extend_selection_smart(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('w');
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let Some((view_id, revision)) = controller.active_document_identity() else {
        return false;
    };
    let Ok(text) = controller.active_buffer_text() else {
        return false;
    };
    let view = controller.active_view_state();
    let anchor = (view.selection_anchor.unwrap_or(view.offset) as usize).min(text.len());
    let head = (view.offset as usize).min(text.len());
    let doc_key = (view_id.raw(), revision);
    let (next_start, next_end) =
        state
            .shell
            .w6
            .smart_select_history
            .extend(doc_key, &text, anchor, head);
    if next_start == next_end {
        controller.clear_active_selection();
        controller.set_active_cursor_offset(next_end as u64);
    } else {
        controller.select_byte_range(next_start as u64, next_end as u64);
    }
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    true
}

/// Unwinds the most recent smart selection expansion step (`Ctrl+Shift+W`).
pub(crate) fn shrink_selection_smart(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('w');
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let Some((view_id, revision)) = controller.active_document_identity() else {
        state.shell.w6.smart_select_history.clear();
        return false;
    };
    let view = controller.active_view_state();
    let anchor = view.selection_anchor.unwrap_or(view.offset) as usize;
    let head = view.offset as usize;
    let doc_key = (view_id.raw(), revision);
    let Some((prev_anchor, prev_head)) = state
        .shell
        .w6
        .smart_select_history
        .shrink(doc_key, anchor, head)
    else {
        return true;
    };
    if prev_anchor == prev_head {
        controller.clear_active_selection();
        controller.set_active_cursor_offset(prev_head as u64);
    } else {
        controller.select_byte_range(prev_anchor as u64, prev_head as u64);
    }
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

/// Clamps an arbitrary byte offset down to a valid UTF-8 character boundary.
fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Direction and selection mode for word-boundary navigation (`Ctrl+Left/Right`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WordMove {
    Prev,
    Next,
    ExtendPrev,
    ExtendNext,
}

/// Moves or extends the primary caret by one word step (`Ctrl+Left/Right` and `Ctrl+Shift+Left/Right`).
///
/// Collapses extra carets before stepping so selection mirrors stay coherent with the controller.
pub(super) fn move_cursor_by_word(state: &mut WorkbenchState, step: WordMove) -> bool {
    let (forward, extend) = match step {
        WordMove::Prev => (false, false),
        WordMove::Next => (true, false),
        WordMove::ExtendPrev => (false, true),
        WordMove::ExtendNext => (true, true),
    };
    if super::edit_entry::has_multi_cursors(state) {
        let proj = state
            .controller
            .try_borrow_mut()
            .ok()
            .map(|mut c| c.collapse_multicursor_mc().into_tuple());
        if let Some(proj) = proj {
            super::edit_entry::sync_mc_projection(state, proj);
        }
    }
    let wrap_cols = super::edit_entry::active_wrap_columns(state);
    let tab_width = super::edit_entry::active_tab_width(state);
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let Ok(text) = controller.active_buffer_text() else {
        return false;
    };
    let view = controller.active_view_state();
    let target = step_word_boundary(&text, (view.offset as usize).min(text.len()), forward) as u64;
    controller.place_cursor_at_byte(target, extend);
    if wrap_cols.is_some() {
        controller.set_active_cursor_offset_for_wrap(target, None, wrap_cols, tab_width);
        controller.lock_active_scroll_col_for_wrap();
    }
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    true
}

/// Advances or retreats `offset` across optional whitespace and one contiguous character-class run.
fn step_word_boundary(text: &str, offset: usize, forward: bool) -> usize {
    let offset = floor_char_boundary(text, offset);
    if forward {
        let mut iter = text[offset..].char_indices().peekable();
        while let Some(&(_, ch)) = iter.peek() {
            if word_class(ch) != 2 {
                break;
            }
            let _ = iter.next();
        }
        let Some((rel, first)) = iter.next() else {
            return text.len();
        };
        let cls = word_class(first);
        let mut end = offset + rel + first.len_utf8();
        for (idx, ch) in iter {
            if word_class(ch) != cls {
                break;
            }
            end = offset + idx + ch.len_utf8();
        }
        end
    } else {
        let mut iter = text[..offset].char_indices().rev().peekable();
        while let Some(&(_, ch)) = iter.peek() {
            if word_class(ch) != 2 {
                break;
            }
            let _ = iter.next();
        }
        let Some((idx, first)) = iter.next() else {
            return 0;
        };
        let cls = word_class(first);
        let mut start = idx;
        for (prev_idx, ch) in iter {
            if word_class(ch) != cls {
                break;
            }
            start = prev_idx;
        }
        start
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kpui::platform::PlatformEvent;
    use kpui::prelude::WindowId;

    use super::step_word_boundary;
    use crate::workbench_app::KodeWorkbench;
    use crate::workbench_app::input::{
        MOD_CONTROL, MOD_SHIFT, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, handle_platform_event,
    };
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::ActiveInput;

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

    fn new_state(label: &str, text: &str) -> (WorkbenchState, std::path::PathBuf) {
        let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-doc-nav-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("main.rs"), text).unwrap_or_else(|e| panic!("write: {e}"));
        let mut controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        controller
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
        state.shell.viewport_width = 1280.0;
        state.shell.viewport_height = 820.0;
        state.shell.active_input = ActiveInput::Editor;
        (state, dir)
    }

    fn key_down(vk: u32, mods: u16) -> PlatformEvent {
        PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        }
    }

    #[test]
    fn ctrl_home_end_and_ctrl_shift_home_end_navigate_and_select_doc_edges() {
        let sample = "fn main() {\n    let a = 1;\n    let b = 2;\n}\n";
        let len = sample.len() as u64;
        let (mut state, dir) = new_state("doc-edges", sample);
        let mid = sample.find("let a").unwrap_or(0) as u64 + 4;
        state
            .controller
            .borrow_mut()
            .place_cursor_at_byte(mid, false);

        // Ctrl+End jumps straight to EOF without retaining a selection.
        assert!(handle_platform_event(&mut state, &key_down(VK_END, MOD_CONTROL)));
        let view = state.controller.borrow().active_view_state();
        assert_eq!(view.offset, len);
        assert_eq!(view.selection_range(), None);

        // Ctrl+Home jumps straight to BOF (offset 0, Ln 1, Col 1).
        assert!(handle_platform_event(&mut state, &key_down(VK_HOME, MOD_CONTROL)));
        let view = state.controller.borrow().active_view_state();
        assert_eq!(view.offset, 0);
        assert_eq!(view.selection_range(), None);
        assert_eq!(
            state.controller.borrow().active_cursor_line_and_slice_byte(),
            Some((1, 0))
        );

        // Ctrl+Shift+End from mid-document selects [mid, len].
        state
            .controller
            .borrow_mut()
            .place_cursor_at_byte(mid, false);
        assert!(handle_platform_event(
            &mut state,
            &key_down(VK_END, MOD_CONTROL | MOD_SHIFT)
        ));
        let view = state.controller.borrow().active_view_state();
        assert_eq!(view.offset, len);
        assert_eq!(view.selection_range(), Some((mid, len)));

        // Ctrl+Shift+Home from mid-document selects [0, mid].
        state
            .controller
            .borrow_mut()
            .place_cursor_at_byte(mid, false);
        assert!(handle_platform_event(
            &mut state,
            &key_down(VK_HOME, MOD_CONTROL | MOD_SHIFT)
        ));
        let view = state.controller.borrow().active_view_state();
        assert_eq!(view.offset, 0);
        assert_eq!(view.selection_range(), Some((0, mid)));
        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_end_and_ctrl_home_scroll_long_document_to_bottom_and_top() {
        let mut body = String::new();
        for i in 0..120 {
            body.push_str(&format!("let line_{i:03} = {i};\n"));
        }
        let (mut state, dir) = new_state("doc-scroll", &body);
        state.controller.borrow_mut().set_viewport_metrics(15, 80);

        assert!(handle_platform_event(&mut state, &key_down(VK_END, MOD_CONTROL)));
        assert!(state.shell.editor_scroll_line >= 100);
        assert_eq!(
            state.controller.borrow().active_view_state().offset,
            body.len() as u64
        );

        assert!(handle_platform_event(&mut state, &key_down(VK_HOME, MOD_CONTROL)));
        assert_eq!(state.shell.editor_scroll_line, 0);
        assert_eq!(state.controller.borrow().active_view_state().offset, 0);
        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_left_right_and_shift_word_selection_step_on_word_boundaries() {
        assert_eq!(step_word_boundary("foo::bar baz", 0, true), 3);
        assert_eq!(step_word_boundary("foo::bar baz", 3, true), 5);
        assert_eq!(step_word_boundary("foo::bar baz", 5, true), 8);
        assert_eq!(step_word_boundary("foo::bar baz", 8, true), 12);
        assert_eq!(step_word_boundary("foo::bar baz", 12, false), 9);
        assert_eq!(step_word_boundary("foo::bar baz", 9, false), 5);
        assert_eq!(step_word_boundary("foo::bar baz", 5, false), 3);
        assert_eq!(step_word_boundary("foo::bar baz", 3, false), 0);

        let (mut state, dir) = new_state("word-nav", "alpha beta gamma\n");
        state.controller.borrow_mut().place_cursor_at_byte(0, false);
        assert!(handle_platform_event(
            &mut state,
            &key_down(VK_RIGHT, MOD_CONTROL | MOD_SHIFT)
        ));
        assert_eq!(
            state.controller.borrow().active_selected_text().as_deref(),
            Some("alpha")
        );
        assert!(handle_platform_event(&mut state, &key_down(VK_RIGHT, MOD_CONTROL)));
        assert_eq!(state.controller.borrow().active_view_state().offset, 10);
        assert_eq!(
            state.controller.borrow().active_view_state().selection_range(),
            None
        );
        assert!(handle_platform_event(
            &mut state,
            &key_down(VK_LEFT, MOD_CONTROL | MOD_SHIFT)
        ));
        assert_eq!(
            state.controller.borrow().active_selected_text().as_deref(),
            Some("beta")
        );
        assert!(handle_platform_event(&mut state, &key_down(VK_LEFT, MOD_CONTROL)));
        assert_eq!(state.controller.borrow().active_view_state().offset, 0);
        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }
}
