// @author kongweiguang
#![deny(unsafe_code)]

//! DD-06 regression tests covering multi-cursor `SelectionSet`, `Tab`/`Shift+Tab`, smart pairs,
//! `WrapMode::Word` hit-testing/navigation/scrolling, and full-surface non-coalescing IME.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_buffer::LineEnding;
use kode_editor::multicursor::MultiCursorCommand;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::CharInsertOutcome;
use crate::workbench_app::controller::KodeWorkbench;
use super::super::cursor::smart_home_rel_byte;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::WorkbenchState;

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const VK_TAB: u32 = 0x09;
const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_D: u32 = 0x44;
const VK_L: u32 = 0x4C;
const VK_U: u32 = 0x55;
const VK_Z: u32 = 0x5A;
const VK_K: u32 = 0x4B;

fn make_state(tag: &str, filename: &str, content: &str) -> (PathBuf, WorkbenchState) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-dd06-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join(filename), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file(filename)
        .unwrap_or_else(|e| panic!("open: {e}"));
    let win = WindowId::new(1, std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nz")));
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), win);
    (dir, state)
}

fn key_down(vk: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers,
    }
}

fn text_in(text: &str, from_ime: bool) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: text.to_owned(),
        from_ime,
    }
}

#[test]
fn dd06_multiline_tab_and_shift_tab_spaces_and_hard_tabs() {
    // Spaces mode.
    let (dir, mut state) = make_state("tab-spaces", "main.rs", "alpha\nbeta\ngamma\n");
    state.shell.settings.tab_size = 4;
    state.controller.borrow_mut().select_byte_range(0, 10);
    assert!(handle_platform_input(&mut state, &key_down(VK_TAB, 0)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "    alpha\n    beta\ngamma\n"
    );
    assert!(handle_platform_input(&mut state, &key_down(VK_TAB, MOD_SHIFT)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "alpha\nbeta\ngamma\n"
    );
    let _ = fs::remove_dir_all(&dir);

    // Hard Tab mode (detected from buffer leading tabs).
    let (dir2, mut state2) = make_state("tab-hard", "Makefile", "\talpha\n\tbeta\n");
    state2.controller.borrow_mut().select_byte_range(0, 12);
    assert!(handle_platform_input(&mut state2, &key_down(VK_TAB, 0)));
    assert_eq!(
        state2.controller.borrow().active_buffer_text().unwrap_or_default(),
        "\t\talpha\n\t\tbeta\n"
    );
    assert!(handle_platform_input(&mut state2, &key_down(VK_TAB, MOD_SHIFT)));
    assert_eq!(
        state2.controller.borrow().active_buffer_text().unwrap_or_default(),
        "\talpha\n\tbeta\n"
    );
    let _ = fs::remove_dir_all(&dir2);

    // Selection ending at col 0 skips trailing line, preserves selection, and undoes atomically.
    let (dir3, mut state3) = make_state("tab-col0", "lib.rs", "alpha\nbeta\ngamma\n");
    state3.shell.settings.tab_size = 2;
    state3.controller.borrow_mut().select_byte_range(0, 11);
    assert!(handle_platform_input(&mut state3, &key_down(VK_TAB, 0)));
    assert_eq!(
        state3.controller.borrow().active_buffer_text().unwrap_or_default(),
        "  alpha\n  beta\ngamma\n"
    );
    assert_eq!(state3.controller.borrow().active_view_state().selection_range(), Some((0, 15)));
    assert!(handle_platform_input(&mut state3, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(
        state3.controller.borrow().active_buffer_text().unwrap_or_default(),
        "alpha\nbeta\ngamma\n"
    );
    assert_eq!(state3.controller.borrow().active_view_state().selection_range(), Some((0, 11)));

    // Collapsed caret Shift+Tab dedents up to tab_size spaces without selecting the whole line.
    let (dir4, mut state4) = make_state("dedent-caret", "lib.rs", "    let x = 1;\n");
    state4.shell.settings.tab_size = 4;
    state4.controller.borrow_mut().place_cursor_at_byte(8, false);
    assert!(handle_platform_input(&mut state4, &key_down(VK_TAB, MOD_SHIFT)));
    assert_eq!(state4.controller.borrow().active_buffer_text().unwrap_or_default(), "let x = 1;\n");
    assert_eq!(state4.controller.borrow().active_view_state().offset, 4);
    assert_eq!(state4.controller.borrow().active_view_state().selection_range(), None);
    let _ = fs::remove_dir_all(&dir3);
    let _ = fs::remove_dir_all(&dir4);
}

#[test]
fn dd06_multicursor_toggle_comment_deduplicates_lines_and_undoes_atomically() {
    let (dir, mut state) = make_state("mc-comment", "Main.hs", "alpha = 1\nbeta = 2\ngamma = 3\n");
    state.shell.w6.editor_extra_carets = vec![4, 19];
    state.shell.w6.multi_cursor_count = 3;
    assert!(handle_platform_input(&mut state, &key_down(0xBF, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "-- alpha = 1\nbeta = 2\n-- gamma = 3\n"
    );
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "alpha = 1\nbeta = 2\ngamma = 3\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd06_ctrl_d_whole_word_replace_backspace_paste_and_single_undo() {
    let (dir, mut state) = make_state("mc-ctrl-d", "main.rs", "foo foobar foo baz foo\n");
    state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
    state.controller.borrow_mut().place_cursor_at_byte(1, false);
    // 1st Ctrl+D selects word `foo` with whole_word=true.
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_selected_text().as_deref(),
        Some("foo")
    );
    // 2nd & 3rd Ctrl+D skip `foobar` and select the 2 remaining whole-word `foo` occurrences.
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);

    // Typing replaces ALL 3 selected occurrences atomically.
    assert!(handle_platform_input(&mut state, &text_in("X", false)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "X foobar X baz X\n"
    );
    // Backspace deletes across ALL 3 cursors.
    assert!(handle_platform_input(&mut state, &key_down(VK_BACK, 0)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        " foobar  baz \n"
    );
    // Per-line multi-cursor paste distributes one line per cursor.
    let opts = state.controller.borrow().multicursor_edit_options(4, false);
    let proj = state
        .controller
        .borrow_mut()
        .apply_multicursor_command(&MultiCursorCommand::Paste("one\ntwo\nthree".to_owned()), &opts, true)
        .unwrap_or_else(|e| panic!("paste failed: {e}"));
    assert_eq!(proj.count, 3);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "one foobar two baz three\n"
    );
    // One Undo reverts the whole multi-cursor paste atomically.
    assert_eq!(state.controller.borrow_mut().undo_active(), Ok(true));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        " foobar  baz \n"
    );
    // Collapse back to 1 cursor, then verify Ctrl+Shift+L selects all occurrences and Esc clears
    // BOTH extra carets and extra selections.
    assert!(handle_platform_input(&mut state, &key_down(VK_ESCAPE, 0)));
    let fresh = "foo bar foo baz foo\n";
    let doc_len = state.controller.borrow().active_buffer_text().unwrap_or_default().len() as u64;
    state.controller.borrow_mut().select_byte_range(0, doc_len);
    assert!(handle_platform_input(&mut state, &text_in(fresh, false)));
    state.controller.borrow_mut().place_cursor_at_byte(1, false);
    assert!(handle_platform_input(&mut state, &key_down(VK_L, MOD_CONTROL | MOD_SHIFT)));
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);
    assert!(handle_platform_input(&mut state, &key_down(VK_ESCAPE, 0)));
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    assert!(state.shell.w6.editor_extra_selections.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd06_cursor_undo_ctrl_u_and_delete_line_ctrl_shift_k() {
    let (dir, mut state) = make_state("ctrl-u-k", "main.rs", "aaa\nbbb\naaa\n");
    state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
    state.controller.borrow_mut().place_cursor_at_byte(1, false);
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert_eq!(state.shell.w6.multi_cursor_count, 2);
    // Ctrl+U steps back to single selection without mutating text.
    assert!(handle_platform_input(&mut state, &key_down(VK_U, MOD_CONTROL)));
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "aaa\nbbb\naaa\n"
    );
    // Ctrl+Shift+K deletes the active line.
    assert!(handle_platform_input(&mut state, &key_down(VK_K, MOD_CONTROL | MOD_SHIFT)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "bbb\naaa\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd06_smart_pairs_rust_lifetime_apostrophe_backtick_double_delete_and_crlf_enter() {
    let (dir, mut state) = make_state("smart-pairs", "lib.rs", "fn f() {}\n");
    // Rust single quote does NOT auto-close (for lifetimes like `'a`).
    state.controller.borrow_mut().place_cursor_at_byte(9, false);
    assert_eq!(
        state.controller.borrow_mut().insert_char_with_pairs('\'', false),
        Ok(CharInsertOutcome::Inserted)
    );
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "fn f() {}'\n");
    let _ = state.controller.borrow_mut().undo_active();

    // Backtick auto-closes and Backspace double-deletes empty pair.
    state.controller.borrow_mut().place_cursor_at_byte(9, false);
    assert_eq!(
        state.controller.borrow_mut().insert_char_with_pairs('`', false),
        Ok(CharInsertOutcome::AutoClosedPair { open: '`', close: '`' })
    );
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "fn f() {}``\n");
    assert_eq!(state.controller.borrow_mut().backspace_at_cursor(), Ok(true));
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "fn f() {}\n");

    // `(|)` Backspace double-deletes both parens.
    state.controller.borrow_mut().place_cursor_at_byte(5, false);
    assert_eq!(state.controller.borrow_mut().backspace_at_cursor(), Ok(true));
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "fn f {}\n");

    // `{|}` Enter splits into 3 lines preserving LF.
    state.controller.borrow_mut().place_cursor_at_byte(6, false);
    assert!(handle_platform_input(&mut state, &key_down(VK_RETURN, 0)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "fn f {\n    \n}\n"
    );
    let _ = fs::remove_dir_all(&dir);

    // `{|}` Enter on a CRLF file splits into 3 lines preserving CRLF.
    let (dir_crlf, mut state_crlf) = make_state("smart-pairs-crlf", "win.rs", "fn g() {}\r\n");
    state_crlf.controller.borrow_mut().place_cursor_at_byte(8, false);
    assert!(handle_platform_input(&mut state_crlf, &key_down(VK_RETURN, 0)));
    let crlf_text = state_crlf.controller.borrow().active_buffer_text().unwrap_or_default();
    assert_eq!(crlf_text, "fn g() {\r\n    \r\n}\r\n");
    let _ = LineEnding::CrLf;
    let _ = fs::remove_dir_all(&dir_crlf);
}

#[test]
fn dd06_two_ime_commits_stay_separate_undo_steps_and_never_auto_pair() {
    let (dir, mut state) = make_state("ime-undo", "main.rs", "");
    assert!(handle_platform_input(&mut state, &text_in("(", true)));
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "(");
    assert!(handle_platform_input(&mut state, &text_in("你好", true)));
    assert!(handle_platform_input(&mut state, &text_in("世界", true)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "(你好世界"
    );
    // First Ctrl+Z undoes only the second commit.
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "(你好"
    );
    // Second Ctrl+Z undoes only the first Chinese commit.
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "(");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd06_word_wrap_hit_test_segment_end_smart_home_and_scroll_col_lock() {
    let long = format!("{} {} {}", "alpha".repeat(12), "beta".repeat(12), "gamma".repeat(12));
    let (dir, mut state) = make_state("wrap-hit", "doc.txt", &long);
    state.shell.settings.word_wrap = true;
    state.shell.viewport_width = 640.0;

    let wrap_cols = crate::workbench_app::emit::editor_columns_for(
        state.shell.viewport_width,
        crate::workbench_app::shell_state::SideDockVisibility {
            left: state.shell.left.open,
            right: state.shell.right.open,
        },
    );
    let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(&long, wrap_cols, 4);
    assert!(breaks.rows() >= 2, "expected wrapped line to produce >= 2 visual segments");
    let seg1_range = breaks.range_of_seg(1, long.len());

    // Moving vertically across wrapped segments keeps scroll_col locked to 0.
    state.controller.borrow_mut().move_cursor_visual_vertical(1, false, wrap_cols, 4);
    let vs = state.controller.borrow().active_view_state();
    assert!(vs.offset >= seg1_range.start as u64);
    assert_eq!(vs.scroll_col, 0);

    // Smart Home toggles between first non-whitespace and column 0.
    assert_eq!(smart_home_rel_byte("    let x = 1;", 10), 4);
    assert_eq!(smart_home_rel_byte("    let x = 1;", 4), 0);

    // Exercise wrap visual row counting, wrap pixel scrolling, extend edge, tab, and toggle_cursor_mc.
    assert!(super::super::cursor::visual_row_count_for_text(&long, wrap_cols, 4) >= 2);
    let _ = state
        .controller
        .borrow_mut()
        .scroll_active_by_px_for_wrap(24.0, 4, Some(wrap_cols), 4);
    assert_eq!(state.controller.borrow().active_view_state().scroll_col, 0);
    state.controller.borrow_mut().extend_cursor_column_edge(true);
    let _ = state.controller.borrow_mut().insert_tab_at_cursor(4);
    let opts = state.controller.borrow().multicursor_edit_options(4, false);
    let _ = state
        .controller
        .borrow_mut()
        .indent_or_outdent_active_lines(true, &opts);
    let toggled = state.controller.borrow_mut().toggle_cursor_mc(5);
    assert!(toggled.is_ok());

    // Headless runtime smoke ensuring no panic on emit + wrap toggle.
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(640.0), Px(480.0)));
    let _rt = crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("init failed: {e}"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn undo_redo_resyncs_multicursor_mirrors_and_clears_ghost_carets() {
    let (dir, mut state) = make_state("mc-undo-mirror", "main.rs", "foo a\nfoo b\nfoo c\n");
    state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
    state.controller.borrow_mut().place_cursor_at_byte(1, false);

    // Select all 3 `foo` occurrences and replace them atomically.
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert!(handle_platform_input(&mut state, &key_down(VK_D, MOD_CONTROL)));
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_carets.len(), 2);
    assert!(handle_platform_input(&mut state, &text_in("bar", false)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "bar a\nbar b\nbar c\n"
    );

    // Collapse shell mirrors manually, then Ctrl+Z must restore ALL 3 carets from controller history.
    state.shell.w6.multi_cursor_count = 1;
    state.shell.w6.editor_extra_carets.clear();
    state.shell.w6.editor_extra_selections.clear();
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "foo a\nfoo b\nfoo c\n"
    );
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_carets.len(), 2);
    assert_eq!(state.shell.w6.editor_extra_selections.len(), 2);

    // Clear mirrors again, then Ctrl+Shift+Z (Redo) must re-sync restored post-edit carets.
    state.shell.w6.multi_cursor_count = 1;
    state.shell.w6.editor_extra_carets.clear();
    state.shell.w6.editor_extra_selections.clear();
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL | MOD_SHIFT)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "bar a\nbar b\nbar c\n"
    );
    assert_eq!(state.shell.w6.multi_cursor_count, 3);
    assert_eq!(state.shell.w6.editor_extra_carets.len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scalar_undo_collapses_stale_multicursor_ghost_carets() {
    let (dir, mut state) = make_state("mc-scalar-undo", "main.rs", "alpha beta\n");
    state.controller.borrow_mut().place_cursor_at_byte(0, false);
    assert!(handle_platform_input(&mut state, &text_in("XX", false)));
    // Inject secondary carets without a matching multi-cursor edit.
    state.shell.w6.editor_extra_carets = vec![10];
    state.shell.w6.multi_cursor_count = 2;
    {
        let mut c = state.controller.borrow_mut();
        c.ensure_active_selection_set(&[10], &[]);
    }
    // Undoing the scalar insert must collapse stale secondary carets cleanly.
    assert!(handle_platform_input(&mut state, &key_down(VK_Z, MOD_CONTROL)));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "alpha beta\n"
    );
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    assert!(state.shell.w6.editor_extra_selections.is_empty());
    let _ = fs::remove_dir_all(&dir);
}
