// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and E2E tests for built-in zero-dependency live JSON / JSONC diagnostics.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{ByteOffset, TextBuffer};
use kode_lsp::{LspTransport, MockLspServer, PositionCodec, PositionEncodingKind};
use kpui::types::WindowId;

use super::{
    JSON_CODE_DUPLICATE_KEY, JSON_CODE_SYNTAX_ERROR, JSON_DIAG_SOURCE, JsonFlavor,
    analyze_json_diagnostics, json_flavor_for_path,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::bottom::problems::ProblemsPanelState;
use crate::workbench_app::input::editor::hover::build_diagnostic_hover_card;
use crate::workbench_app::input::editor::p7_keys::jump_diagnostic;
use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;
use crate::workbench_app::messages::WorkbenchState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn setup_json_state(tag: &str, filename: &str, content: &str) -> (PathBuf, WorkbenchState) {
    let dir = std::env::temp_dir().join(format!(
        "kode-w40-jdiag-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let root = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(root.join(filename), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file(filename).unwrap_or_else(|e| panic!("open: {e}"));
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    (root, state)
}

#[test]
fn detects_strict_json_errors_and_allows_jsonc_comments_and_trailing_commas() {
    assert_eq!(json_flavor_for_path("a/b/config.json"), Some(JsonFlavor::Strict));
    assert_eq!(json_flavor_for_path("a/b/SETTINGS.JSONC"), Some(JsonFlavor::Jsonc));
    assert_eq!(json_flavor_for_path("src/main.rs"), None);

    let codec = PositionCodec::new(PositionEncodingKind::Utf16);
    let jsonc = "{\n  // line comment\n  /* block */\n  \"name\": \"kode\",\n  \"items\": [1, 2,],\n}\n";
    assert!(analyze_json_diagnostics(jsonc, JsonFlavor::Jsonc, codec).is_empty());

    let strict_trailing = "{\n  \"a\": 1,\n  \"b\": 2,\n}\n";
    let diags = analyze_json_diagnostics(strict_trailing, JsonFlavor::Strict, codec);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].severity, Some(1));
    assert_eq!(diags[0].source.as_deref(), Some(JSON_DIAG_SOURCE));
    assert_eq!(diags[0].code.as_deref(), Some(JSON_CODE_SYNTAX_ERROR));
    assert_eq!(diags[0].range.start.line, 2);
    assert!(diags[0].message.contains("Trailing comma"));

    let unterminated = "{\n  \"a\": \"oops\n}\n";
    assert!(
        analyze_json_diagnostics(unterminated, JsonFlavor::Strict, codec)
            .iter()
            .any(|d| d.message.contains("Unterminated string"))
    );

    let missing_colon = "{\n  \"a\" 1\n}\n";
    assert!(
        analyze_json_diagnostics(missing_colon, JsonFlavor::Strict, codec)
            .iter()
            .any(|d| d.message.contains("':'"))
    );

    let missing_comma = "{\n  \"a\": 1\n  \"b\": 2\n}\n";
    assert!(
        analyze_json_diagnostics(missing_comma, JsonFlavor::Strict, codec)
            .iter()
            .any(|d| d.message.contains("','"))
    );

    let unclosed = "{\n  \"arr\": [1, 2\n";
    let unclosed_diags = analyze_json_diagnostics(unclosed, JsonFlavor::Strict, codec);
    assert!(unclosed_diags.iter().any(|d| d.message.contains("Unclosed array")));
    assert!(unclosed_diags.iter().any(|d| d.message.contains("Unclosed object")));

    let bad_nums = "[01, 1., 1e+]";
    let num_diags = analyze_json_diagnostics(bad_nums, JsonFlavor::Strict, codec);
    assert_eq!(num_diags.len(), 3);

    let bad_jsonc_comment = "{ /* unclosed";
    assert!(
        analyze_json_diagnostics(bad_jsonc_comment, JsonFlavor::Jsonc, codec)
            .iter()
            .any(|d| d.message.contains("Unterminated block comment"))
    );

    let unexpected = "{ \"a\": undefined }";
    assert!(
        analyze_json_diagnostics(unexpected, JsonFlavor::Strict, codec)
            .iter()
            .any(|d| d.message.contains("undefined"))
    );
}

#[test]
fn cjk_prefix_and_crlf_produce_exact_utf8_squiggle_columns() {
    let codec = PositionCodec::new(PositionEncodingKind::Utf16);
    let src = "{\r\n  \"note\": \"你好\", \"bad\": tru\r\n}\r\n";
    let diags = analyze_json_diagnostics(src, JsonFlavor::Strict, codec);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].range.start.line, 1);
    assert_eq!(diags[0].range.end.line, 1);
    assert!(diags[0].range.end.character > diags[0].range.start.character);

    // Publish through real Workbench + DiagnosticsStore to verify UTF-16 -> UTF-8 byte mapping.
    let (root, state) = setup_json_state("cjk-crlf", "cjk.json", src);
    let line2 = "  \"note\": \"你好\", \"bad\": tru";
    let tru_col = line2.find("tru").unwrap_or(0) as u64;
    let hits = state.controller.borrow().diagnostics_at_position(2, tru_col);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].start_col, tru_col);
    assert_eq!(hits[0].end_col, tru_col + 3);
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn json_diagnostics_flow_end_to_end_into_problems_statusbar_squiggles_hover_f2_and_clear() {
    let broken = "{\n  \"name\": \"kode\",\n  \"name\": \"dup\",\n}\n";
    let (root, mut state) = setup_json_state("e2e", "bad.json", broken);

    // 1. Status Bar error/warning counts.
    let fanout = state.controller.borrow().diagnostics_fanout();
    assert_eq!((fanout.statusbar_errors, fanout.statusbar_warnings), (1, 1));
    assert_eq!(state.controller.borrow().problem_count(true), 2);

    // 2. Problems panel grouped file tree.
    let items = state.controller.borrow().problems_projection(true);
    assert_eq!(items.len(), 2);
    let panel = ProblemsPanelState::default();
    let grouped = panel.group_items(&items);
    assert_eq!(grouped.len(), 1);
    assert!(grouped.keys().next().is_some_and(|p| p.ends_with("bad.json")));
    assert_eq!(panel.counts(&items).errors, 1);
    assert_eq!(panel.counts(&items).warnings, 1);
    assert!(items.iter().any(|i| {
        i.severity == DiagnosticSeverityKind::Warning
            && i.source.as_deref() == Some(JSON_DIAG_SOURCE)
            && i.code.as_deref() == Some(JSON_CODE_DUPLICATE_KEY)
            && i.line == 3
    }));
    assert!(items.iter().any(|i| {
        i.severity == DiagnosticSeverityKind::Error
            && i.source.as_deref() == Some(JSON_DIAG_SOURCE)
            && i.code.as_deref() == Some(JSON_CODE_SYNTAX_ERROR)
            && i.line == 3
    }));

    // 3. Editor squiggles + gutter dots + overview ruler marks.
    let fanout = state.controller.borrow().diagnostics_fanout();
    assert_eq!(fanout.editor_squiggles.len(), 2);
    assert_eq!(fanout.gutter_dots.get(&3), Some(&DiagnosticSeverityKind::Error));
    assert_eq!(fanout.ruler_marks.len(), 2);
    assert_eq!(fanout.statusbar_errors, 1);
    assert_eq!(fanout.statusbar_warnings, 1);

    // 4. Hover diagnostic card on the duplicate key span.
    let dup_col = "  \"name\": \"dup\",".find("\"name\"").unwrap_or(0) as u64;
    let hits = state.controller.borrow().diagnostics_at_position(3, dup_col);
    assert_eq!(hits.len(), 1);
    let card = build_diagnostic_hover_card(&hits);
    assert!(matches!(
        card.blocks.first(),
        Some(kode_lsp::HoverBlock::DiagnosticBanner {
            is_error: false,
            code: Some(badge),
            message,
        }) if badge == "json duplicate-key" && message.contains("name")
    ));

    // 5. F2 / Shift+F2 jump between diagnostics.
    assert!(jump_diagnostic(&mut state, true));
    let first_notice = state.shell.notice.clone().unwrap_or_default();
    assert!(first_notice.contains("json "), "unexpected F2 notice: {first_notice}");
    assert!(jump_diagnostic(&mut state, false));
    let prev_notice = state.shell.notice.clone().unwrap_or_default();
    assert!(prev_notice.contains("json "), "unexpected Shift+F2 notice: {prev_notice}");

    // 6. Fixing the JSON immediately clears diagnostics to 0 errors / 0 warnings.
    let fixed = "{\n  \"name\": \"kode\"\n}\n";
    let doc_len = state.controller.borrow().active_document_snapshot().map_or(0, |(s, _)| s.len() as u64);
    state
        .controller
        .borrow_mut()
        .apply_tracked_edit_non_coalescing(ByteOffset(0), ByteOffset(doc_len), fixed, None)
        .unwrap_or_else(|e| panic!("edit fix failed: {e}"));
    let cleared = state.controller.borrow().diagnostics_fanout();
    assert_eq!((cleared.statusbar_errors, cleared.statusbar_warnings), (0, 0));
    assert!(state.controller.borrow().problems_projection(true).is_empty());
    assert!(cleared.editor_squiggles.is_empty());

    // 7. Clearing to empty buffer stays clean with 0 errors / 0 warnings.
    let fixed_len = fixed.len() as u64;
    state
        .controller
        .borrow_mut()
        .apply_tracked_edit_non_coalescing(ByteOffset(0), ByteOffset(fixed_len), "", None)
        .unwrap_or_else(|e| panic!("clear failed: {e}"));
    let empty_fanout = state.controller.borrow().diagnostics_fanout();
    assert_eq!((empty_fanout.statusbar_errors, empty_fanout.statusbar_warnings), (0, 0));

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn external_json_lsp_coexists_without_builtin_overwrite() {
    let (transport, mut server) = MockLspServer::start();
    let dyn_transport: std::sync::Arc<dyn LspTransport> = transport;
    let mut lsp = super::super::super::LspIntegration::new()
        .unwrap_or_else(|e| panic!("lsp init: {e}"));
    lsp.attach_and_initialize("vscode-json-language-server", dyn_transport, Some("file:///ws"))
        .unwrap_or_else(|e| panic!("init: {e}"));
    lsp.mark_test_transport_running();
    lsp.set_language("json");

    let buf = TextBuffer::create("C:/ws/broken.json", "{\"a\":1,}")
        .unwrap_or_else(|e| panic!("buffer: {e}"));
    let _ = lsp.refresh_stamp(&buf, 1).unwrap_or_else(|e| panic!("refresh: {e}"));
    assert_eq!(
        lsp.diagnostic_counts(),
        (0, 0),
        "built-in JSON analyzer must yield when an external JSON LSP is active"
    );

    lsp.stop_external_server();
    server.stop();
}

fn setup_json_session(
    tag: &str,
    filename: &str,
    content: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>) {
    let dir = std::env::temp_dir().join(format!(
        "kode-w41-jqf-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let root = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(root.join(filename), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
            kpui::prelude::Px(1280.0),
            kpui::prelude::Px(820.0),
        )),
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime failed: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern(filename);
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("focus failed: {e}"));
    (root, session)
}

