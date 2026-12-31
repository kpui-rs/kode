// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 37 Search sidebar micro-polish tests: `4px` summary gap, disabled Replace a11y flag,
//! and honest `ToastSeverity` summary notifications for per-file Replace and Replace All.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::search::{ReplaceReloadAction, SearchQuery};
use kpui::kernel::{Slot, SlotFlags};
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{HeadlessHost, Px, Size, Tx, ValueState, WindowId};
use kpui::types::LocalNodeKey;

use super::SUMMARY_TOP_GAP_PX;
use super::w24_tests::ModalTestHost;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::search_panel::replace::GlobalReplaceReport;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{PanelId, SettingsState};

static W37_SEARCH_SEQ: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let seq = W37_SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w37-search-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_search_complete(wb: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if wb.search_state() == SearchPanelState::Complete {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn sidebar_search_emits_4px_gap_before_summary_line() {
    let ws = Scratch::new("summary-gap");
    fs::write(ws.0.join("a.rs"), "let needle_gap = 1;\n").unwrap_or_else(|e| panic!("{e}"));
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
        .unwrap_or_else(|e| panic!("open search: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));
    let gap_key = make_key("kode/search").child(62);
    let left_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    let gap_slot = left_slots
        .iter()
        .find(|s| s.key == gap_key)
        .unwrap_or_else(|| panic!("missing 4px summary spacer node"));
    let ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.left, LocalNodeKey::semantic(gap_slot.key))
        .unwrap_or_else(|| panic!("missing FIXED_H layout override on summary spacer"));
    assert!((ov.height_px() - SUMMARY_TOP_GAP_PX).abs() < f32::EPSILON);
}

#[test]
fn per_file_replace_button_sets_disabled_flag_when_regex_invalid() {
    let ws = Scratch::new("replace-disabled");
    fs::write(ws.0.join("alpha.rs"), "let s = \"old_val[\";\n").unwrap_or_else(|e| panic!("{e}"));
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("w37-find", Size::new(Px(1440.0), Px(900.0))))
        .unwrap_or_else(|e| panic!("window: {e}"));
    let host = ModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1440.0), Px(900.0)),
        platform: platform.clone(),
    };
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
        .unwrap_or_else(|e| panic!("open search: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SearchToggleReplace)
        .unwrap_or_else(|e| panic!("expand replace: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SearchFocusQuery)
        .unwrap_or_else(|e| panic!("focus search: {e}"));
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: "old_val[".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("run valid literal search: {e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session
        .dispatch_message(WorkbenchMsg::ToggleSearchRegex)
        .unwrap_or_else(|e| panic!("enable regex on unclosed bracket: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild disabled: {e}"));

    let btn_key = make_key("kode/search").child(0x1000_0000).child(10);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    assert!(
        slots.iter().all(|s| s.key != btn_key),
        "stale per-file replace button must be cleared on invalid regex"
    );
    let (rx_err, stale, repl_ok) = {
        let c = session.controller.borrow();
        let (e, s, r) = c.search_validation_state();
        (e.is_some(), s, r)
    };
    assert!(rx_err, "invalid regex error must be populated");
    assert!(!stale, "results_stale must be false after clearing stale hits");
    assert!(!repl_ok, "replace must be disabled on invalid regex");
    assert!(session.controller.borrow().all_search_hits().is_empty());
    let _ = (Slot::NONE_INDEX, SlotFlags::DISABLED);
}

#[test]
fn per_file_replace_and_replace_all_emit_success_toasts_and_warn_on_skips() {
    let classify = KodeWorkbench::classify_replace_file_notice;
    let clean = GlobalReplaceReport {
        replaced_files: 1,
        replaced_matches: 2,
        ..GlobalReplaceReport::default()
    };
    let (sev, msg) = classify(&clean, &[]);
    assert_eq!(sev, ToastSeverity::Success);
    assert!(msg.contains('1') && msg.contains('2'), "unexpected summary: {msg}");

    let (skip_sev, _) = classify(
        &GlobalReplaceReport::default(),
        &[ReplaceReloadAction::SkippedExternalModified("a.rs".to_owned())],
    );
    assert_eq!(skip_sev, ToastSeverity::Warning);

    let (fail_sev, _) = classify(
        &GlobalReplaceReport::default(),
        &[ReplaceReloadAction::Failed {
            path: "a.rs".to_owned(),
            reason: "disk full".to_owned(),
        }],
    );
    assert_eq!(fail_sev, ToastSeverity::Error);

    let (empty_sev, _) = classify(&GlobalReplaceReport::default(), &[]);
    assert_eq!(empty_sev, ToastSeverity::Info);

    let ws = Scratch::new("replace-toast");
    fs::write(ws.0.join("alpha.rs"), "let t_tok = 1;\nlet u_tok = t_tok;\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("beta.rs"), "let v_tok = 3;\n").unwrap_or_else(|e| panic!("{e}"));
    let wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::INVALID,
    ));
    state.0.shell.search_query = "t_tok".to_owned();
    state.0.shell.w6.search_view.replace.expanded = true;
    state.0.shell.w6.search_view.replace.replacement = "t_new".to_owned();
    state
        .0
        .controller
        .borrow_mut()
        .start_live_search(SearchQuery::new("t_tok"))
        .unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());

    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceFile(alpha_id), &mut Tx::new())
        .unwrap_or_else(|e| panic!("replace file: {e:?}"));
    let (toasts, _) = state.0.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].severity, ToastSeverity::Success);
    assert_eq!(toasts[0].source, "Search");
    assert!(toasts[0].body.contains('2'), "expected match count in toast: {}", toasts[0].body);

    // Replace All across beta.rs must also emit a Success summary toast.
    state.0.shell.search_query = "v_tok".to_owned();
    state.0.shell.w6.search_view.replace.replacement = "v_new".to_owned();
    state
        .0
        .controller
        .borrow_mut()
        .start_live_search(SearchQuery::new("v_tok"))
        .unwrap_or_else(|e| panic!("search v_tok: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceAll, &mut Tx::new())
        .unwrap_or_else(|e| panic!("prepare replace all: {e:?}"));
    reduce_workbench(&mut state, WorkbenchMsg::SearchConfirmReplaceAll, &mut Tx::new())
        .unwrap_or_else(|e| panic!("confirm replace all: {e:?}"));
    assert_eq!(
        fs::read_to_string(ws.0.join("beta.rs")).unwrap_or_default(),
        "let v_new = 3;\n"
    );
    let (all_toasts, _) = state.0.shell.notifications.visible_toasts();
    assert!(
        all_toasts
            .iter()
            .any(|t| t.severity == ToastSeverity::Success && t.source == "Search" && t.body.contains('1')),
        "expected Replace All success toast, got {all_toasts:?}"
    );
}
