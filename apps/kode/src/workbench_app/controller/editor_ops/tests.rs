// @author kongweiguang

//! Unit tests for daily editor operations in `controller/editor_ops.rs`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::SearchDirection;

use super::super::KodeWorkbench;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode-w6-editor-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("temp dir failed: {e}"));
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        std::fs::write(full, content).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn open_workbench(&self) -> KodeWorkbench {
        KodeWorkbench::new(&self.path).unwrap_or_else(|e| panic!("workbench init failed: {e}"))
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn active_text(wb: &KodeWorkbench) -> String {
    wb.active_buffer()
        .unwrap_or_else(|| panic!("expected active buffer"))
        .read_text()
        .unwrap_or_else(|e| panic!("read_text failed: {e}"))
}

#[test]
fn delete_forward_handles_utf8_cjk_emoji_crlf_and_selection() {
    let ws = TempWorkspace::new("del-fwd");
    ws.write("sample.txt", "a中👨‍👩‍👧‍👦\r\nbcd");
    let mut wb = ws.open_workbench();
    wb.open_file("sample.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Delete 'a'
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "中👨‍👩‍👧‍👦\r\nbcd");

    // Delete CJK ideograph
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "👨‍👩‍👧‍👦\r\nbcd");

    // Delete entire ZWJ family emoji cluster in one keystroke
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "\r\nbcd");

    // Delete CRLF pair atomically
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "bcd");

    // Extend selection across "bc" and delete forward
    wb.extend_cursor_selection(0, 2);
    assert_eq!(wb.active_selected_text().as_deref(), Some("bc"));
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "d");
    assert!(wb.active_selected_text().is_none());

    // Delete remaining 'd' then EOF returns false
    assert_eq!(wb.delete_forward_at_cursor(), Ok(true));
    assert_eq!(active_text(&wb), "");
    assert_eq!(wb.delete_forward_at_cursor(), Ok(false));
}

#[test]
fn replace_selection_undo_redo_and_select_all_work_atomically() {
    let ws = TempWorkspace::new("undo-redo");
    ws.write("main.rs", "hello world");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Nothing to undo initially
    assert_eq!(wb.undo_active(), Ok(false));
    assert_eq!(wb.redo_active(), Ok(false));

    // Select all and replace with CJK text
    wb.select_all_active();
    assert_eq!(wb.active_selected_text().as_deref(), Some("hello world"));
    wb.replace_selection_or_insert("你好世界")
        .unwrap_or_else(|e| panic!("replace failed: {e}"));
    assert_eq!(active_text(&wb), "你好世界");

    // Undo restores original text in one step; redo reapplies
    assert_eq!(wb.undo_active(), Ok(true));
    assert_eq!(active_text(&wb), "hello world");
    assert_eq!(wb.redo_active(), Ok(true));
    assert_eq!(active_text(&wb), "你好世界");

    // Append via insert_text_at_cursor and verify undo/redo
    wb.insert_text_at_cursor("!")
        .unwrap_or_else(|e| panic!("insert failed: {e}"));
    assert_eq!(active_text(&wb), "你好世界!");
    assert_eq!(wb.undo_active(), Ok(true));
    assert_eq!(active_text(&wb), "你好世界");
    assert_eq!(wb.redo_active(), Ok(true));
    assert_eq!(active_text(&wb), "你好世界!");
}

