// @author kongweiguang

//! Round 4 regression tests closing Codex Round 3 P0/P1 findings strictly in `apps/kode`.

mod extra;

use std::fs;
use std::num::NonZeroU32;

use kode_buffer::{ByteOffset, DocumentId, RecoveryStream, TextBuffer};
use kpui::platform::PlatformEvent;
use kpui::prelude::{CloseDecision, Px, Size, WindowId};

use super::super::TempWorkspace;
use super::super::v7::support::{key, new_session, subtree, texts};
use crate::workbench_app::emit::{editor_columns_for, resolve_line_scroll_col};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::{WINDOW_CLOSE_EFFECT, WorkbenchMsg};
use crate::workbench_app::shell_state::{
    ActiveInput, DockArea, DrawerMode, PanelId, SideDockVisibility,
};

fn valid_window() -> WindowId {
    WindowId::new(0, NonZeroU32::MIN)
}

/// P0-01a: invalid window handle rejects discard before any mutation; locked discard preserves registry.
#[test]
fn r4_p0_01a_invalid_window_and_locked_discard_preserve_full_registry() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("file.txt"), b"initial").unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let (file_doc, untitled_doc, initial_views) = {
        let mut controller = session.controller.borrow_mut();
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "// welcome\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let file_doc = controller
            .open_file("file.txt")
            .unwrap_or_else(|e| panic!("{e}"))
            .document_id();
        controller.split_active().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(7), "changed")
            .unwrap_or_else(|e| panic!("{e}"));
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "untitled-data")
            .unwrap_or_else(|e| panic!("{e}"));
        let untitled_doc = controller
            .document_registry()
            .active_document_id()
            .unwrap_or_else(|| panic!("untitled doc missing"));
        let views = controller.document_registry().view_count();
        (file_doc, untitled_doc, views)
    };
    assert_eq!(
        session
            .runtime
            .negotiate_close(WindowId::INVALID)
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    // Invalid window handle must fail before calling controller discard or altering state.
    session
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let controller = session.controller.borrow();
        assert!(controller.pending_close_report().is_some());
        assert_eq!(controller.document_registry().view_count(), initial_views);
        assert_eq!(
            controller
                .document_registry()
                .document(file_doc)
                .and_then(|d| d.buffer().read_text().ok())
                .as_deref(),
            Some("changed")
        );
        assert_eq!(
            controller
                .document_registry()
                .document(untitled_doc)
                .and_then(|d| d.buffer().read_text().ok())
                .as_deref(),
            Some("untitled-data")
        );
    }
    let notice = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .shell
        .notice
        .clone()
        .unwrap_or_default();
    assert!(
        notice.contains("window handle"),
        "unexpected notice: {notice}"
    );
}

/// P0-01a: untitled-only dirty documents discard cleanly with no file-backed stream locks.
#[test]
fn r4_p0_01a_untitled_only_discard_allows_close() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut valid_session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        workspace.root(),
        valid_window(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    {
        let mut controller = valid_session.controller.borrow_mut();
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "scratch")
            .unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(
        valid_session
            .runtime
            .negotiate_close(valid_window())
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    valid_session
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        valid_session
            .controller
            .borrow()
            .pending_close_report()
            .is_none()
    );
    assert!(
        valid_session
            .runtime
            .take_pending_effects()
            .iter()
            .any(|effect| effect.tag() == WINDOW_CLOSE_EFFECT)
    );
}

/// P0-01b: discard never sweeps or erases another instance's unlocked crashed recovery journal.
#[test]
fn r4_p0_01b_discard_never_erases_other_instance_recovery_stream() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let doc_path = workspace.root().join("shared_journal.txt");
    fs::write(&doc_path, b"base-text").unwrap_or_else(|e| panic!("{e}"));

    // Instance A creates an unsaved edit and holds its exclusive recovery stream lock.
    let mut instance_a = TextBuffer::open_recovering(&doc_path, DocumentId::new(101))
        .unwrap_or_else(|e| panic!("{e}"));
    instance_a
        .apply_edit(ByteOffset(0), ByteOffset(4), "fromA")
        .unwrap_or_else(|e| panic!("{e}"));
    instance_a
        .flush_recovery()
        .unwrap_or_else(|e| panic!("{e}"));
    let wal_a = instance_a
        .recovery_path()
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("Instance A WAL missing"));
    let rec_a = wal_a
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split_once(".gen-"))
        .and_then(|(hex, _)| hex.parse::<kode_buffer::RecoveryId>().ok())
        .unwrap_or_else(|| panic!("Instance A recovery id parse failed"));

    // Instance B opens the same file while A is locked so B gets an independent recovery stream.
    let mut session_b = new_session(&workspace, 1440.0, 900.0);
    {
        let mut controller = session_b.controller.borrow_mut();
        controller
            .open_file("shared_journal.txt")
            .unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(4), "fromB")
            .unwrap_or_else(|e| panic!("{e}"));
        controller
            .active_buffer()
            .unwrap_or_else(|| panic!("Instance B buffer missing"))
            .flush_recovery()
            .unwrap_or_else(|e| panic!("{e}"));
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "b-scratch")
            .unwrap_or_else(|e| panic!("{e}"));
    }

    // Simulate Instance A crashing and releasing its recovery lock.
    drop(instance_a);
    assert!(wal_a.exists());

    assert_eq!(
        session_b
            .runtime
            .negotiate_close(valid_window())
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    session_b
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));

    // Instance A's independent recovery journal must remain untouched and undisarded.
    assert!(
        wal_a.exists(),
        "Instance A WAL was erased by Instance B discard"
    );
    let reopened_a = RecoveryStream::open(&doc_path, DocumentId::new(101), rec_a);
    assert!(
        reopened_a.is_ok(),
        "Instance A recovery stream should remain valid and non-discarded: {:?}",
        reopened_a.err()
    );
}

