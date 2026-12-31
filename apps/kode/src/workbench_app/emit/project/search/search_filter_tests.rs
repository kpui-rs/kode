// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Search filter, snippet windowing, per-file Replace button/toasts,
//! summary gap, localized invalid-regex banner, and negated file-mask tests.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kode_core::search::{ReplaceReloadAction, SearchQuery};
use kpui::kernel::{Slot, SlotFlags};
use kpui::kit::contrast_ratio;
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{Color, HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};
use kpui::types::LocalNodeKey;

use super::search_replace_tests::ModalTestHost;
use super::snippet::{SnippetBudgetLayout, compute_snippet_max_chars, format_hit_snippet};
use super::{SUMMARY_TOP_GAP_PX, format_regex_error_banner};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::search_panel::replace::GlobalReplaceReport;
use crate::test_support::TempWorkspace;
use crate::theme::KodeThemeId;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::i18n::{app_locale, set_app_locale, test_locale_guard};
use crate::workbench_app::input::restart_search;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{DrawerMode, PanelId, SettingsState};
use crate::workbench_app::theme::{UiTheme, palette_for_preset, theme_colors_for_preset};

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

fn search_versions(session: &crate::fixture::WorkbenchSession<ModalTestHost>) -> (u64, u64) {
    let shell = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.shell;
    let c = session.controller.borrow();
    (c.left_panel_version(shell, true).search_gen, c.bottom_panel_version(shell, DrawerMode::Split).search_gen)
}

#[test]
fn snippet_windowing_handles_short_default_long_and_cjk_lines() {
    let raw = "    pub fn shared_token() -> i32 { 1 }\r\n";
    let ms = raw.find("shared_token").unwrap_or_else(|| panic!("token"));
    let (snippet, range) = format_hit_snippet(raw, ms, ms + 12, 40);
    assert_eq!(snippet, "pub fn shared_token() -> i32 { 1 }");
    let (s, e) = range.unwrap_or_else(|| panic!("range"));
    assert_eq!(&snippet[s as usize..e as usize], "shared_token");

    let max_chars = compute_snippet_max_chars(268.0, 13, SnippetBudgetLayout { flat: false, has_replace: true, has_dismiss: true });
    assert!(max_chars >= 26);
    let (s_def, r_def) = format_hit_snippet("pub fn shared_token() -> i32 { 1 }", 7, 19, max_chars);
    assert!(s_def.starts_with("pub fn shared_token") && !s_def.starts_with('…'));
    let (a, b) = r_def.unwrap_or_else(|| panic!("range"));
    assert_eq!(&s_def[a as usize..b as usize], "shared_token");

    let near_start = "pub fn shared_token() -> Result<VeryLongReturnType, CustomError> { todo }";
    let (s1, r1) = format_hit_snippet(near_start, 7, 19, 28);
    assert!(!s1.starts_with('…') && s1.ends_with('…'));
    let (a, b) = r1.unwrap_or_else(|| panic!("range"));
    assert_eq!(&s1[a as usize..b as usize], "shared_token");

    let middle = "alpha_beta_gamma_delta_epsilon target_needle_token zeta_eta_theta_iota_kappa";
    let mm = middle.find("target_needle_token").unwrap_or_else(|| panic!("mid"));
    let (s2, r2) = format_hit_snippet(middle, mm, mm + 19, 28);
    assert!(s2.starts_with('…') && s2.ends_with('…'));
    let (a, b) = r2.unwrap_or_else(|| panic!("range"));
    assert_eq!(&s2[a as usize..b as usize], "target_needle_token");

    let cjk_end = "    let message = \"前缀文本非常长需要滚动到末尾查找 目标令牌\";";
    let cm = cjk_end.find("目标令牌").unwrap_or_else(|| panic!("cjk"));
    let (s3, r3) = format_hit_snippet(cjk_end, cm, cm + "目标令牌".len(), 18);
    assert!(s3.starts_with('…') && !s3.ends_with('…'));
    let (a, b) = r3.unwrap_or_else(|| panic!("range"));
    assert_eq!(&s3[a as usize..b as usize], "目标令牌");
}

