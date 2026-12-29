// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 17 regression tests for `zh-CN` Settings completeness, nav/breadcrumb consistency,
//! punctuation parity, 12/12 FTL domain parity, and Font & Indentation control alignment.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::i18n::{DOMAINS, LocaleId, domain_source, parse_ftl};
use kode_core::keymap::{KeymapPresetId, preset_bindings};
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, StyleId, WindowId};
use kpui::style::{AlignItems, Sizing};

use super::keymap_labels::{action_label_key, localized_action_label, localized_action_label_in};
use super::schema::{CATEGORY_KEYS, SettingsPageId};
use crate::workbench_app::chrome::layout::settings_styles::{
    STEPPER_BTN_WIDTH_PX, STEPPER_GAP_PX, STEPPER_INPUT_WIDTH_PX,
};
use crate::workbench_app::chrome::tokens::ui_scale_metrics;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-w17-set-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn slot_style(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> StyleId {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    slots
        .iter()
        .find(|slot| slot.key == key)
        .map_or(StyleId::DEFAULT, |slot| slot.style)
}

fn open_settings_session(dir: &TempDir) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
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

    let sheet_desc = tr_in(LocaleId::ZhCn, "common-settings-sc-sheet-desc");
    assert!(!sheet_desc.contains("-> Keys"));

    let perf_hud = tr_in(LocaleId::ZhCn, "cmd-dev-toggle-perf-hud");
    assert!(!perf_hud.contains("Dev: Toggle Perf HUD"));

    // Every single preset binding across all 3 keymaps must map to an FTL key.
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

    // Extra preset rows must resolve via the localized table without mutating global locale.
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
    let nav_label = tr_in(LocaleId::ZhCn, CATEGORY_KEYS[SettingsPageId::KeymapOverview.category()]);
    let page_label = tr_in(LocaleId::ZhCn, SettingsPageId::KeymapOverview.label_key());
    let tree_label = tr_in(LocaleId::ZhCn, "settings-tree-keymap");
    assert_eq!(nav_label, "快捷键");
    assert_eq!(page_label, "快捷键");
    assert_eq!(tree_label, "快捷键");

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
        let en_cat =
            parse_ftl(en_src).unwrap_or_else(|e| panic!("en-US {domain} parse error: {e}"));
        let zh_cat =
            parse_ftl(zh_src).unwrap_or_else(|e| panic!("zh-CN {domain} parse error: {e}"));
        let en_keys: BTreeSet<&str> = en_cat.keys().collect();
        let zh_keys: BTreeSet<&str> = zh_cat.keys().collect();
        assert_eq!(en_keys, zh_keys, "FTL key mismatch in domain {domain}");
    }
}

#[test]
fn font_size_stepper_is_compact_and_font_family_control_is_right_aligned() {
    let dir = TempDir::new("font-layout");
    let mut session = open_settings_session(&dir);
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

    // Font Size stepper must stay compact (128px total: 28 + 4 + 64 + 4 + 28).
    let expected_total = STEPPER_BTN_WIDTH_PX * 2.0 + STEPPER_INPUT_WIDTH_PX + STEPPER_GAP_PX * 2.0;
    assert_eq!(expected_total, 128.0);
    assert_eq!(
        layout_of(stepper_row.child(1)).width(),
        Sizing::Fixed(Px(STEPPER_BTN_WIDTH_PX))
    );
    assert_eq!(
        layout_of(stepper_row.child(2)).width(),
        Sizing::Fixed(Px(STEPPER_INPUT_WIDTH_PX))
    );
    assert_eq!(
        layout_of(stepper_row.child(3)).width(),
        Sizing::Fixed(Px(STEPPER_BTN_WIDTH_PX))
    );
    assert_eq!(
        layout_of(font_family_trigger).width(),
        Sizing::Fixed(Px(ui_scale_metrics(13).dropdown_width_px))
    );
}

#[test]
fn leaf_keymap_breadcrumb_omits_separator_in_active_locale() {
    let dir = TempDir::new("keymap-bc");
    let mut session = open_settings_session(&dir);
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
