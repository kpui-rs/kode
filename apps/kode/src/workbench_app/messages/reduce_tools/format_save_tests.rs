// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for DD-11 race-free Format-on-Save pipeline, timeout fallback,
//! stale-revision guard, and minimal-diff application.

use std::path::PathBuf;
use std::rc::Rc;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::{
    FORMAT_ON_SAVE_TIMEOUT, compute_minimal_diff, resolve_external_formatter,
    run_format_then_save,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn setup_state(tag: &str, filename: &str, initial: &str) -> (PathBuf, WorkbenchState) {
    let dir = std::env::temp_dir().join(format!(
        "kode-dd11-fmt-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let root = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(root.join(filename), initial).unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file(filename).unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), kpui::types::WindowId::INVALID);
    (root, state)
}

#[test]
fn format_on_save_writes_formatted_content_and_clears_dirty_flag() {
    let (root, mut state) = setup_state("ok", "main.rs", "fn main(){let x=1;}\n");
    assert_eq!(FORMAT_ON_SAVE_TIMEOUT, Duration::from_millis(1_500));

    let outcome = run_format_then_save(
        &mut state,
        FORMAT_ON_SAVE_TIMEOUT,
        |_src, _cwd, _timeout, _cancel| Ok("fn main() {\n    let x = 1;\n}\n".to_owned()),
    )
    .unwrap_or_else(|e| panic!("format_then_save: {e}"));

    assert!(outcome.formatted);
    assert!(outcome.applied_diff);
    assert!(outcome.saved);
    assert_eq!(
        std::fs::read_to_string(root.join("main.rs")).unwrap_or_else(|e| panic!("read: {e}")),
        "fn main() {\n    let x = 1;\n}\n"
    );
    assert!(
        !state.controller.borrow().is_active_document_dirty(),
        "saved document must be clean (is_dirty() == false) after Format-on-Save"
    );

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn format_on_save_timeout_falls_back_to_safe_save_with_notice() {
    let (root, mut state) = setup_state("timeout", "slow.rs", "fn slow(){}\n");
    let outcome = run_format_then_save(
        &mut state,
        Duration::from_millis(40),
        |_src, _cwd, _timeout, cancel| {
            std::thread::sleep(Duration::from_millis(200));
            assert!(cancel.load(Ordering::Acquire));
            Ok("fn never_applied() {}\n".to_owned())
        },
    )
    .unwrap_or_else(|e| panic!("timeout fallback: {e}"));

    assert!(!outcome.formatted);
    assert!(outcome.saved);
    assert!(
        outcome.notice.as_deref().is_some_and(|n| n.contains("timed out")),
        "expected timeout notice, got {:?}",
        outcome.notice
    );
    assert_eq!(
        std::fs::read_to_string(root.join("slow.rs")).unwrap_or_else(|e| panic!("read: {e}")),
        "fn slow(){}\n"
    );
    assert!(!state.controller.borrow().is_active_document_dirty());

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn minimal_diff_and_external_formatter_presets_behave_cleanly() {
    assert_eq!(compute_minimal_diff("same", "same"), None);
    let diff = compute_minimal_diff("fn a(){}", "fn a() {}");
    assert_eq!(diff, Some((6, 6, " ")));

    assert!(resolve_external_formatter("{}", "main.rs").is_some());
    assert!(resolve_external_formatter("{}", "app.tsx").is_some());
    assert!(resolve_external_formatter("{}", "main.cpp").is_some());
    let custom = resolve_external_formatter(
        r#"{ "editor.formatters.rust": "my-fmt --check-stdin" }"#,
        "main.rs",
    );
    assert_eq!(
        custom,
        Some(("my-fmt".to_owned(), vec!["--check-stdin".to_owned()]))
    );
}

#[test]
fn external_formatter_handles_large_input_and_enforces_timeout() {
    use super::run_external_formatter_bounded;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    // On Windows, `cmd /c more` or PowerShell echoes stdin -> stdout; verify timeout cleanup
    // with a guaranteed-slow command and large >128 KiB stdin without pipe deadlock.
    let large_input = "let x = 1;\n".repeat(16_000);
    assert!(large_input.len() > 128 * 1024);
    let cancel = Arc::new(AtomicBool::new(false));
    let started = std::time::Instant::now();
    #[cfg(windows)]
    let res = run_external_formatter_bounded(
        "pwsh",
        &[
            "-NoProfile".to_owned(),
            "-Command".to_owned(),
            "Start-Sleep -Seconds 5".to_owned(),
        ],
        None,
        &large_input,
        Duration::from_millis(150),
        cancel,
    );
    #[cfg(not(windows))]
    let res = run_external_formatter_bounded(
        "sh",
        &["-c".to_owned(), "sleep 5".to_owned()],
        None,
        &large_input,
        Duration::from_millis(150),
        cancel,
    );
    assert!(res.is_err(), "slow formatter must time out cleanly");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "formatter timeout must return promptly without blocking on stdin.write_all"
    );
}

#[test]
fn format_document_with_lsp_off_runs_async_external_formatter_and_preserves_undo() {
    let unformatted = "pub fn   compute_value(a:i32,b:i32)->i32{let alpha=a+b;alpha*2}\n";
    let (root, mut state) = setup_state("async-lsp-off", "lib.rs", unformatted);
    assert!(!state.controller.borrow().lsp_is_running());
    state
        .controller
        .borrow_mut()
        .set_active_cursor_offset_for_wrap(6, None, None, 4);

    let started = std::time::Instant::now();
    let handled = super::format_selection_or_document(&mut state);
    let dispatch_elapsed = started.elapsed();
    assert!(handled, "Format Document must handle active Rust file with LSP off");
    assert!(
        dispatch_elapsed < Duration::from_millis(50),
        "Format Document must return immediately off UI thread, took {dispatch_elapsed:?}"
    );
    assert!(
        state
            .shell
            .notice
            .as_deref()
            .is_none_or(|n| !n.contains("No language server")),
        "must not complain about missing LSP: {:?}",
        state.shell.notice
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut applied = false;
    while std::time::Instant::now() < deadline {
        if super::poll_external_format(&mut state) {
            applied = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(applied, "async rustfmt did not complete within 5s");
    let (after_text, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing snapshot"));
    assert!(
        after_text.contains("pub fn compute_value(a: i32, b: i32) -> i32"),
        "expected rustfmt output, got: {after_text:?}"
    );
    assert_eq!(
        state.controller.borrow().active_view_state().offset,
        6,
        "cursor before minimal diff must be preserved"
    );
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| {
            t.severity == crate::workbench_app::services::notifications::ToastSeverity::Success
                && t.body.contains("Formatted lib.rs")
        }),
        "expected Success toast for formatted lib.rs, got {toasts:?}"
    );

    let undone = state
        .controller
        .borrow_mut()
        .undo_active()
        .unwrap_or_else(|e| panic!("undo failed: {e}"));
    assert!(undone, "expected undo step for external formatter edit");
    let (undone_text, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing snapshot after undo"));
    assert_eq!(undone_text, unformatted, "undo must revert formatted edit cleanly");

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn async_external_format_rejects_stale_revision_after_user_typing() {
    let (root, mut state) = setup_state("stale-rev", "lib.rs", "fn a(){let x=1;}\n");
    assert!(super::format_selection_or_document(&mut state));
    // Simulate typing while the background formatter is still running.
    let typed = state
        .controller
        .borrow_mut()
        .apply_tracked_edit_non_coalescing(
            kode_buffer::ByteOffset(0),
            kode_buffer::ByteOffset(0),
            "// typed\n",
            None,
        );
    assert!(typed.is_ok(), "typing failed: {typed:?}");
    let (expected_text, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing snapshot"));

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let _ = super::poll_external_format(&mut state);
        if !state.controller.borrow().is_external_format_pending() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (final_text, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing final snapshot"));
    assert_eq!(
        final_text, expected_text,
        "stale formatter output must never overwrite newer buffer edits"
    );

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn format_document_with_lsp_off_reports_notice_when_no_formatter_configured() {
    use crate::workbench_app::services::notifications::ToastSeverity;
    let (root, mut state) = setup_state("no-fmt", "notes.txt", "hello world\n");
    assert!(super::format_selection_or_document(&mut state));
    assert_eq!(
        state.shell.notice.as_deref(),
        Some("No formatter configured for this language")
    );
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| {
        t.severity == ToastSeverity::Info
            && t.body.contains("No formatter configured for this language")
    }));
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn builtin_json_formatter_respects_tab_size_preserves_order_and_undo() {
    use super::json_format::pretty_format_json;
    use crate::workbench_app::services::notifications::ToastSeverity;

    let minified = r#"{"z":1.00,"a":[1,2,3],"empty":{},"arr":[],"big":99999999999999999999,"esc":"\u0041"}"#;
    let expected_2 = "{\n  \"z\": 1.00,\n  \"a\": [\n    1,\n    2,\n    3\n  ],\n  \"empty\": {},\n  \"arr\": [],\n  \"big\": 99999999999999999999,\n  \"esc\": \"\\u0041\"\n}\n";
    assert_eq!(pretty_format_json(minified, 2).unwrap_or_default(), expected_2);

    let (root, mut state) = setup_state("json-fmt", "data.json", minified);
    state.shell.settings.tab_size = 2;
    state
        .controller
        .borrow_mut()
        .set_active_cursor_offset_for_wrap(4, None, None, 2);
    assert!(super::try_format_json_builtin(&mut state, "data.json", minified));
    let (after, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing snapshot"));
    assert_eq!(after, expected_2);
    let caret_offset = state.controller.borrow().active_view_state().offset as usize;
    let caret_line = after[..caret_offset].bytes().filter(|&b| b == b'\n').count();
    assert_eq!(caret_line, 0, "cursor line must stay preserved after JSON format");
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| {
        t.severity == ToastSeverity::Success && t.body.contains("Formatted data.json")
    }));

    // Re-running on already formatted JSON reports Info without modifying buffer.
    assert!(super::try_format_json_builtin(&mut state, "data.json", &after));
    let (toasts_after, _) = state.shell.notifications.visible_toasts();
    assert!(toasts_after.iter().any(|t| {
        t.severity == ToastSeverity::Info && t.body.contains("Already formatted data.json")
    }));

    // Single atomic Undo reverts the entire JSON pretty-format cleanly.
    let undone = state
        .controller
        .borrow_mut()
        .undo_active()
        .unwrap_or_else(|e| panic!("undo failed: {e}"));
    assert!(undone);
    let (reverted, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing reverted snapshot"));
    assert_eq!(reverted, minified);

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn builtin_json_formatter_rejects_syntax_error_with_error_toast() {
    use crate::workbench_app::services::notifications::ToastSeverity;

    let broken = "{\n  \"a\": 1,\n}\n";
    let (root, mut state) = setup_state("json-bad", "bad.json", broken);
    assert!(super::try_format_json_builtin(&mut state, "bad.json", broken));
    let (after, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing snapshot"));
    assert_eq!(after, broken, "invalid JSON must not be mutated");
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| {
        t.severity == ToastSeverity::Error && t.body.contains("Trailing comma")
    }));
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cursor_line_preserved_when_caret_is_inside_multiline_json_replacement() {
    use super::cursor::map_cursor_after_format;

    let old = "{\n  \"a\":1,\n  \"b\":2,\n  \"c\":3\n}\n";
    let new = "{\n  \"a\": 1,\n  \"b\": 2,\n  \"c\": 3\n}\n";
    let cursor = old.find("\"b\"").unwrap_or(0);
    let mapped = map_cursor_after_format(old, Some(new), cursor, 0, old.len(), new);
    let line = new[..mapped].bytes().filter(|&b| b == b'\n').count();
    assert_eq!(line, 2, "cursor on line 2 must stay on line 2 after formatting");
}
