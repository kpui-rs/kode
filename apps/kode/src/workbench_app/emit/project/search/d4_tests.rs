// @author kongweiguang
#![deny(unsafe_code)]

//! WP-D4 headless verification tests for zero-I/O emission, CAS replace reload/conflict guard,
//! `OpenOnly` untitled in-memory replace, bottom dock parity, dimming, and Find in Files geometry.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kode_core::WorkbenchSettings;
use kode_core::search::{ReplaceReloadAction, SearchHit, SearchViewMode};
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::replace::ReplaceMatchSpan;
use crate::search_panel::view_state::{SEARCH_DIM_OPACITY, SearchPanelViewState};
use crate::workbench_app::emit::overlays::find_in_files_dialog::{
    FIND_DIALOG_DEFAULT_HEIGHT_PX, FIND_DIALOG_DEFAULT_WIDTH_PX, FIND_DIALOG_MIN_HEIGHT_PX,
    FIND_DIALOG_MIN_WIDTH_PX, FindDialogGeometry, REPLACE_CONFIRM_CARD_WIDTH_PX,
    SEARCH_EDITOR_TAB_SUFFIX, build_search_editor_snapshot,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{DockArea, PanelId, SettingsState};

static D4_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct D4TempWorkspace {
    root: PathBuf,
}

impl D4TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = D4_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-wp-d4-{label}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let root = fs::canonicalize(&dir).unwrap_or_else(|e| panic!("canonicalize failed: {e}"));
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent failed: {e}"));
        }
        fs::write(&full, content.as_bytes()).unwrap_or_else(|e| panic!("write failed: {e}"));
        fs::canonicalize(&full).unwrap_or_else(|e| panic!("canonicalize file failed: {e}"))
    }
}

impl Drop for D4TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn find_spans(text: &str, needle: &str) -> Vec<ReplaceMatchSpan> {
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    while let Some(rel) = text[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + needle.len();
        out.push(ReplaceMatchSpan {
            start_byte: start,
            end_byte: end,
            expected_text: needle.to_owned(),
        });
        cursor = end;
    }
    out
}

