// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Search & Replace parity tests: scope sync, empty-active guard, single/regex/
//! untitled replacement, `preserve_case`, `include_ignored`, and file-type icons.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kode_core::search::{ReplaceReloadAction, SearchQuery, SearchScopeKind};
use kpui::kernel::Slot;
use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
use kpui::prelude::{Px, ScaleFactor, Size, WindowId};

use super::scope::{NO_ACTIVE_FILE_SCOPE_GLOB, empty_active_scope_hint, sync_modal_scope_to_kind};
use super::tree::{SnippetBudgetLayout, compute_snippet_max_chars};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::search_panel::modal_state::FindModalScope;
use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_replace_preview_with_template,
};
use crate::search_panel::replace::{
    ReplaceMatchSpan, ReplacementTemplate, replace_spans_in_text_with_template,
};
use crate::test_support::{TempWorkspace, key_down};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::i18n::{app_locale, set_app_locale, test_locale_guard, tr_in};
use crate::workbench_app::input::{build_live_search_query, restart_search};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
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
fn dynamic_snippet_width_scales_with_dock_width_and_uses_vector_icon() {
    let layout = SnippetBudgetLayout { flat: false, has_replace: true, has_dismiss: true };
    let narrow = compute_snippet_max_chars(200.0, 13, layout);
    let default_w = compute_snippet_max_chars(268.0, 13, layout);
    let wide = compute_snippet_max_chars(480.0, 13, layout);
    assert!(narrow >= 12 && default_w > narrow && wide > default_w);
    assert_eq!(compute_snippet_max_chars(1200.0, 13, layout), 120);
    assert!(compute_snippet_max_chars(480.0, 13, SnippetBudgetLayout { flat: true, ..layout }) < wide);
    assert_eq!(compute_snippet_max_chars(f32::NAN, 13, layout), 12);
    assert_eq!(compute_snippet_max_chars(-40.0, 13, layout), 12);

    let tree_src = include_str!("tree.rs");
    assert!(!tree_src.contains('↺') && tree_src.contains("KodeIcon::Refresh.source()") && tree_src.contains("search-replace-hit-a11y"));
}

#[test]
fn empty_active_file_scopes_never_widen_and_localize_hint() {
    let ws = TempWorkspace::new("empty-scope");
    ws.write("src/a.rs", "let s_tok = 1;\n");
    ws.write("b.rs", "let s_tok = 2;\n");
    let controller = Rc::new(RefCell::new(KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("{e}"))));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    {
        let mut c = controller.borrow_mut();
        for raw_id in c.live_tab_view_ids() {
            let _ = c.close_view(kode_core::services::ViewId::new(raw_id));
        }
        assert!(c.active_relative_path().is_empty());
    }
    state.shell.search_query = "s_tok".to_owned();
    for scope in [FindModalScope::Directory, FindModalScope::CurrentFile] {
        state.shell.w6.search_view.modal.scope = scope;
        let q = build_live_search_query(&state);
        assert!(q.include_globs.iter().any(|g| g == NO_ACTIVE_FILE_SCOPE_GLOB));
        assert!(q.exclude_globs.iter().any(|g| g == "**"));
    }
    let _guard = test_locale_guard();
    let prev = app_locale();
    set_app_locale(LocaleId::EnUs);
    assert_eq!(empty_active_scope_hint(FindModalScope::CurrentFile, None).as_deref(), Some("No active file for this scope"));
    assert_eq!(empty_active_scope_hint(FindModalScope::Project, None), None);
    assert_eq!(tr_in(LocaleId::ZhCn, "search-scope-no-active-file"), "当前范围没有活动文件");
    assert_eq!(tr_in(LocaleId::ZhCn, "search-replace-hit-a11y"), "替换此匹配");
    set_app_locale(prev);
}

#[test]
fn open_files_scope_syncs_and_replaces_single_untitled_match() {
    let ws = TempWorkspace::new("open-untitled");
    ws.write("src/a.rs", "let s_tok = 1;\n");
    let controller = Rc::new(RefCell::new(KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("{e}"))));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    {
        let mut c = controller.borrow_mut();
        for raw_id in c.live_tab_view_ids() {
            let _ = c.close_view(kode_core::services::ViewId::new(raw_id));
        }
        c.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        c.insert_text_at_cursor("first s_tok second s_tok").unwrap_or_else(|e| panic!("{e}"));
    }
    state.shell.search_query = "s_tok".to_owned();
    state.shell.w6.search_view.modal.scope = FindModalScope::OpenFiles;
    let q = build_live_search_query(&state);
    assert!(q.include_globs.is_empty() && q.exclude_globs.iter().any(|g| g == "**"));

    restart_search(&mut state);
    assert_eq!(state.shell.w6.search_view.scope.kind, SearchScopeKind::OpenOnly);
    wait_for_hits(&controller, 2);
    assert_eq!(controller.borrow().search_hit_count(), 2);
    let first = controller.borrow().all_search_hits()[0].clone();
    assert!(first.path.to_ascii_lowercase().starts_with("untitled-"));
    let action = controller.borrow_mut().replace_single_hit(&first.path, first.line, first.column, "REPLACED_ONE").unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(action, ReplaceReloadAction::ReloadedClean(_)));
    assert_eq!(controller.borrow().active_buffer().and_then(|b| b.read_text().ok()).unwrap_or_default(), "first REPLACED_ONE second s_tok");

    state.shell.w6.search_view.modal.scope = FindModalScope::Directory;
    assert_eq!(sync_modal_scope_to_kind(&mut state.shell.w6.search_view, Some("src\\a.rs")), SearchScopeKind::Directory("src".to_owned()));
}