#[test]
fn problems_quick_fix_and_undo_fix_trailing_comma_in_bad_json() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::git_log_lsp::W9Msg;
    use crate::workbench_app::services::notifications::ToastSeverity;

    let broken = "{\n  \"name\": \"kode\",\n}\n";
    let (root, mut session) = setup_json_session("problems-comma", "bad.json", broken);
    let loc_id = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let fanout = st.0.controller.borrow().diagnostics_fanout();
        assert_eq!((fanout.statusbar_errors, fanout.statusbar_warnings), (1, 0));
        st.0.paths.borrow_mut().intern_location("bad.json", 2, 17)
    };

    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::ProblemsQuickFix(loc_id)))
        .unwrap_or_else(|e| panic!("quick fix failed: {e}"));

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let (text, _) = st
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing doc"));
        assert_eq!(text, "{\n  \"name\": \"kode\"\n}\n");
        let fanout = st.0.controller.borrow().diagnostics_fanout();
        assert_eq!((fanout.statusbar_errors, fanout.statusbar_warnings), (0, 0));
        assert!(st.0.controller.borrow().problems_projection(true).is_empty());
        assert!(st.0.shell.notifications.visible_toasts().0.iter().any(|t| {
            t.severity == ToastSeverity::Success
                && t.body.contains("Applied Quick Fix: Remove trailing comma")
        }));
        let undone = st
            .0
            .controller
            .borrow_mut()
            .undo_active()
            .unwrap_or_else(|e| panic!("undo failed: {e}"));
        assert!(undone);
        let (restored, _) = st
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing doc after undo"));
        assert_eq!(restored, broken);
        assert_eq!(st.0.controller.borrow().diagnostics_fanout().statusbar_errors, 1);
    }

    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn alt_enter_and_hover_card_quick_fix_remove_trailing_comma_and_clear_hover() {
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::lsp_bridge::HoverAnchor;
    use crate::workbench_app::services::notifications::ToastSeverity;
    use kpui::platform::PlatformEvent;

    let broken = "{\n  \"name\": \"kode\",\n  \"count\": 1,\n}\n";
    let (root, mut state) = setup_json_state("alt-enter", "bad.json", broken);
    state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
    // 1. Move caret to line 3 (trailing comma) and press Alt+Enter.
    let line3_start = state
        .controller
        .borrow()
        .line_byte_range_for_view(3)
        .map_or(0, |(s, _)| s);
    state.controller.borrow_mut().set_active_cursor_offset(line3_start + 2);
    assert_eq!(state.controller.borrow().diagnostics_fanout().statusbar_errors, 1);
    let alt_enter = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x0D,
        modifiers: 4,
        pressed: true,
    };
    assert!(handle_platform_event(&mut state, &alt_enter));
    let (fixed, _) = state
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing doc"));
    assert_eq!(fixed, "{\n  \"name\": \"kode\",\n  \"count\": 1\n}\n");
    assert_eq!(state.controller.borrow().diagnostics_fanout().statusbar_errors, 0);
    assert!(state.shell.notifications.visible_toasts().0.iter().any(|t| {
        t.severity == ToastSeverity::Success
            && t.body.contains("Applied Quick Fix: Remove trailing comma")
    }));

    // 2. Undo restores trailing comma and syntax-error returns immediately.
    assert!(state.controller.borrow_mut().undo_active().unwrap_or(false));
    assert_eq!(state.controller.borrow().diagnostics_fanout().statusbar_errors, 1);

    // 3. Hover Diagnostic Card Quick Fix works even when the caret sits on line 1.
    state.controller.borrow_mut().set_active_cursor_offset(0);
    let comma_col = "  \"count\": 1,".find(',').unwrap_or(0) as u64;
    let hits = state.controller.borrow().diagnostics_at_position(3, comma_col);
    assert_eq!(hits.len(), 1);
    let card = build_diagnostic_hover_card(&hits);
    state
        .lsp_bridge
        .trigger_quick_doc_card(card, HoverAnchor::Pixel(120, 80));
    assert!(state.lsp_bridge.active_hover().is_some());
    assert!(super::quick_fix::try_apply_at_cursor_or_hover(&mut state, None));
    assert!(state.lsp_bridge.active_hover().is_none());
    assert_eq!(state.controller.borrow().diagnostics_fanout().statusbar_errors, 0);

    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn duplicate_key_quick_fix_removes_single_line_property_and_selects_multiline_property() {
    use crate::workbench_app::services::notifications::ToastSeverity;

    // Case 1: duplicate last property with trailing comma before '}' cleans both warning and error.
    let both = "{\n  \"name\": \"kode\",\n  \"name\": \"dup\",\n}\n";
    let (root1, mut st1) = setup_json_state("dup-last", "dup.json", both);
    let dup_col = "  \"name\": \"dup\",".find("\"name\"").unwrap_or(0) as u64;
    let line3_start = st1.controller.borrow().line_byte_range_for_view(3).map_or(0, |(s, _)| s);
    st1.controller
        .borrow_mut()
        .set_active_cursor_offset(line3_start + dup_col + 1);
    assert!(super::quick_fix::try_apply_at_cursor_or_hover(&mut st1, None));
    let (after1, _) = st1
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing doc"));
    assert_eq!(after1, "{\n  \"name\": \"kode\"\n}\n");
    assert_eq!(st1.controller.borrow().diagnostics_fanout().statusbar_errors, 0);
    assert_eq!(st1.controller.borrow().diagnostics_fanout().statusbar_warnings, 0);
    assert!(st1.controller.borrow_mut().undo_active().unwrap_or(false));
    let (undone1, _) = st1
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing doc"));
    assert_eq!(undone1, both);
    drop(st1);
    let _ = std::fs::remove_dir_all(&root1);

    // Case 2: multi-line duplicate property is NOT deleted; its duplicate key range is selected.
    let multi = "{\n  \"cfg\": {\n    \"a\": 1\n  },\n  \"cfg\": {\n    \"b\": 2\n  }\n}\n";
    let (root2, mut st2) = setup_json_state("dup-multi", "multi.json", multi);
    let line5_start = st2.controller.borrow().line_byte_range_for_view(5).map_or(0, |(s, _)| s);
    st2.controller
        .borrow_mut()
        .set_active_cursor_offset(line5_start + 3);
    assert!(super::quick_fix::try_apply_at_cursor_or_hover(&mut st2, None));
    let (after2, _) = st2
        .controller
        .borrow()
        .active_document_snapshot()
        .unwrap_or_else(|| panic!("missing doc"));
    assert_eq!(after2, multi);
    let sel = st2
        .controller
        .borrow()
        .active_view_state()
        .selection_range()
        .unwrap_or_else(|| panic!("expected duplicate key selection"));
    assert_eq!(&multi[sel.0 as usize..sel.1 as usize], "\"cfg\"");
    assert!(st2.shell.notifications.visible_toasts().0.iter().any(|t| {
        t.severity == ToastSeverity::Info && t.body.contains("Select duplicate key")
    }));
    drop(st2);
    let _ = std::fs::remove_dir_all(&root2);
}