/// P1-02: clicking Search at 480x360 suspends typing instead of mutating Editor; moved bottom Search/Commit render.
#[test]
fn r4_p1_02_narrow_search_suspends_input_and_moved_bottom_panels_render() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 480.0, 360.0);
    let before = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    session
        .dispatch_message(WorkbenchMsg::FocusSearch)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    state.shell.viewport_width = 480.0;
    state.shell.viewport_height = 360.0;
    assert_eq!(state.shell.active_input, ActiveInput::Search);
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: valid_window(),
            text: "findme".to_string(),
            from_ime: false,
        }
    ));
    assert!(state.shell.search_query.is_empty());
    let after = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(
        after, before,
        "typing for hidden Search must not edit document"
    );

    // Move Search and Commit to Bottom dock and verify real bodies emit non-empty controls.
    let mut wide = new_session(&workspace, 1440.0, 900.0);
    wide.dispatch_message(WorkbenchMsg::MovePanel(PanelId::Search, DockArea::Bottom))
        .unwrap_or_else(|e| panic!("{e}"));
    let search_texts = texts(&wide, &subtree(&wide, key("kode/bottom/body")));
    let search_ready = crate::workbench_app::i18n::tr("search-status-ready");
    let search_placeholder = crate::workbench_app::i18n::tr("search-in-project-placeholder");
    assert!(
        search_texts
            .iter()
            .any(|t| t == &search_ready || t == &search_placeholder),
        "expected Search body in bottom dock, got: {search_texts:?}"
    );
    wide.dispatch_message(WorkbenchMsg::MovePanel(PanelId::Commit, DockArea::Bottom))
        .unwrap_or_else(|e| panic!("{e}"));
    let commit_texts = texts(&wide, &subtree(&wide, key("kode/bottom/body")));
    let commit_placeholder = crate::workbench_app::i18n::tr("git-commit-placeholder");
    let commit_empty = crate::workbench_app::i18n::tr("git-commit-no-changes");
    assert!(
        commit_texts
            .iter()
            .any(|t| t == &commit_placeholder || t == &commit_empty),
        "expected Commit body in bottom dock, got: {commit_texts:?}"
    );
}

/// P1-04: two long ASCII or CJK lines stay aligned at the exact same horizontal viewport column.
#[test]
fn r4_p1_04_two_long_lines_share_exact_horizontal_viewport_anchor() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let ascii = format!("{}\n{}\n", "a".repeat(10_000), "b".repeat(10_000));
    let cjk = format!("{}\n{}\n", "中".repeat(4_000), "国".repeat(4_000));
    fs::write(workspace.root().join("two_ascii.txt"), &ascii).unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("two_cjk.txt"), &cjk).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 960.0, 600.0);
    let cols = editor_columns_for(
        960.0,
        SideDockVisibility {
            left: true,
            right: false,
        },
    );
    let mut controller = session.controller.borrow_mut();
    controller.set_viewport_metrics(20, cols);

    controller
        .open_file("two_ascii.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    let scroll_col = controller.active_view_state().scroll_col;
    let view = controller.view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    assert_eq!(view.editor_lines[0].slice_start_col, scroll_col);
    assert_eq!(view.editor_lines[1].slice_start_col, scroll_col);
    assert_eq!(
        resolve_line_scroll_col(&view.editor_lines[0], scroll_col, cols),
        0
    );
    assert_eq!(
        resolve_line_scroll_col(&view.editor_lines[1], scroll_col, cols),
        0
    );
    assert_eq!(
        view.editor_lines[0].text.len(),
        view.editor_lines[1].text.len()
    );

    controller
        .open_file("two_cjk.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    let cjk_scroll = controller.active_view_state().scroll_col;
    let cjk_view =
        controller.view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    assert_eq!(cjk_view.editor_lines[0].slice_start_col, cjk_scroll);
    assert_eq!(cjk_view.editor_lines[1].slice_start_col, cjk_scroll);
    assert!(cjk_view.editor_lines[1].text.starts_with('国'));
}
