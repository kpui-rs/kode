// @author kongweiguang

//! Wave 7B unit tests for pointer selection, atomic Replace All, and daily editing helpers.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::SearchDirection;

use super::super::KodeWorkbench;
use super::{CharInsertOutcome, FindOptions};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode-w7-editor-{label}-{}-{seq}",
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
fn controller_pointer_selection_and_horizontal_scroll_work() {
    let ws = TempWorkspace::new("ptr-select");
    ws.write("demo.rs", "let alpha_one = \"你好世界\";\nlet beta = 2;");
    let mut wb = ws.open_workbench();
    wb.open_file("demo.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Word select on ASCII identifier.
    let alpha_range = wb.select_word_at_byte(6);
    assert_eq!(alpha_range, Some((4, 13)));
    assert_eq!(wb.active_selected_text().as_deref(), Some("alpha_one"));

    // Drag extend by Word granularity preserves anchor word.
    wb.extend_drag_selection_by_mode(20, 1, (4, 13));
    assert!(
        wb.active_selected_text()
            .is_some_and(|s| s.starts_with("alpha_one") && s.contains("你"))
    );

    // Triple-click / gutter line select captures entire line including newline.
    let line0 = wb.select_line_at_byte(2);
    assert!(line0.is_some());
    assert_eq!(
        wb.active_selected_text().as_deref(),
        Some("let alpha_one = \"你好世界\";\n")
    );

    // Shift+Click extends from current selection anchor.
    wb.place_cursor_at_byte(4, false);
    wb.place_cursor_at_byte(9, true);
    assert_eq!(wb.active_selected_text().as_deref(), Some("alpha"));

    // Horizontal scroll clamps safely at zero.
    assert!(!wb.scroll_active_horizontal(-5));
    assert!(wb.scroll_active_horizontal(6));
    assert_eq!(wb.active_view_state().scroll_col, 6);
    assert!(wb.scroll_active_horizontal(-10));
    assert_eq!(wb.active_view_state().scroll_col, 0);
}

#[test]
fn replace_all_atomic_uses_single_undo_step_and_rejects_stale_revision() {
    let ws = TempWorkspace::new("replace-all");
    ws.write("code.txt", "foo foo_bar FOO foo\n");
    let mut wb = ws.open_workbench();
    wb.open_file("code.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    let rev = wb
        .active_document_identity()
        .map(|(_, r)| r)
        .unwrap_or_default();

    // Stale revision is rejected without touching buffer.
    let stale = wb.replace_all_atomic("foo", "baz", FindOptions::default(), rev + 99);
    assert!(stale.is_err());
    assert_eq!(active_text(&wb), "foo foo_bar FOO foo\n");

    // Case-insensitive + whole-word replaces exactly 3 matches (`foo`, `FOO`, `foo`), skipping `foo_bar`.
    let opts = FindOptions {
        case_sensitive: false,
        whole_word: true,
        regex: false,
        preserve_case: false,
    };
    let count = wb
        .replace_all_atomic("foo", "qux", opts, rev)
        .unwrap_or_else(|e| panic!("replace_all failed: {e}"));
    assert_eq!(count, 3);
    assert_eq!(active_text(&wb), "qux foo_bar qux qux\n");

    // Exactly ONE undo step reverts ALL 3 replacements atomically.
    assert_eq!(wb.undo_active(), Ok(true));
    assert_eq!(active_text(&wb), "foo foo_bar FOO foo\n");
    // And ONE redo step reapplies all 3.
    assert_eq!(wb.redo_active(), Ok(true));
    assert_eq!(active_text(&wb), "qux foo_bar qux qux\n");

    // Regex search + invalid regex error handling.
    let regex_opts = FindOptions {
        case_sensitive: true,
        whole_word: false,
        regex: true,
        preserve_case: false,
    };
    let found = wb
        .find_in_active_with_options("q[a-z]+", regex_opts, 0, SearchDirection::Forward)
        .unwrap_or_else(|e| panic!("regex search failed: {e}"));
    assert_eq!(found, Some((0, 3, 0, 3)));
    assert!(
        wb.find_in_active_with_options("[unclosed", regex_opts, 0, SearchDirection::Forward)
            .is_err()
    );
}

#[test]
fn auto_indent_bracket_pairs_and_ime_disable_behave_safely() {
    let ws = TempWorkspace::new("indent-pairs");
    ws.write("main.rs", "fn main() {");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Move caret to end of line and insert auto-indented newline.
    let end = active_text(&wb).len() as u64;
    wb.place_cursor_at_byte(end, false);
    wb.insert_newline_auto_indent(4)
        .unwrap_or_else(|e| panic!("auto-indent failed: {e}"));
    assert_eq!(active_text(&wb), "fn main() {\n    ");

    // Auto-close '(' places caret between '(' and ')'.
    let outcome = wb
        .insert_char_with_pairs('(', false)
        .unwrap_or_else(|e| panic!("insert pair failed: {e}"));
    assert_eq!(
        outcome,
        CharInsertOutcome::AutoClosedPair {
            open: '(',
            close: ')'
        }
    );
    assert_eq!(active_text(&wb), "fn main() {\n    ()");

    // Skip over existing ')' outside IME without duplicating.
    let skip = wb
        .insert_char_with_pairs(')', false)
        .unwrap_or_else(|e| panic!("skip closing failed: {e}"));
    assert_eq!(skip, CharInsertOutcome::SkippedClosing { ch: ')' });
    assert_eq!(active_text(&wb), "fn main() {\n    ()");

    // Inside IME composition: auto-close AND skip-over are strictly disabled.
    let ime_open = wb
        .insert_char_with_pairs('(', true)
        .unwrap_or_else(|e| panic!("ime open failed: {e}"));
    assert_eq!(ime_open, CharInsertOutcome::Inserted);
    assert_eq!(active_text(&wb), "fn main() {\n    ()(");

    // Move before ')' on line 2 and verify typing ')' during IME inserts literally instead of skipping.
    wb.place_cursor_at_byte(active_text(&wb).rfind(')').unwrap_or(0) as u64, false);
    let ime_close = wb
        .insert_char_with_pairs(')', true)
        .unwrap_or_else(|e| panic!("ime close failed: {e}"));
    assert_eq!(ime_close, CharInsertOutcome::Inserted);
    assert_eq!(active_text(&wb), "fn main() {\n    ())(");
}

#[test]
fn toggle_line_comment_and_select_next_occurrence_work() {
    let ws = TempWorkspace::new("comment-ctrld");
    ws.write("sample.rs", "let item = 1;\nlet other = item;\n");
    let mut wb = ws.open_workbench();
    wb.open_file("sample.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Ctrl+/ comments active line.
    assert_eq!(wb.toggle_line_comment_active(), Ok(true));
    assert_eq!(active_text(&wb), "// let item = 1;\nlet other = item;\n");

    // Ctrl+/ again uncomments it cleanly.
    assert_eq!(wb.toggle_line_comment_active(), Ok(true));
    assert_eq!(active_text(&wb), "let item = 1;\nlet other = item;\n");

    // Ctrl+D on collapsed caret selects word "item".
    wb.place_cursor_at_byte(5, false);
    let first = wb
        .select_next_occurrence()
        .unwrap_or_else(|e| panic!("first Ctrl+D failed: {e}"));
    assert_eq!(first, Some((4, 8)));
    assert_eq!(wb.active_selected_text().as_deref(), Some("item"));

    // Second Ctrl+D advances selection to the second "item" on line 2.
    let second = wb
        .select_next_occurrence()
        .unwrap_or_else(|e| panic!("second Ctrl+D failed: {e}"));
    assert_eq!(second, Some((26, 30)));
    assert_eq!(wb.active_selected_text().as_deref(), Some("item"));
}

#[test]
fn toggle_line_comment_covers_languages_min_indent_selection_and_atomic_undo() {
    let cases = [
        ("script.py", "def f():\n    return 1\n", "# def f():\n#     return 1\n"),
        ("Cargo.toml", "name = \"x\"\nver = \"1\"\n", "# name = \"x\"\n# ver = \"1\"\n"),
        ("query.sql", "SELECT 1;\nSELECT 2;\n", "-- SELECT 1;\n-- SELECT 2;\n"),
        ("Main.hs", "main = putStrLn \"hi\"\nfoo = 1\n", "-- main = putStrLn \"hi\"\n-- foo = 1\n"),
        ("page.html", "<div>\n  <span>hi</span>\n</div>\n", "<!-- <div> -->\n<!--   <span>hi</span> -->\n<!-- </div> -->\n"),
        ("README.md", "hello\nworld\n", "<!-- hello -->\n<!-- world -->\n"),
    ];
    for (file, body, expected) in cases {
        let ws = TempWorkspace::new(&format!("cmt-{file}"));
        ws.write(file, body);
        let mut wb = ws.open_workbench();
        wb.open_file(file).unwrap_or_else(|e| panic!("open {file}: {e}"));
        wb.select_byte_range(0, body.len() as u64);
        assert_eq!(wb.toggle_line_comment_active(), Ok(true), "{file}");
        assert_eq!(active_text(&wb), expected, "{file}");
        assert!(wb.active_view_state().selection_range().is_some(), "selection lost on {file}");
        // One atomic undo restores exact original body and selection.
        assert_eq!(wb.undo_active(), Ok(true), "undo {file}");
        assert_eq!(active_text(&wb), body, "undo text {file}");
        assert_eq!(wb.active_view_state().selection_range(), Some((0, body.len() as u64)), "undo sel {file}");
        // Re-comment then uncomment round-trips cleanly.
        assert_eq!(wb.toggle_line_comment_active(), Ok(true), "recomment {file}");
        assert_eq!(wb.toggle_line_comment_active(), Ok(true), "uncomment {file}");
        assert_eq!(active_text(&wb), body, "round-trip {file}");
    }

    // Mixed commented/uncommented block comments all lines at min indent, skipping blank lines.
    let ws = TempWorkspace::new("cmt-mixed");
    let mixed = "    let a = 1;\n\n  // already\n";
    ws.write("mixed.rs", mixed);
    let mut wb = ws.open_workbench();
    wb.open_file("mixed.rs").unwrap_or_else(|e| panic!("open: {e}"));
    wb.select_byte_range(0, mixed.len() as u64);
    assert_eq!(wb.toggle_line_comment_active(), Ok(true));
    assert_eq!(active_text(&wb), "  //   let a = 1;\n\n  // // already\n");
    assert_eq!(wb.toggle_line_comment_active(), Ok(true));
    assert_eq!(active_text(&wb), mixed);
}

#[test]
fn line_scroll_byte_offset_handles_zwj_emoji_combining_and_tabs_past_4x_col() {
    let ws = TempWorkspace::new("scroll-grapheme");
    let line = "a👨‍👩‍👧‍👦e\u{0301}中\tb";
    ws.write("unicode.txt", line);
    let mut wb = ws.open_workbench();
    wb.open_file("unicode.txt")
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Cluster 0: "a" (1B)
    // Cluster 1: ZWJ family emoji (25B -> exceeds 2 * 4 = 8B prefix!)
    // Cluster 2: "e\u{0301}" (3B)
    // Cluster 3: CJK ideograph U+4E2D (3B)
    // Cluster 4: "\t" (1B)
    // Cluster 5: "b" (1B)
    let after_emoji = "a👨‍👩‍👧‍👦".len();
    let after_combining = "a👨‍👩‍👧‍👦e\u{0301}".len();
    let after_cjk = "a👨‍👩‍👧‍👦e\u{0301}中".len();
    let after_tab = "a👨‍👩‍👧‍👦e\u{0301}中\t".len();

    assert_eq!(wb.line_scroll_byte_offset(1), Some(0));

    assert!(wb.scroll_active_horizontal(2));
    assert_eq!(wb.line_scroll_byte_offset(1), Some(after_emoji));

    wb.place_cursor_at_byte(after_tab as u64, false);
    assert_eq!(
        wb.active_cursor_line_and_slice_byte(),
        Some((1, after_tab - after_emoji))
    );

    assert!(wb.scroll_active_horizontal(1));
    assert_eq!(wb.line_scroll_byte_offset(1), Some(after_combining));
    assert_eq!(
        wb.active_cursor_line_and_slice_byte(),
        Some((1, after_tab - after_combining))
    );

    assert!(wb.scroll_active_horizontal(1));
    assert_eq!(wb.line_scroll_byte_offset(1), Some(after_cjk));

    assert!(wb.scroll_active_horizontal(1));
    assert_eq!(wb.line_scroll_byte_offset(1), Some(after_tab));
    assert_eq!(wb.active_cursor_line_and_slice_byte(), Some((1, 0)));

    // Scrolling past end of line clamps safely at line end byte offset.
    assert!(wb.scroll_active_horizontal(20));
    assert_eq!(wb.line_scroll_byte_offset(1), Some(line.len()));
}