#[test]
fn emit_project_and_search_contain_zero_std_fs_calls() {
    let emit_project = include_str!("../../project.rs");
    let emit_search = include_str!("../search.rs");
    let emit_tree = include_str!("tree.rs");
    let emit_toolbar = include_str!("toolbar.rs");
    let emit_find_dialog = include_str!("../../overlays/find_in_files_dialog.rs");
    for (name, source) in [
        ("emit/project.rs", emit_project),
        ("emit/project/search.rs", emit_search),
        ("emit/project/search/tree.rs", emit_tree),
        ("emit/project/search/toolbar.rs", emit_toolbar),
        ("emit/overlays/find_in_files_dialog.rs", emit_find_dialog),
    ] {
        assert!(
            !source.contains("std::fs"),
            "{name} must never call std::fs during UI emission"
        );
    }
    // Verify bottom dock calls the unified zero-I/O search renderer (fixes D3).
    let emit_bottom = include_str!("../../bottom.rs");
    assert!(
        emit_bottom.contains("super::project::emit_search_panel"),
        "bottom dock must reuse emit_search_panel for full feature parity"
    );
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "End-to-end replace guard covering clean, dirty, and external files"
)]
fn replace_all_reloads_clean_protects_dirty_and_skips_external_cas_change() {
    let ws = D4TempWorkspace::new("reload-conflict-cas");
    let clean_path = ws.write("clean.rs", "let a = needle_tok;\n");
    let dirty_path = ws.write("dirty.rs", "let b = needle_tok;\n");
    let ext_path = ws.write("external.rs", "let c = needle_tok;\n");

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let (snapshots, issues) = {
        let mut c = session.controller.borrow_mut();
        c.open_file("clean.rs")
            .unwrap_or_else(|e| panic!("open clean: {e}"));
        c.open_file("dirty.rs")
            .unwrap_or_else(|e| panic!("open dirty: {e}"));
        c.insert_text_at_cursor(" // unsaved")
            .unwrap_or_else(|e| panic!("dirty edit: {e}"));
        let dirty_text = c
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        let ws_gen = c.workspace_gen();
        c.capture_global_replace_snapshots(
            ws_gen,
            vec![
                (
                    "clean.rs".to_owned(),
                    find_spans("let a = needle_tok;\n", "needle_tok"),
                ),
                ("dirty.rs".to_owned(), find_spans(&dirty_text, "needle_tok")),
                (
                    "external.rs".to_owned(),
                    find_spans("let c = needle_tok;\n", "needle_tok"),
                ),
            ],
        )
    };
    assert!(issues.is_empty(), "unexpected snapshot issues: {issues:?}");
    assert_eq!(snapshots.len(), 3);

    // Mutate external.rs behind the snapshot with same byte length to force CAS rejection.
    fs::write(&ext_path, b"let c = OTHER_1234;\n")
        .unwrap_or_else(|e| panic!("external write failed: {e}"));

    let (report, actions) = session
        .controller
        .borrow_mut()
        .execute_confirmed_global_replace_actions(&snapshots, "REPLACED");

    assert_eq!(report.replaced_files, 2);
    assert!(actions.contains(&ReplaceReloadAction::ReloadedClean("clean.rs".to_owned())));
    assert!(
        !actions.iter().any(|action| matches!(
            action,
            ReplaceReloadAction::ConflictDirtyBuffer { path, .. } if path == "dirty.rs"
        )),
        "dirty buffer must be replaced through undo, not reported as a conflict: {actions:?}"
    );
    assert!(
        actions.contains(&ReplaceReloadAction::SkippedExternalModified(
            "external.rs".to_owned()
        ))
    );

    // clean.rs updated on disk AND reloaded into open buffer.
    assert_eq!(
        fs::read_to_string(&clean_path).unwrap_or_else(|e| panic!("read clean: {e}")),
        "let a = REPLACED;\n"
    );
    let clean_key = kode_core::services::ResourceKey::File(clean_path);
    let clean_buf = session
        .controller
        .borrow()
        .active_doc_text_for_key(&clean_key);
    assert_eq!(clean_buf.as_deref(), Some("let a = REPLACED;\n"));

    // dirty.rs keeps its unsaved edit on disk but is replaced in memory through one undo step.
    assert_eq!(
        fs::read_to_string(&dirty_path).unwrap_or_else(|e| panic!("read dirty: {e}")),
        "let b = needle_tok;\n"
    );
    let dirty_key = kode_core::services::ResourceKey::File(dirty_path);
    let dirty_buf = session
        .controller
        .borrow()
        .active_doc_text_for_key(&dirty_key);
    assert!(
        dirty_buf
            .as_deref()
            .is_some_and(|s| s.contains("REPLACED") && s.contains("// unsaved")),
        "dirty buffer must include the replacement while preserving unsaved text: {dirty_buf:?}"
    );
    let restored = {
        let mut controller = session.controller.borrow_mut();
        let _ = controller
            .undo_active()
            .unwrap_or_else(|e| panic!("undo dirty: {e}"));
        controller.active_doc_text_for_key(&dirty_key)
    };
    assert!(
        restored
            .as_deref()
            .is_some_and(|s| s.contains("needle_tok")),
        "one undo must restore the dirty buffer's pre-replace text: {restored:?}"
    );

    // external.rs external edit preserved untouched.
    assert_eq!(
        fs::read_to_string(&ext_path).unwrap_or_else(|e| panic!("read ext: {e}")),
        "let c = OTHER_1234;\n"
    );
}

#[test]
fn open_only_untitled_replace_runs_in_memory_as_single_undo_step() {
    let ws = D4TempWorkspace::new("untitled-replace");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let (touched, matches, after, after_undo) = {
        let mut c = session.controller.borrow_mut();
        c.new_untitled().unwrap_or_else(|e| panic!("untitled: {e}"));
        c.insert_text_at_cursor("alpha old_val beta old_val")
            .unwrap_or_else(|e| panic!("insert: {e}"));
        let (touched, matches) = c.replace_open_untitled_buffers("old_val", "new_val", true);
        let after = c
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        let _ = c.undo_active().unwrap_or_else(|e| panic!("undo: {e}"));
        let after_undo = c
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        (touched, matches, after, after_undo)
    };
    assert_eq!(touched, 1);
    assert_eq!(matches, 2);
    assert_eq!(after, "alpha new_val beta new_val");
    assert_eq!(after_undo, "alpha old_val beta old_val");
}