#[test]
fn per_file_replace_button_renders_in_replace_mode_and_respects_dismiss_and_case() {
    let ws = TempWorkspace::new("replace-btn");
    ws.write("alpha.rs", "let a = item_10;\nlet b = item_20;\nlet c = item_30;\n");
    ws.write("beta.rs", "let d = item_40;\nlet e = item_50;\n");
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))), ws.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("{e}"));
    session.controller.borrow_mut().search("item_").unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let btn_key = make_key("kode/search").child(0x1000_0000).child(10);
    assert!(!session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().any(|s| s.key == btn_key));

    session.dispatch_message(WorkbenchMsg::SearchToggleReplace).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let open_slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let (idx, slot) = open_slots.iter().enumerate().find(|(_, s)| s.key == btn_key).unwrap_or_else(|| panic!("btn missing"));
    assert_ne!(slot.binding, Slot::NONE_INDEX);
    assert_eq!(session.runtime.kernel().committed_a11y(session.scopes.left, idx as u32).map(|(r, n)| (r, n.to_owned())), Some((SemanticRole::Button, "Replace all in file".to_owned())));

    let mut wb = KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("{e}"));
    wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}"));
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.search_query = r"item_(\d+)".to_owned();
    state.0.shell.search_regex = true;
    state.0.shell.search_case_sensitive = true;
    state.0.shell.w6.search_view.replace.expanded = true;
    state.0.shell.w6.search_view.replace.replacement = "val_$1".to_owned();
    state.0.controller.borrow_mut().start_live_search(SearchQuery::new(r"item_(\d+)").with_case_sensitive(true).with_regex(true)).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    state.0.shell.w6.search_view.dismiss_hit("alpha.rs", 2, 9);
    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceFile(alpha_id), &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
    let expected = "let a = val_10;\nlet b = item_20;\nlet c = val_30;\n";
    assert_eq!(fs::read_to_string(ws.path().join("alpha.rs")).unwrap_or_default(), expected);
    assert_eq!(fs::read_to_string(ws.path().join("beta.rs")).unwrap_or_default(), "let d = item_40;\nlet e = item_50;\n");
    let canon = fs::canonicalize(ws.path().join("alpha.rs")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.controller.borrow().active_doc_text_for_key(&kode_core::services::ResourceKey::File(canon)).unwrap_or_default(), expected);
    assert_eq!(state.0.shell.w6.search_view.visible_hits(state.0.controller.borrow().all_search_hits()).len(), 2);

    let ws2 = TempWorkspace::new("replace-case");
    ws2.write("one.rs", "let x = foo;\nlet y = Foo;\nlet z = FOO;\n");
    ws2.write("two.rs", "let w = foo;\n");
    let mut s2 = ValueState(WorkbenchState::new(Rc::new(RefCell::new(KodeWorkbench::new(ws2.path()).unwrap_or_else(|e| panic!("{e}")))), WindowId::INVALID));
    s2.0.shell.search_query = "foo".to_owned();
    s2.0.shell.w6.search_view.replace.expanded = true;
    s2.0.shell.w6.search_view.replace.preserve_case = true;
    s2.0.shell.w6.search_view.replace.replacement = "bar".to_owned();
    s2.0.controller.borrow_mut().start_live_search(SearchQuery::new("foo").with_case_sensitive(false)).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut s2.0.controller.borrow_mut());
    let one_id = s2.0.paths.borrow_mut().intern("one.rs");
    reduce_workbench(&mut s2, WorkbenchMsg::SearchReplaceFile(one_id), &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(fs::read_to_string(ws2.path().join("one.rs")).unwrap_or_default(), "let x = bar;\nlet y = Bar;\nlet z = BAR;\n");
    assert_eq!(fs::read_to_string(ws2.path().join("two.rs")).unwrap_or_default(), "let w = foo;\n");
}

