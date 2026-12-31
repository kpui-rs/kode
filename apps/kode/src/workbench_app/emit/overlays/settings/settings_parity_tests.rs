// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Settings tests covering `zh-CN` localization completeness, 12-domain FTL parity,
//! Font & Indentation layout alignment, live search, keyboard editing, history bounds, and
//! Apply/Cancel/OK lifecycle.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kode_core::i18n::{DOMAINS, LocaleId, domain_source, parse_ftl};
use kode_core::keymap::{KeymapPresetId, preset_bindings};
use kpui::kernel::Slot;
use kpui::prelude::{HeadlessHost, NodeKey, Px, StyleId};
use kpui::style::{AlignItems, Sizing};

use super::keymap_labels::{action_label_key, localized_action_label, localized_action_label_in};
use super::schema::{CATEGORY_KEYS, SettingsNavigation, SettingsPageId, setting_row_matches};
use crate::test_support::{TempWorkspace, key_down, open_session, text_input};
use crate::workbench_app::chrome::layout::settings_styles::{
    STEPPER_BTN_WIDTH_PX, STEPPER_GAP_PX, STEPPER_INPUT_WIDTH_PX,
};
use crate::workbench_app::chrome::tokens::ui_scale_metrics;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;

const MOD_CONTROL: u16 = 2;
const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_A: u32 = 0x41;

fn open_settings_session(
    ws: &TempWorkspace,
    initial_jsonc: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let settings_path = ws.write("settings.jsonc", initial_jsonc);
    let mut session = open_session(ws.path(), UiTheme::Dark);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    (settings_path, session)
}

fn slot_style(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> StyleId {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .find(|slot| slot.key == key)
        .map_or(StyleId::DEFAULT, |slot| slot.style)
}

fn has_slot(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|slot| slot.key == key)
}

fn slot_enabled(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|slot| slot.key == key && slot.binding != Slot::NONE_INDEX)
}

#[test]
fn zh_cn_settings_and_keymap_have_zero_english_leaks() {
    let recent_files = localized_action_label_in(LocaleId::ZhCn, "workbench.recentFiles");
    assert_eq!(recent_files, "最近打开的文件");
    assert!(!recent_files.contains("Workbench: Recent Files"));

    let docks = tr_in(LocaleId::ZhCn, "common-settings-sc-docks");
    assert_eq!(docks, "项目 / Git 面板");
    assert!(!docks.contains("Project / Git"));

    let cfg_engine = tr_in(LocaleId::ZhCn, "common-settings-about-cfg-val");
    assert_eq!(cfg_engine, "5 层 JSONC（保留注释）");
    assert!(!cfg_engine.contains("5-tier JSONC"));

    assert!(!tr_in(LocaleId::ZhCn, "common-settings-sc-sheet-desc").contains("-> Keys"));
    assert!(!tr_in(LocaleId::ZhCn, "cmd-dev-toggle-perf-hud").contains("Dev: Toggle Perf HUD"));

    for preset in [
        KeymapPresetId::IntelliJIdea,
        KeymapPresetId::VsCode,
        KeymapPresetId::Eclipse,
    ] {
        for binding in preset_bindings(preset) {
            assert!(
                action_label_key(&binding.action).is_some(),
                "preset {preset:?} action {:?} missing FTL mapping",
                binding.action
            );
            let label = localized_action_label_in(LocaleId::ZhCn, &binding.action);
            assert!(
                !label.contains("Workbench:") && !label.contains("Editor:"),
                "leaked raw humanized action label for {:?}: {label}",
                binding.action
            );
        }
    }

    let expected = localized_action_label("workbench.recentFiles");
    let extras = super::super::keymap_settings::extra_preset_bindings(
        KeymapPreset::IntelliJIdea,
        &[],
        "",
        true,
    );
    assert!(extras.iter().any(|row| row.label == expected));
    assert!(
        !extras
            .iter()
            .any(|row| row.label.contains("Workbench: Recent Files"))
    );
}