#[test]
fn single_match_replace_leaves_other_matches_and_wires_sidebar_and_modal() {
    let ws = TempWorkspace::new("single-wire");
    ws.write("target.rs", "let a = old_sym;\nlet b = old_sym;\n");
    let mut platform = MockPlatformHost::new();
    let window = platform.create_window(WindowConfig::new("find-wire", Size::new(Px(1280.0), Px(820.0)))).unwrap_or_else(|e| panic!("{e}"));
    let host = ModalTestHost { window_id: window, viewport: Size::new(Px(1280.0), Px(820.0)), platform: platform.clone() };
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), host, ws.path(), window).unwrap_or_else(|e| panic!("{e}"));

    session.controller.borrow_mut().search("old_sym").unwrap_or_else(|e| panic!("{e}"));
    wait_for_hits(&session.controller, 2);
    let first = session.controller.borrow().all_search_hits()[0].clone();
    let res = session.controller.borrow_mut().replace_single_hit(&first.path, first.line, first.column, "new_sym").unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(res, ReplaceReloadAction::ReloadedClean(_)));
    assert_eq!(fs::read_to_string(ws.path().join("target.rs")).unwrap_or_default(), "let a = new_sym;\nlet b = old_sym;\n");

    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::SearchToggleReplace).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let left_slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or_else(|| panic!("left slots"));
    assert_ne!(left_slots.iter().find(|s| s.key == make_key("kode/search").child(46)).unwrap_or_else(|| panic!("sidebar btn")).binding, Slot::NONE_INDEX);

    platform.push_event(key_down(0x48, 0x0003));
    platform.push_event(kpui::platform::PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let modal_key = make_key("kode/overlay/find_in_files");
    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or_else(|| panic!("overlay slots"));
    assert_ne!(overlay_slots.iter().find(|s| s.key == modal_key.child(35)).unwrap_or_else(|| panic!("modal one")).binding, Slot::NONE_INDEX);
    assert_ne!(overlay_slots.iter().find(|s| s.key == modal_key.child(36)).unwrap_or_else(|| panic!("modal all")).binding, Slot::NONE_INDEX);
}