#[test]
fn sidebar_summary_gap_disabled_replace_and_honest_toasts() {
    let ws = TempWorkspace::new("summary-gap");
    ws.write("alpha.rs", "let s = \"old_val[\";\n");
    let mut platform = MockPlatformHost::new();
    let window = platform.create_window(WindowConfig::new("find-gap", Size::new(Px(1440.0), Px(900.0)))).unwrap_or_else(|e| panic!("{e}"));
    let host = ModalTestHost { window_id: window, viewport: Size::new(Px(1440.0), Px(900.0)), platform: platform.clone() };
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), host, ws.path(), window).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let gap_slot = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().find(|s| s.key == make_key("kode/search").child(62)).unwrap_or_else(|| panic!("gap missing"));
    let ov = session.runtime.kernel().committed_layout_override(session.scopes.left, LocalNodeKey::semantic(gap_slot.key)).unwrap_or_else(|| panic!("override missing"));
    assert!((ov.height_px() - SUMMARY_TOP_GAP_PX).abs() < f32::EPSILON);

    session.dispatch_message(WorkbenchMsg::SearchToggleReplace).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::SearchFocusQuery).unwrap_or_else(|e| panic!("{e}"));
    platform.push_event(PlatformEvent::TextInput { window, text: "old_val[".to_owned(), from_ime: false });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session.dispatch_message(WorkbenchMsg::ToggleSearchRegex).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert!(session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().all(|s| s.key != make_key("kode/search").child(0x1000_0000).child(10)));
    let (rx_err, stale, repl_ok) = { let c = session.controller.borrow(); let (e, s, r) = c.search_validation_state(); (e.is_some(), s, r) };
    assert!(rx_err && !stale && !repl_ok && session.controller.borrow().all_search_hits().is_empty());
    let _ = (Slot::NONE_INDEX, SlotFlags::DISABLED);

    let classify = KodeWorkbench::classify_replace_file_notice;
    assert_eq!(classify(&GlobalReplaceReport { replaced_files: 1, replaced_matches: 2, ..GlobalReplaceReport::default() }, &[]).0, ToastSeverity::Success);
    assert_eq!(classify(&GlobalReplaceReport::default(), &[ReplaceReloadAction::SkippedExternalModified("a.rs".to_owned())]).0, ToastSeverity::Warning);
    assert_eq!(classify(&GlobalReplaceReport::default(), &[ReplaceReloadAction::Failed { path: "a.rs".to_owned(), reason: "disk full".to_owned() }]).0, ToastSeverity::Error);
    assert_eq!(classify(&GlobalReplaceReport::default(), &[]).0, ToastSeverity::Info);

    let ws2 = TempWorkspace::new("replace-toast");
    ws2.write("alpha.rs", "let t_tok = 1;\nlet u_tok = t_tok;\n");
    ws2.write("beta.rs", "let v_tok = 3;\n");
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(KodeWorkbench::new(ws2.path()).unwrap_or_else(|e| panic!("{e}")))), WindowId::INVALID));
    state.0.shell.search_query = "t_tok".to_owned();
    state.0.shell.w6.search_view.replace.expanded = true;
    state.0.shell.w6.search_view.replace.replacement = "t_new".to_owned();
    state.0.controller.borrow_mut().start_live_search(SearchQuery::new("t_tok")).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceFile(alpha_id), &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
    let toasts = state.0.shell.notifications.visible_toasts().0;
    assert!(toasts.len() == 1 && toasts[0].severity == ToastSeverity::Success && toasts[0].source == "Search" && toasts[0].body.contains('2'));

    state.0.shell.search_query = "v_tok".to_owned();
    state.0.shell.w6.search_view.replace.replacement = "v_new".to_owned();
    state.0.controller.borrow_mut().start_live_search(SearchQuery::new("v_tok")).unwrap_or_else(|e| panic!("{e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceAll, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
    reduce_workbench(&mut state, WorkbenchMsg::SearchConfirmReplaceAll, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(fs::read_to_string(ws2.path().join("beta.rs")).unwrap_or_default(), "let v_new = 3;\n");
    assert!(state.0.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Success && t.source == "Search" && t.body.contains('1')));
}

#[test]
fn invalid_regex_banner_localizes_inval_regions_and_negated_masks_filter() {
    let _guard = test_locale_guard();
    let prev = app_locale();
    set_app_locale(LocaleId::EnUs);
    assert_eq!(format_regex_error_banner("invalid regex: unclosed '(' group at column 4"), "Invalid regex: unclosed '(' group at column 4");
    set_app_locale(LocaleId::ZhCn);
    assert_eq!(format_regex_error_banner("invalid regex: unclosed character class '[' at column 1"), "正则表达式无效: unclosed character class '[' at column 1");
    set_app_locale(LocaleId::EnUs);
    for (preset, expected_err) in [(KodeThemeId::KodeDark, Color::from_rgba8_unpremultiplied(0xFA, 0x6E, 0x7B, 0xFF)), (KodeThemeId::KodeLight, Color::from_rgba8_unpremultiplied(0xB4, 0x18, 0x14, 0xFF))] {
        let colors = theme_colors_for_preset(preset);
        assert!(colors.err == expected_err && contrast_ratio(colors.err, colors.card) >= 4.5);
    }

    let ws = TempWorkspace::new("regex-ui");
    ws.write("sample.rs", "pub fn foo() {}\n");
    let mut platform = MockPlatformHost::new();
    let window = platform.create_window(WindowConfig::new("regex-ui", Size::new(Px(1440.0), Px(900.0)))).unwrap_or_else(|e| panic!("{e}"));
    let host = ModalTestHost { window_id: window, viewport: Size::new(Px(1440.0), Px(900.0)), platform: platform.clone() };
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), host, ws.path(), window).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ToggleSearchRegex).unwrap_or_else(|e| panic!("{e}"));
    let (l0, b0) = search_versions(&session);
    session.dispatch_message(WorkbenchMsg::SearchFocusQuery).unwrap_or_else(|e| panic!("{e}"));
    platform.push_event(PlatformEvent::TextInput { window, text: "foo(".to_owned(), from_ime: false });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("{e}"));
    let (l1, b1) = search_versions(&session);
    assert!(l1 > l0 && b1 > b0);

    for theme in [UiTheme::Dark, UiTheme::Light] {
        session.dispatch_message(WorkbenchMsg::SetTheme(theme)).unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
        let err_slot = slots.iter().find(|s| s.key == make_key("kode/search").child(59)).unwrap_or_else(|| panic!("err banner"));
        assert!(slots.iter().all(|s| s.key != make_key("kode/search").child(60)));
        let preset = theme.preset();
        assert_eq!(session.runtime.style_table().get(err_slot.style).unwrap_or_else(|e| panic!("{e}")).paint().foreground().resolve(&palette_for_preset(preset)).unwrap_or(Color::TRANSPARENT), theme_colors_for_preset(preset).err);
    }
    session.dispatch_message(WorkbenchMsg::ToggleSearchRegex).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert!(session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().all(|s| s.key != make_key("kode/search").child(59)));
    set_app_locale(prev);

    let ws_mask = TempWorkspace::new("mask-dir");
    for (p, body) in [("src/app.rs", "needle_tok\n"), ("src/app_test.rs", "needle_tok\n"), ("src/config.toml", "needle_tok\n"), ("generated/gen.rs", "needle_tok\n"), ("README.md", "needle_tok\n"), ("Cargo.lock", "needle_tok\n")] {
        ws_mask.write(p, body);
    }
    let session2 = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))), ws_mask.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::clone(&session2.controller), WindowId::INVALID);
    state.shell.search_query = "needle_tok".to_owned();
    for (mask, expected) in [
        ("*.rs, *.toml", vec!["generated/gen.rs", "src/app.rs", "src/app_test.rs", "src/config.toml"]),
        ("*.rs, !*_test.rs, !generated/**", vec!["src/app.rs"]),
        ("!*.lock, !*.md", vec!["generated/gen.rs", "src/app.rs", "src/app_test.rs", "src/config.toml"]),
    ] {
        state.shell.w6.search_view.filters.include_spec = mask.to_owned();
        restart_search(&mut state);
        wait_search_complete(&mut state.controller.borrow_mut());
        let mut paths: Vec<String> = state.controller.borrow().all_search_hits().iter().map(|h| h.path.clone()).collect();
        paths.sort();
        assert_eq!(paths, expected, "mask {mask}");
    }
}
