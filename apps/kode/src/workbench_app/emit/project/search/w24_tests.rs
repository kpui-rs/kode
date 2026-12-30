// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 24 Search & Replace parity tests: scope sync, empty-active guard, single-match replace
//! in sidebar/modal/untitled buffers, responsive snippet budgeting, and vector replace icon.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kode_core::search::{ReplaceReloadAction, SearchScopeKind};
use kpui::kernel::Slot;
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{Px, ScaleFactor, Size, WindowId};

use super::scope::{NO_ACTIVE_FILE_SCOPE_GLOB, empty_active_scope_hint, sync_modal_scope_to_kind};
use super::tree::{SnippetBudgetLayout, compute_snippet_max_chars};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::modal_state::FindModalScope;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::i18n::{app_locale, set_app_locale, test_locale_guard, tr_in};
use crate::workbench_app::input::{build_live_search_query, restart_search};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{PanelId, SettingsState};

#[derive(Debug)]
pub(super) struct ModalTestHost {
    pub(super) window_id: WindowId,
    pub(super) viewport: Size<Px>,
    pub(super) platform: MockPlatformHost,
}

impl kpui::host::RuntimeHost for ModalTestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for ModalTestHost {}

fn temp_ws(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w24-{label}-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn wait_for_hits(controller: &Rc<RefCell<KodeWorkbench>>, min_hits: usize) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let _ = controller.borrow_mut().poll_async_services();
        if controller.borrow().search_hit_count() >= min_hits {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn dynamic_snippet_width_scales_with_dock_width_and_uses_vector_icon() {
    let layout = SnippetBudgetLayout {
        flat: false,
        has_replace: true,
        has_dismiss: true,
    };
    let narrow = compute_snippet_max_chars(200.0, 13, layout);
    let default_w = compute_snippet_max_chars(268.0, 13, layout);
    let wide = compute_snippet_max_chars(480.0, 13, layout);
    let bottom = compute_snippet_max_chars(1200.0, 13, layout);
    assert!(narrow >= 12);
    assert!(default_w > narrow, "default={default_w} narrow={narrow}");
    assert!(wide > default_w, "wide={wide} default={default_w}");
    assert_eq!(bottom, 120);

    let flat_layout = SnippetBudgetLayout { flat: true, ..layout };
    assert!(compute_snippet_max_chars(480.0, 13, flat_layout) < wide);
    assert_eq!(compute_snippet_max_chars(f32::NAN, 13, layout), 12);
    assert_eq!(compute_snippet_max_chars(-40.0, 13, layout), 12);

    let tree_src = include_str!("tree.rs");
    assert!(!tree_src.contains('↺'), "raw replace glyph must be removed");
    assert!(tree_src.contains("KodeIcon::Refresh.source()"));
    assert!(tree_src.contains("search-replace-hit-a11y"));
}

#[test]
fn empty_active_file_scopes_never_widen_and_localize_hint() {
    let dir = temp_ws("empty-scope");
    std::fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir src: {e}"));
    std::fs::write(dir.join("src/a.rs"), "let w24_tok = 1;\n").unwrap_or_else(|e| panic!("a: {e}"));
    std::fs::write(dir.join("b.rs"), "let w24_tok = 2;\n").unwrap_or_else(|e| panic!("b: {e}"));

    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb init: {e}")),
    ));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    {
        let mut c = controller.borrow_mut();
        for raw_id in c.live_tab_view_ids() {
            let _ = c.close_view(kode_core::services::ViewId::new(raw_id));
        }
        assert!(c.active_relative_path().is_empty());
    }

    state.shell.search_query = "w24_tok".to_owned();
    for scope in [FindModalScope::Directory, FindModalScope::CurrentFile] {
        state.shell.w6.search_view.modal.scope = scope;
        let q = build_live_search_query(&state);
        assert!(q.include_globs.iter().any(|g| g == NO_ACTIVE_FILE_SCOPE_GLOB));
        assert!(q.exclude_globs.iter().any(|g| g == "**"));
    }

    let _guard = test_locale_guard();
    let prev = app_locale();
    set_app_locale(LocaleId::EnUs);
    assert_eq!(
        empty_active_scope_hint(FindModalScope::CurrentFile, None).as_deref(),
        Some("No active file for this scope")
    );
    assert_eq!(empty_active_scope_hint(FindModalScope::Project, None), None);
    assert_eq!(
        tr_in(LocaleId::ZhCn, "search-scope-no-active-file"),
        "当前范围没有活动文件"
    );
    assert_eq!(tr_in(LocaleId::ZhCn, "search-replace-hit-a11y"), "替换此匹配");
    set_app_locale(prev);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_files_scope_syncs_and_replaces_single_untitled_match() {
    let dir = temp_ws("open-untitled");
    std::fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir src: {e}"));
    std::fs::write(dir.join("src/a.rs"), "let w24_tok = 1;\n").unwrap_or_else(|e| panic!("a: {e}"));
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb init: {e}")),
    ));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    {
        let mut c = controller.borrow_mut();
        for raw_id in c.live_tab_view_ids() {
            let _ = c.close_view(kode_core::services::ViewId::new(raw_id));
        }
        c.new_untitled().unwrap_or_else(|e| panic!("untitled: {e}"));
        c.insert_text_at_cursor("first w24_tok second w24_tok")
            .unwrap_or_else(|e| panic!("insert: {e}"));
    }

    state.shell.search_query = "w24_tok".to_owned();
    state.shell.w6.search_view.modal.scope = FindModalScope::OpenFiles;
    let q = build_live_search_query(&state);
    assert!(q.include_globs.is_empty());
    assert!(q.exclude_globs.iter().any(|g| g == "**"));

    restart_search(&mut state);
    assert_eq!(state.shell.w6.search_view.scope.kind, SearchScopeKind::OpenOnly);
    wait_for_hits(&controller, 2);
    assert_eq!(controller.borrow().search_hit_count(), 2);

    let first = controller.borrow().all_search_hits()[0].clone();
    assert!(first.path.to_ascii_lowercase().starts_with("untitled-"));
    let action = controller
        .borrow_mut()
        .replace_single_hit(&first.path, first.line, first.column, "REPLACED_ONE")
        .unwrap_or_else(|e| panic!("replace untitled: {e}"));
    assert!(matches!(action, ReplaceReloadAction::ReloadedClean(_)));
    let after = controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(after, "first REPLACED_ONE second w24_tok");

    state.shell.w6.search_view.modal.scope = FindModalScope::Directory;
    assert_eq!(
        sync_modal_scope_to_kind(&mut state.shell.w6.search_view, Some("src\\a.rs")),
        SearchScopeKind::Directory("src".to_owned())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn single_match_replace_leaves_other_matches_and_wires_sidebar_and_modal() {
    let dir = temp_ws("single-wire");
    std::fs::write(dir.join("target.rs"), "let a = old_sym;\nlet b = old_sym;\n")
        .unwrap_or_else(|e| panic!("write target: {e}"));
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("w24-find", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window: {e}"));
    let host = ModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));

    session.controller.borrow_mut().search("old_sym").unwrap_or_else(|e| panic!("s: {e}"));
    wait_for_hits(&session.controller, 2);
    let hits = session.controller.borrow().all_search_hits().to_vec();
    let res = session
        .controller
        .borrow_mut()
        .replace_single_hit(&hits[0].path, hits[0].line, hits[0].column, "new_sym")
        .unwrap_or_else(|e| panic!("replace single: {e}"));
    assert!(matches!(res, ReplaceReloadAction::ReloadedClean(_)));
    assert_eq!(
        std::fs::read_to_string(dir.join("target.rs")).unwrap_or_default(),
        "let a = new_sym;\nlet b = old_sym;\n"
    );

    assert_sidebar_and_modal_replace_buttons(&mut session, &mut platform, window);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_sidebar_and_modal_replace_buttons(
    session: &mut crate::fixture::WorkbenchSession<ModalTestHost>,
    platform: &mut MockPlatformHost,
    window: WindowId,
) {
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
        .unwrap_or_else(|e| panic!("open search: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SearchToggleReplace)
        .unwrap_or_else(|e| panic!("expand replace: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild left: {e}"));
    let search_key = make_key("kode/search");
    let left_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    let sidebar_btn = left_slots
        .iter()
        .find(|s| s.key == search_key.child(46))
        .unwrap_or_else(|| panic!("sidebar Replace button missing"));
    assert_ne!(sidebar_btn.binding, Slot::NONE_INDEX);

    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x48,
        pressed: true,
        modifiers: 0x0003,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("run modal: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild modal: {e}"));
    let modal_key = make_key("kode/overlay/find_in_files");
    let overlay_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let modal_one = overlay_slots
        .iter()
        .find(|s| s.key == modal_key.child(35))
        .unwrap_or_else(|| panic!("modal Replace button missing"));
    let modal_all = overlay_slots
        .iter()
        .find(|s| s.key == modal_key.child(36))
        .unwrap_or_else(|| panic!("modal Replace All button missing"));
    assert_ne!(modal_one.binding, Slot::NONE_INDEX);
    assert_ne!(modal_all.binding, Slot::NONE_INDEX);
}