#[test]
fn regex_capture_groups_replace_across_disk_dirty_single_and_untitled() {
    let ws = TempWorkspace::new("regex-all");
    let lib = ws.write("lib.rs", "let a = alpha_old + beta_old;\nlet b = gamma_old;\n");
    ws.write("dirty.rs", "fn old() {}\n");
    ws.write("single.rs", "let x = first_old;\nlet y = second_old;\n");
    let root = fs::canonicalize(ws.path()).unwrap_or_else(|_| ws.path().to_path_buf());
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("{e}"));
    let template = ReplacementTemplate::new(r"(\w+)_old", "$1_new", ReplacePreviewOptions { case_sensitive: true, is_regex: true, preserve_case: false });

    wb.search_with_options(SearchQuery::new(r"(\w+)_old").with_regex(true).with_case_sensitive(true)).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut wb);
    let lib_targets: Vec<_> = wb.grouped_replace_targets().into_iter().filter(|(p, _)| p == "lib.rs").collect();
    let (snaps, issues) = wb.capture_global_replace_snapshots(wb.workspace_gen(), lib_targets);
    assert!(issues.is_empty());
    let preview = build_replace_preview_with_template(&snaps, &template);
    assert_eq!((preview.total_files, preview.files[0].diffs[0].after.as_str(), preview.files[0].diffs[1].after.as_str()), (1, "let a = alpha_new + beta_new;", "let b = gamma_new;"));
    assert_eq!(wb.execute_confirmed_global_replace_actions_with_template(&snaps, &template).0.replaced_matches, 3);
    assert_eq!(fs::read_to_string(&lib).unwrap_or_default(), "let a = alpha_new + beta_new;\nlet b = gamma_new;\n");

    wb.open_file("dirty.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.insert_text_at_cursor("let d = alpha_old;\nlet e = beta_old;\n").unwrap_or_else(|e| panic!("{e}"));
    wb.search_with_options(SearchQuery::new(r"(\w+)_old").with_regex(true).with_case_sensitive(true)).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut wb);
    let dirty_targets: Vec<_> = wb.grouped_replace_targets().into_iter().filter(|(p, _)| p == "dirty.rs").collect();
    let (dirty_snaps, _) = wb.capture_global_replace_snapshots(wb.workspace_gen(), dirty_targets);
    assert_eq!(wb.execute_confirmed_global_replace_actions_with_template(&dirty_snaps, &template).0.replaced_matches, 2);
    let dirty_text = wb.active_buffer().unwrap_or_else(|| panic!("buf")).read_text().unwrap_or_default();
    assert!(dirty_text.contains("let d = alpha_new;") && dirty_text.contains("let e = beta_new;") && !dirty_text.contains("$1"));

    let single_hit = wb.all_search_hits().iter().find(|h| h.path == "single.rs" && h.line == 2).cloned().unwrap_or_else(|| panic!("single hit"));
    assert!(matches!(wb.replace_single_hit_with_template(&single_hit.path, single_hit.line, single_hit.column, &template).unwrap_or_else(|e| panic!("{e}")), ReplaceReloadAction::ReloadedClean(_)));
    assert_eq!(fs::read_to_string(root.join("single.rs")).unwrap_or_default(), "let x = first_old;\nlet y = second_new;\n");

    let ws_u = TempWorkspace::new("untitled-regex");
    ws_u.write("seed.rs", "fn seed() {}\n");
    let mut wb_u = KodeWorkbench::new(ws_u.path()).unwrap_or_else(|e| panic!("{e}"));
    wb_u.open_search_results_in_editor_tab("demo").unwrap_or_else(|e| panic!("{e}"));
    wb_u.insert_text_at_cursor("alpha_old beta_old\n").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb_u.replace_open_untitled_buffers_with_template(&template), (1, 2));
    assert!(wb_u.active_buffer().unwrap_or_else(|| panic!("buf")).read_text().unwrap_or_default().contains("alpha_new beta_new"));
}

#[test]
fn preserve_case_include_ignored_and_file_type_icons_work() {
    let spans = vec![
        ReplaceMatchSpan { start_byte: 0, end_byte: 3, expected_text: "foo".to_owned() },
        ReplaceMatchSpan { start_byte: 4, end_byte: 7, expected_text: "Foo".to_owned() },
        ReplaceMatchSpan { start_byte: 8, end_byte: 11, expected_text: "FOO".to_owned() },
    ];
    let tpl = ReplacementTemplate::new("foo", "bar", ReplacePreviewOptions { case_sensitive: false, is_regex: false, preserve_case: true });
    assert_eq!(replace_spans_in_text_with_template("foo Foo FOO", &spans, &tpl).unwrap_or_else(|e| panic!("{e:?}")), ("bar Bar BAR".to_owned(), 3));

    let ws = TempWorkspace::new("ignored");
    ws.write(".gitignore", "ignored.rs\n");
    ws.write("visible.rs", "let hit = secret_tok;\n");
    ws.write("ignored.rs", "let hidden = secret_tok;\n");
    let controller = Rc::new(RefCell::new(KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("{e}"))));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.search_query = "secret_tok".to_owned();
    assert_eq!(Command::decode(Command::SearchToggleIncludeIgnored.raw()), WorkbenchMsg::SearchToggleIncludeIgnored);
    assert_eq!(Command::decode(Command::SearchTogglePreserveCase.raw()), WorkbenchMsg::SearchTogglePreserveCase);
    assert!(build_live_search_query(&state).respect_gitignore);
    state.shell.w6.search_view.scope.include_ignored = true;
    let ignored_q = build_live_search_query(&state);
    assert!(!ignored_q.respect_gitignore);
    state.controller.borrow_mut().search_with_options(ignored_q).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut state.controller.borrow_mut());
    assert!(state.controller.borrow().all_search_hits().iter().any(|h| h.path == "ignored.rs"));

    use crate::icons::file_icons::{EntryKind, classify_entry_icon};
    use crate::icons::theme::IconThemeId;
    let (rs, md, json) = (classify_entry_icon("lib.rs", EntryKind::File), classify_entry_icon("README.md", EntryKind::File), classify_entry_icon("package.json", EntryKind::File));
    assert!(rs != md && rs != json);
    let theme = IconThemeId::from_config("lucide");
    assert_ne!(theme.icon_source(rs), theme.icon_source(md));
}