#[test]
fn keymap_nav_and_breadcrumb_match_and_zh_descriptions_drop_trailing_period() {
    assert_eq!(
        tr_in(
            LocaleId::ZhCn,
            CATEGORY_KEYS[SettingsPageId::KeymapOverview.category()]
        ),
        "快捷键"
    );
    assert_eq!(
        tr_in(LocaleId::ZhCn, SettingsPageId::KeymapOverview.label_key()),
        "快捷键"
    );
    assert_eq!(tr_in(LocaleId::ZhCn, "settings-tree-keymap"), "快捷键");

    for key in [
        "settings-appearance-mode-desc",
        "settings-theme-desc",
        "settings-git-hooks-desc",
        "settings-ui-language-desc",
        "settings-ui-zoom-desc",
        "settings-ui-font-size-desc",
        "settings-font-family-desc",
        "settings-keymap-preset-desc",
        "settings-statusbar-desc",
        "settings-formatting-desc",
        "lsp-mgr-enable-desc",
        "fmt-mgr-on-save-desc",
    ] {
        let value = tr_in(LocaleId::ZhCn, key);
        assert!(
            !value.ends_with('。'),
            "zh-CN description {key} should omit trailing period: {value}"
        );
    }
}

#[test]
fn all_twelve_ftl_domains_maintain_exact_en_zh_key_parity() {
    assert_eq!(DOMAINS.len(), 12);
    for domain in DOMAINS {
        let en_src = domain_source(LocaleId::EnUs, domain)
            .unwrap_or_else(|| panic!("missing en-US domain {domain}"));
        let zh_src = domain_source(LocaleId::ZhCn, domain)
            .unwrap_or_else(|| panic!("missing zh-CN domain {domain}"));
        let en_cat = parse_ftl(en_src).unwrap_or_else(|e| panic!("en-US {domain}: {e}"));
        let zh_cat = parse_ftl(zh_src).unwrap_or_else(|e| panic!("zh-CN {domain}: {e}"));
        let en_keys: BTreeSet<&str> = en_cat.keys().collect();
        let zh_keys: BTreeSet<&str> = zh_cat.keys().collect();
        assert_eq!(en_keys, zh_keys, "FTL key mismatch in domain {domain}");
    }
}

#[test]
fn font_size_stepper_is_compact_and_font_family_control_is_right_aligned() {
    let ws = TempWorkspace::new("font-layout");
    let (_, mut session) = open_settings_session(&ws, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::EditorFontTabs as u64,
        ))
        .unwrap_or_else(|e| panic!("select font page: {e}"));

    let body = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3);
    let stepper_wrapper = body.child(12);
    let stepper_row = stepper_wrapper.child(1);
    let font_family_col = body.child(15).child(10);
    let font_family_trigger = font_family_col.child(1);

    let table = session.runtime.style_table();
    let layout_of = |key: NodeKey| {
        table
            .get(slot_style(&session, key))
            .unwrap_or_else(|e| panic!("style lookup for {key:?}: {e}"))
            .layout()
    };

    assert_eq!(layout_of(stepper_wrapper).width(), Sizing::FitContent);
    assert_eq!(layout_of(stepper_wrapper).align_items(), AlignItems::End);
    assert_eq!(layout_of(font_family_col).width(), Sizing::FitContent);
    assert_eq!(layout_of(font_family_col).align_items(), AlignItems::End);
    assert_eq!(layout_of(stepper_row).width(), Sizing::FitContent);

    let expected_total = STEPPER_BTN_WIDTH_PX * 2.0 + STEPPER_INPUT_WIDTH_PX + STEPPER_GAP_PX * 2.0;
    assert_eq!(expected_total, 128.0);
    assert_eq!(layout_of(stepper_row.child(1)).width(), Sizing::Fixed(Px(STEPPER_BTN_WIDTH_PX)));
    assert_eq!(layout_of(stepper_row.child(2)).width(), Sizing::Fixed(Px(STEPPER_INPUT_WIDTH_PX)));
    assert_eq!(layout_of(stepper_row.child(3)).width(), Sizing::Fixed(Px(STEPPER_BTN_WIDTH_PX)));
    assert_eq!(layout_of(font_family_trigger).width(), Sizing::Fixed(Px(ui_scale_metrics(13).dropdown_width_px)));
}

