// @author kongweiguang
#![deny(unsafe_code)]

//! Wave P7-6C audit & regression tests: `EX-A02` auto-close/overtype/chained surround,
//! `EX-A01/03/04/05` palette registration & snippets/rainbow/comments, `EX-D02` nav history,
//! `EX-D04` `@` symbol picker, and `TX-03` distinct UI sans vs editor mono fonts.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_editor::edit_core::compute_rainbow_brackets;
use kode_editor::grammars::{Snippet, SnippetEngine, SnippetVariables};

use super::CharInsertOutcome;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::quick_open::commands_catalog::{
    preset_shortcut_for_command, resolved_commands,
};
use crate::workbench_app::quick_open::extract_symbols;
use crate::workbench_app::tabs_state::NavigationHistory;

fn make_wb(tag: &str, content: &str) -> (PathBuf, KodeWorkbench) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p7-6c-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join("main.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
    (dir, wb)
}

#[test]
fn ex_a02_auto_close_overtype_chained_surround_and_ime_bypass() {
    let (dir, mut wb) = make_wb("pairs", "let x = foo;\n");

    // 1. Chained surround: select `foo`, press `(` then `"` -> `"(foo)"` preserving inner selection.
    wb.select_byte_range(8, 11);
    assert_eq!(
        wb.insert_char_with_pairs('(', false),
        Ok(CharInsertOutcome::AutoClosedPair {
            open: '(',
            close: ')'
        })
    );
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "let x = (foo);\n");
    assert_eq!(wb.active_view_state().selection_range(), Some((9, 12)));
    assert_eq!(
        wb.insert_char_with_pairs('"', false),
        Ok(CharInsertOutcome::AutoClosedPair {
            open: '"',
            close: '"'
        })
    );
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "let x = (\"foo\");\n");

    // 2. Single undo reverts the outer surround cleanly.
    wb.undo_active().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "let x = (foo);\n");

    // 3. Collapsed auto-close + closing delimiter overtype.
    wb.place_cursor_at_byte(14, false);
    assert_eq!(
        wb.insert_char_with_pairs('[', false),
        Ok(CharInsertOutcome::AutoClosedPair {
            open: '[',
            close: ']'
        })
    );
    assert_eq!(
        wb.insert_char_with_pairs(']', false),
        Ok(CharInsertOutcome::SkippedClosing { ch: ']' })
    );
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "let x = (foo);[]\n");

    // 4. IME composition strictly disables auto-close so preedit chars never double up.
    assert_eq!(
        wb.insert_char_with_pairs('(', true),
        Ok(CharInsertOutcome::Inserted)
    );
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "let x = (foo);[](\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ex_a01_to_a05_palette_registration_snippets_rainbow_and_comments() {
    let ids: Vec<&str> = resolved_commands().iter().map(|c| c.id).collect();
    for expected in [
        "editor.join_lines",
        "editor.sort_asc",
        "editor.sort_desc",
        "editor.trim_whitespace",
        "editor.final_newline",
        "editor.surround_parens",
        "editor.surround_quotes",
        "editor.surround_backticks",
        "editor.toggle_line_comment",
        "editor.toggle_block_comment",
    ] {
        assert!(ids.contains(&expected), "missing Command Palette entry: {expected}");
    }
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "editor.toggle_line_comment"),
        "Ctrl+/"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "editor.toggle_block_comment"),
        "Ctrl+Shift+/"
    );

    let mut engine = SnippetEngine::new();
    engine.insert(Snippet::new("fn", "fn $1($2) {\n    // $TM_FILENAME\n    $0\n}"));
    let vars = SnippetVariables::new().with_editor_context("main.rs", "src/main.rs", "", "");
    let exp = engine.expand("fn", &vars).unwrap_or_else(|| panic!("snippet"));
    assert_eq!(
        exp.tabstops().iter().map(|t| t.index()).collect::<Vec<_>>(),
        vec![1, 2, 0]
    );
    assert!(exp.text().contains("main.rs"));

    let spans = compute_rainbow_brackets("fn f() { let a = [1, (2 + 3)]; }");
    assert!(spans.len() >= 6);
    assert_eq!(spans[0].depth, 0);
    assert!(spans.iter().any(|s| s.depth == 2));
}

#[test]
fn ex_d02_d04_and_tx_03_nav_history_symbols_and_distinct_fonts() {
    // EX-D02: cross-file Back / Forward navigation history.
    let mut nav = NavigationHistory::new();
    let a = PathBuf::from("src/a.rs");
    let b = PathBuf::from("src/b.rs");
    let c = PathBuf::from("src/c.rs");
    nav.record(a.clone(), (10, 4));
    nav.record(b.clone(), (22, 8));
    assert_eq!(nav.go_back(Some((c.clone(), 1, 0))), Some((b.clone(), 22, 8)));
    assert_eq!(nav.go_back(Some((b.clone(), 22, 8))), Some((a, 10, 4)));
    assert_eq!(nav.go_forward(None), Some((b, 22, 8)));
    assert_eq!(nav.go_forward(None), Some((c, 1, 0)));

    // EX-D04: `@` Go-to-Symbol extracts Rust fn/struct/impl.
    let syms = extract_symbols(
        "src/lib.rs",
        "pub struct Engine;\nimpl Engine {\n    pub fn run(&self) {}\n}\n",
    );
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"Engine"));
    assert!(names.contains(&"run"));

    // TX-03: editor code surfaces use the shared code-font family spec, while UI metrics still
    // measure the proportional UiSans family for chrome text budgeting.
    let editor_layout = include_str!("../../chrome/layout/editor.rs");
    let font_metrics = include_str!("../../font_metrics.rs");
    assert!(editor_layout.contains("code_font_family_spec"));
    assert!(font_metrics.contains("FontFamily::UiSans"));
    assert!(font_metrics.contains("resolved_code_font_family"));
}