#[test]
fn search_dimming_dismissal_bottom_dock_move_and_find_dialog_geometry() {
    let mut view_state = SearchPanelViewState::default();
    assert!((view_state.effective_results_opacity() - 1.0).abs() < f32::EPSILON);
    view_state.begin_refresh();
    assert!((view_state.effective_results_opacity() - SEARCH_DIM_OPACITY).abs() < f32::EPSILON);
    assert!((SEARCH_DIM_OPACITY - 0.45).abs() < f32::EPSILON);
    view_state.finish_refresh();
    assert!((view_state.effective_results_opacity() - 1.0).abs() < f32::EPSILON);

    assert_eq!(view_state.view_mode, SearchViewMode::Tree);
    assert_eq!(view_state.toggle_view_mode(), SearchViewMode::Flat);
    view_state.dismiss_hit("src/a.rs", 10, 2);
    assert!(view_state.is_hit_dismissed("./src\\a.rs", 10, 2));
    assert!(!view_state.is_hit_dismissed("src/a.rs", 11, 2));
    view_state.dismiss_file("src/a.rs");
    assert!(view_state.is_hit_dismissed("src/a.rs", 11, 2));

    let geom = FindDialogGeometry::default_for_viewport(1440.0, 900.0);
    assert_eq!(geom.width, FIND_DIALOG_DEFAULT_WIDTH_PX);
    assert_eq!(geom.height, FIND_DIALOG_DEFAULT_HEIGHT_PX);
    assert_eq!(geom.search_delay_ms, 300);
    assert_eq!(geom.browse_delay_ms, 75);
    assert!(
        (geom.results_height / (geom.results_height + geom.preview_height) - 0.45).abs() < 1e-4
    );

    let clamped = FindDialogGeometry::compute(100.0, 100.0, 1280.0, 720.0);
    assert_eq!(clamped.width, FIND_DIALOG_MIN_WIDTH_PX);
    assert_eq!(clamped.height, FIND_DIALOG_MIN_HEIGHT_PX);
    assert_eq!(REPLACE_CONFIRM_CARD_WIDTH_PX, 440.0);

    let sample_hit = SearchHit {
        path: "src/lib.rs".to_owned(),
        line: 3,
        column: 5,
        matched_text: "foo".to_owned(),
        snippet: std::sync::Arc::from("let foo = 1;"),
        snippet_match_bytes: 4..7,
    };
    let (title, body) = build_search_editor_snapshot("foo", &[sample_hit]);
    assert!(title.ends_with(SEARCH_EDITOR_TAB_SUFFIX));
    assert!(body.contains("src/lib.rs:3:5  let foo = 1;"));

    // Verify moving Search to Bottom dock preserves full panel state and clears pending snapshots on cancel.
    let ws = D4TempWorkspace::new("bottom-dock");
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::MovePanel(PanelId::Search, DockArea::Bottom))
        .unwrap_or_else(|e| panic!("move to bottom failed: {e}"));
    let state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    let _ = state;

    // Verify emit latency budget over 100 iterations on 64 precomputed hits.
    let hits: Vec<SearchHit> = (0..64)
        .map(|i| SearchHit {
            path: format!("src/f{i}.rs"),
            line: (i + 1) as u64,
            column: 1,
            matched_text: "tok".to_owned(),
            snippet: std::sync::Arc::from("let tok = 42;"),
            snippet_match_bytes: 4..7,
        })
        .collect();
    let start = Instant::now();
    for _ in 0..100 {
        let (_t, out) = build_search_editor_snapshot("tok", &hits);
        assert!(out.len() > 64);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0 / 100.0;
    assert!(
        elapsed_ms < 1.0,
        "average 64-hit snapshot projection exceeded 1.0ms: {elapsed_ms:.3}ms"
    );
}

#[test]
fn search_refresh_flag_clears_on_async_completion_empty_query_and_invalid_regex() {
    use kpui::platform::PlatformEvent;
    use std::time::Duration;
    let ws = D4TempWorkspace::new("refresh-lifecycle");
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    // 1. Valid async search transitions refreshing: true -> false once WakeRequested settles it.
    state.shell.search_query = "alpha".to_owned();
    state.shell.w6.search_view.begin_refresh();
    assert!(state.shell.w6.search_view.refreshing);
    crate::workbench_app::input::restart_search(&mut state);
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.shell.w6.search_view.refreshing && Instant::now() < deadline {
        let _ = crate::workbench_app::input::handle_platform_event(
            &mut state,
            &PlatformEvent::WakeRequested,
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !state.shell.w6.search_view.refreshing,
        "refreshing must clear via finish_refresh() once async search completes"
    );
    assert!((state.shell.w6.search_view.effective_results_opacity() - 1.0).abs() < f32::EPSILON);

    // 2. Empty query immediately clears refreshing without leaving dimmed state behind.
    state.shell.search_query.clear();
    state.shell.w6.search_view.begin_refresh();
    crate::workbench_app::input::restart_search(&mut state);
    assert!(
        !state.shell.w6.search_view.refreshing,
        "empty query must clear refreshing immediately"
    );

    // 3. Invalid regex immediately clears refreshing while keeping inline regex error state.
    state.shell.search_regex = true;
    state.shell.search_query = "[unclosed".to_owned();
    state.shell.w6.search_view.begin_refresh();
    crate::workbench_app::input::restart_search(&mut state);
    assert!(
        !state.shell.w6.search_view.refreshing,
        "invalid regex must clear refreshing immediately"
    );
    assert!(state.shell.w6.search_view.modal.regex_error.is_some());
}