#[test]
fn leaf_keymap_breadcrumb_omits_separator_in_active_locale() {
    let _locale_guard = crate::workbench_app::i18n::test_locale_guard();
    let ws = TempWorkspace::new("keymap-bc");
    let (_, mut session) = open_settings_session(&ws, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64,
        ))
        .unwrap_or_else(|e| panic!("select keymap page: {e}"));
    let breadcrumb_left = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(1)
        .child(1);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        !slots.iter().any(|s| s.key == breadcrumb_left.child(2)),
        "leaf Keymap breadcrumb must not render '>' separator"
    );
    let page_title = slots
        .iter()
        .find(|s| s.key == breadcrumb_left.child(3))
        .and_then(|s| {
            session
                .runtime
                .kernel()
                .committed_text(session.scopes.overlay, s)
        });
    assert_eq!(page_title, Some(tr("settings-page-keymap").as_str()));
}

#[test]
fn search_filters_sidebar_categories_and_right_pane_rows_with_empty_state() {
    let key_query = "EDITOR.WORDWRAP";
    assert!(SettingsPageId::EditorGeneral.matches(key_query));
    assert!(!SettingsPageId::AppearanceGeneral.matches(key_query));
    assert!(!SettingsPageId::ToolsTerminal.matches(key_query));

    assert!(setting_row_matches(
        key_query,
        &tr("common-settings-wrap-title"),
        &tr("common-settings-wrap-desc"),
        "editor.wordWrap",
    ));
    assert!(!setting_row_matches(
        key_query,
        &tr("common-settings-autosave-title"),
        &tr("common-settings-autosave-desc"),
        "files.autoSave",
    ));
    assert!(!setting_row_matches(
        key_query,
        &tr("common-settings-linenum-title"),
        &tr("common-settings-linenum-desc"),
        "editor.lineNumbers",
    ));

    assert!(SettingsPageId::AppearanceGeneral.matches("WORKBENCH.UISCALE"));
    assert!(SettingsPageId::VersionControlGit.matches("git.allowrepositoryhooks"));
    assert!(SettingsPageId::ToolsTerminal.matches("TERMINAL.SHELL"));

    let missing = "zzz_no_such_setting_xyz";
    assert!(SettingsPageId::ALL.into_iter().all(|p| !p.matches(missing)));

    let ws = TempWorkspace::new("search-empty");
    let (_, session) = open_settings_session(&ws, "{}\n");
    let search_box = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(1)
        .child(100);
    assert!(has_slot(&session, search_box));
    assert!(!has_slot(&session, search_box.child(3)));
}

#[test]
fn search_supports_ctrl_a_replace_backspace_and_two_step_escape() {
    let ws = TempWorkspace::new("search-keys");
    let (_, session) = open_settings_session(&ws, "{\n  \"editor.wordWrap\": false\n}\n");
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .clone();
    state.shell.settings.search_focused = true;

    assert!(handle_platform_event(&mut state, &text_input("wrap")));
    assert_eq!(state.shell.settings.search_query, "wrap");

    assert!(handle_platform_event(&mut state, &key_down(VK_A, MOD_CONTROL)));
    assert!(state.shell.settings.search_select_all);
    assert!(handle_platform_event(&mut state, &text_input("a")));
    assert_eq!(state.shell.settings.search_query, "wrap");
    assert!(handle_platform_event(&mut state, &text_input("font")));
    assert_eq!(state.shell.settings.search_query, "font");
    assert!(!state.shell.settings.search_select_all);

    assert!(handle_platform_event(&mut state, &key_down(VK_A, MOD_CONTROL)));
    assert!(handle_platform_event(&mut state, &key_down(VK_BACK, 0)));
    assert!(state.shell.settings.search_query.is_empty());

    assert!(handle_platform_event(&mut state, &text_input("theme")));
    let session_draft = state
        .shell
        .settings
        .draft_session
        .as_mut()
        .unwrap_or_else(|| panic!("draft"));
    session_draft
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(state.shell.settings_open);
    assert!(state.shell.settings.search_query.is_empty());
    assert!(state.shell.settings.settings_view().word_wrap);

    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.settings_open);
    assert!(!state.shell.settings.word_wrap);
}