#[test]
fn find_in_active_supports_forward_backward_wrap_and_case() {
    let ws = TempWorkspace::new("find");
    ws.write("doc.txt", "Alpha beta alpha BETA ALPHA");
    let mut wb = ws.open_workbench();
    wb.open_file("doc.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Case-insensitive forward search
    let first = wb.find_in_active("alpha", false, 0, SearchDirection::Forward);
    assert_eq!(first, Some((0, 5, 0, 3)));
    let second = wb.find_in_active("alpha", false, 5, SearchDirection::Forward);
    assert_eq!(second, Some((11, 16, 1, 3)));
    let third = wb.find_in_active("alpha", false, 16, SearchDirection::Forward);
    assert_eq!(third, Some((22, 27, 2, 3)));
    // Wrap around forward
    let wrapped_fwd = wb.find_in_active("alpha", false, 27, SearchDirection::Forward);
    assert_eq!(wrapped_fwd, Some((0, 5, 0, 3)));

    // Backward search wraps from offset 0 to last match
    let wrapped_back = wb.find_in_active("alpha", false, 0, SearchDirection::Backward);
    assert_eq!(wrapped_back, Some((22, 27, 2, 3)));
    let prev = wb.find_in_active("alpha", false, 22, SearchDirection::Backward);
    assert_eq!(prev, Some((11, 16, 1, 3)));

    // Case-sensitive search finds only exact match
    assert_eq!(
        wb.find_in_active("alpha", true, 0, SearchDirection::Forward),
        Some((11, 16, 0, 1))
    );
    assert_eq!(
        wb.find_in_active("", false, 0, SearchDirection::Forward),
        None
    );
    assert_eq!(
        wb.find_in_active("missing", false, 0, SearchDirection::Forward),
        None
    );
}

#[test]
fn click_to_cursor_and_select_word_at_cursor_respect_graphemes() {
    let ws = TempWorkspace::new("mouse-word");
    ws.write("code.rs", "let greeting_msg = \"你好\";\nlet second = 42;");
    let mut wb = ws.open_workbench();
    wb.open_file("code.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Click inside "greeting_msg" at row 0, col 6
    wb.click_to_cursor(0, 6, false);
    wb.select_word_at_cursor();
    assert_eq!(wb.active_selected_text().as_deref(), Some("greeting_msg"));

    // Shift+click onto line 1, col 10 extends selection from word anchor
    wb.click_to_cursor(1, 10, true);
    assert!(
        wb.active_selected_text()
            .is_some_and(|sel| sel.contains("greeting_msg") && sel.contains("let sec"))
    );

    // Plain click on line 1 clears selection and lands safely
    wb.click_to_cursor(1, 5, false);
    assert!(wb.active_selected_text().is_none());
    wb.select_word_at_cursor();
    assert_eq!(wb.active_selected_text().as_deref(), Some("second"));
}

#[test]
fn move_lines_and_auto_save_skip_untitled_tabs() {
    let ws = TempWorkspace::new("move-autosave");
    ws.write("lines.txt", "one\ntwo\nthree");
    let mut wb = ws.open_workbench();
    wb.open_file("lines.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    assert_eq!(wb.move_active_lines_up(), Ok(false));
    assert_eq!(wb.move_active_lines_down(), Ok(true));
    assert_eq!(active_text(&wb), "two\none\nthree");
    assert_eq!(wb.move_active_lines_up(), Ok(true));
    assert_eq!(active_text(&wb), "one\ntwo\nthree");

    // Moving a line down and back up restores disk-identical bytes, so auto-save skips it.
    assert_eq!(
        wb.auto_save_dirty_file_backed(),
        Ok(0),
        "content-identical revert must clear dirty and skip disk write"
    );

    // Dirty the file-backed tab again alongside a dirty untitled tab.
    assert_eq!(wb.move_active_lines_down(), Ok(true));
    assert_eq!(active_text(&wb), "two\none\nthree");
    wb.new_untitled()
        .unwrap_or_else(|e| panic!("untitled failed: {e}"));
    wb.insert_text_at_cursor("scratch")
        .unwrap_or_else(|e| panic!("insert failed: {e}"));

    // Auto-save saves only dirty file-backed documents without erroring on untitled.
    let saved = wb
        .auto_save_dirty_file_backed()
        .unwrap_or_else(|e| panic!("auto_save failed: {e}"));
    assert_eq!(saved, 1);
    let disk = std::fs::read_to_string(ws.path.join("lines.txt"))
        .unwrap_or_else(|e| panic!("read disk failed: {e}"));
    assert_eq!(disk, "two\none\nthree");
}