#[test]
fn history_stack_deduplicates_truncates_bounds_and_disables_arrows() {
    let mut nav = SettingsNavigation::default();
    nav.select(SettingsPageId::AppearanceGeneral);
    assert_eq!(nav.history.len(), 1);
    nav.select(SettingsPageId::EditorGeneral);
    nav.select(SettingsPageId::EditorGeneral);
    assert_eq!(nav.history.len(), 2);

    for i in 0..(SettingsNavigation::MAX_HISTORY + 12) {
        let page = if i % 2 == 0 {
            SettingsPageId::ToolsTerminal
        } else {
            SettingsPageId::VersionControlGit
        };
        nav.select(page);
    }
    assert_eq!(nav.history.len(), SettingsNavigation::MAX_HISTORY);
    assert_eq!(nav.cursor, SettingsNavigation::MAX_HISTORY - 1);

    let ws = TempWorkspace::new("history-btns");
    let (_, mut session) = open_settings_session(&ws, "{}\n");
    let hdr_btns = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(1)
        .child(2);
    let back_btn = hdr_btns.child(1);
    let fwd_btn = hdr_btns.child(2);
    assert!(!slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::EditorGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("select: {e}"));
    assert!(slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::BACK))
        .unwrap_or_else(|e| panic!("back: {e}"));
    assert!(!slot_enabled(&session, back_btn));
    assert!(slot_enabled(&session, fwd_btn));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::ToolsTerminal as u64,
        ))
        .unwrap_or_else(|e| panic!("select terminal: {e}"));
    assert!(slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));
}

fn assert_cancel_reverts(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    path: &Path,
    apply_btn: NodeKey,
    baseline_theme: UiTheme,
) {
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetThemePreset(6).encode(),
        ))
        .unwrap_or_else(|e| panic!("theme preview: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("toggle wrap: {e}"));
    assert!(slot_enabled(session, apply_btn));
    assert_ne!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .theme,
        baseline_theme
    );

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel: {e}"));
    let st = &session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0;
    assert!(!st.shell.settings_open);
    assert_eq!(st.shell.theme, baseline_theme);
    assert!(!st.shell.settings.word_wrap);
    assert!(fs::read_to_string(path).is_ok_and(|s| s.contains("\"editor.wordWrap\": false")));
}

#[test]
fn ok_apply_cancel_manage_dirty_disk_persistence_and_live_restore() {
    let ws = TempWorkspace::new("footer-lifecycle");
    let (path, mut session) = open_settings_session(&ws, "{\n  \"editor.wordWrap\": false\n}\n");
    let apply_btn = NodeKey::from_str("kode/settings/card").child(3).child(5);
    assert!(!slot_enabled(&session, apply_btn));

    let baseline_theme = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .theme;
    assert_cancel_reverts(&mut session, &path, apply_btn, baseline_theme);

    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("reopen: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("wrap: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("apply: {e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .settings_open
    );
    assert!(!slot_enabled(&session, apply_btn));
    assert!(SettingsState::load_from_file(&path).is_ok_and(|s| s.word_wrap));

    session
        .dispatch_message(WorkbenchMsg::SettingsToggleLineNumbers)
        .unwrap_or_else(|e| panic!("line numbers: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::OK))
        .unwrap_or_else(|e| panic!("ok: {e}"));
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .settings_open
    );
    assert!(SettingsState::load_from_file(&path).is_ok_and(|s| !s.line_numbers));
}
