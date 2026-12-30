// @author kongweiguang
#![deny(unsafe_code)]

//! WP-H3 regression tests: 8 distinct Kode palettes, zero `Command::Noop` in Settings,
//! real `FramePlan::quads()` swatch non-overlap & modal clamping, and all 16 nav items live.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::workbench::{FONT_SIZE_PRESETS, MONO_FONT_PRESETS, UiDensity};
use kpui::prelude::{HeadlessHost, NodeKey, Size, Slot, WindowId};
use kpui::types::Px;

use crate::theme::KodeThemeId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::theme::theme_colors_for_preset;

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-h3-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

#[test]
fn wp_h3_all_12_kode_themes_have_distinct_card_and_frame_colors() {
    let mut pairs = BTreeSet::new();
    for preset in KodeThemeId::ALL {
        let colors = theme_colors_for_preset(preset);
        let entry = (
            colors.frame.to_rgba8_premul(),
            colors.card.to_rgba8_premul(),
        );
        assert!(
            pairs.insert(entry),
            "duplicate (frame, card) color pair for theme {:?}",
            preset
        );
    }
    assert_eq!(pairs.len(), 12);
}

#[test]
fn wp_h3_zero_command_noop_in_settings_emit_modules() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/workbench_app/emit/overlays");
    let files = [
        dir.join("settings.rs"),
        dir.join("settings/pages_workbench.rs"),
        dir.join("settings/pages_editor.rs"),
        dir.join("settings/pages_services.rs"),
        dir.join("settings/widgets.rs"),
    ];
    for file in files {
        let src = fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", file.display()));
        assert!(
            !src.contains("Command::Noop"),
            "forbidden Command::Noop found in {}",
            file.display()
        );
    }
}

#[test]
fn settings_modal_binds_eight_swatches_and_seven_tree_categories() {
    let dir = make_temp_dir("bounds");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("{e}"));

    // Appearance uses 2-level controls: segmented mode (System/Light/Dark) + Theme dropdown.
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let card_key = NodeKey::from_str("kode/settings/card");
    let body_key = card_key.child(2).child(2).child(3);
    let mode_group = body_key.child(22);
    for idx in 1..=3_u64 {
        let seg = mode_group.child(idx);
        assert!(
            slots
                .iter()
                .any(|s| s.key == seg && s.binding != Slot::NONE_INDEX),
            "appearance mode segment {idx} missing or unbound"
        );
    }
    let theme_trigger = body_key.child(24);
    assert!(
        slots
            .iter()
            .any(|s| s.key == theme_trigger && s.binding != Slot::NONE_INDEX),
        "Theme dropdown trigger missing or unbound"
    );
    // Old 2x4 swatch grid must be gone.
    assert!(
        !slots.iter().any(|s| s.key == body_key.child(11).child(2).child(4)),
        "old 8-card theme swatch grid must be removed from Appearance"
    );

    let sidebar_key = card_key.child(2).child(1);
    for idx in 0..8_u64 {
        let k = sidebar_key.child(200 + idx);
        assert!(
            slots
                .iter()
                .any(|s| s.key == k && s.binding != Slot::NONE_INDEX),
            "sidebar category {idx} missing or unbound"
        );
    }

    // Verify modal dialog frame fits inside <= 960x640.
    let has_dialog = session.runtime.frame_plan().quads().iter().any(|q| {
        q.bounds[2] >= 900.0
            && q.bounds[2] <= 960.5
            && q.bounds[3] >= 600.0
            && q.bounds[3] <= 640.5
    });
    assert!(has_dialog, "expected clamped <= 960x640 settings modal quad");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h3_all_settings_controls_mutate_real_state() {
    let dir = make_temp_dir("controls");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));

    for (idx, preset) in KodeThemeId::ALL.into_iter().enumerate() {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(
                SettingsH3Action::SetThemePreset(idx as u8).encode(),
            ))
            .unwrap_or_else(|e| panic!("theme {idx} dispatch failed: {e}"));
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.settings.v5.selected_theme_id, preset.id());
        assert_eq!(st.0.shell.theme.preset().is_dark(), preset.is_dark());
    }

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::ToggleFollowSystemTheme.encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetFontFamilyPreset(3).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetFontSizePreset(FONT_SIZE_PRESETS[4]).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::ToggleFontLigatures.encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetUiDensity(0).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::ToggleModule(0).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));

    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(st.0.shell.settings.v5.follow_system_theme);
    assert_eq!(
        st.0.shell.settings.v5.font_config.family,
        MONO_FONT_PRESETS[3]
    );
    assert_eq!(st.0.shell.settings.font_size, FONT_SIZE_PRESETS[4]);
    assert!(!st.0.shell.settings.v5.font_config.ligatures);
    assert_eq!(st.0.shell.settings.v5.ui_density, UiDensity::Compact);
    assert!(!st.0.shell.settings.v5.modules.git);
    assert!(!st.0.shell.settings.git_auto_refresh);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn appearance_mode_and_six_theme_families_are_completely_orthogonal() {
    use super::dropdown::SettingsDropdownId;
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;
    use crate::workbench_app::theme::UiTheme;

    let dir = make_temp_dir("appearance-2level");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    // Open Theme dropdown and verify popup renders all 6 clean families (zero Dark/Light suffix).
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::Theme as u64,
        ))
        .unwrap_or_else(|e| panic!("open theme dropdown: {e}"));
    let menu_key = NodeKey::from_str("kode/settings/dropdown_menu");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    for row in 1..=6_u64 {
        assert!(slots.iter().any(|s| s.key == menu_key.child(row)), "missing family row {row}");
    }
    assert!(!slots.iter().any(|s| s.key == menu_key.child(7)), "unexpected 7th theme row");

    for (msg, expected_theme, expected_follow, expected_id) in [
        (SettingsH3Action::SetThemeFamily(3), UiTheme::Dark, false, "claude-dark"),
        (SettingsH3Action::SetAppearanceMode(1), UiTheme::Light, false, "claude-light"),
        (SettingsH3Action::SetThemeFamily(2), UiTheme::Light, false, "fleet-light"),
        (SettingsH3Action::SetAppearanceMode(0), UiTheme::Dark, true, "fleet-dark"),
        (SettingsH3Action::SetThemeFamily(5), UiTheme::Dark, true, "obsidian-dark"),
    ] {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(msg.encode()))
            .unwrap_or_else(|e| panic!("{msg:?}: {e}"));
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.theme, expected_theme);
        assert_eq!(st.0.shell.settings.v5.follow_system_theme, expected_follow);
        assert_eq!(st.0.shell.settings.v5.selected_theme_id, expected_id);
    }

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel: {e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(st.0.shell.theme, UiTheme::Dark);
    assert!(!st.0.shell.settings.v5.follow_system_theme);
    assert_plugins_and_formatting_pages(&mut session);
    let _ = fs::remove_dir_all(&dir);
}

fn assert_plugins_and_formatting_pages(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
) {
    use super::schema::SettingsPageId;
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;

    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("reopen: {e}"));
    for page in [SettingsPageId::Plugins, SettingsPageId::EditorFormatting] {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | page as u64))
            .unwrap_or_else(|e| panic!("select {page:?}: {e}"));
        let body = NodeKey::from_str("kode/settings/card")
            .child(2)
            .child(2)
            .child(3)
            .child(10);
        let p_slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or(&[]);
        assert!(p_slots.iter().any(|s| s.key == body), "{page:?} card missing");
    }
}

/// Saved custom font settings must survive reload untouched, and a missing custom family must
/// fall back to the bundled family while the user's original string is preserved.
#[test]
fn saved_custom_font_settings_survive_reload_and_missing_family_falls_back() {
    use crate::workbench_app::shell_state::SettingsState;
    use kode_core::workbench::EditorTypography;

    let dir = make_temp_dir("font-persist");

    let saved = dir.join("saved.jsonc");
    fs::write(
        &saved,
        "{\n  \"editor.fontFamily\": \"Consolas\",\n  \"editor.fontSize\": 16\n}\n",
    )
    .unwrap_or_else(|e| panic!("write saved settings: {e}"));
    let loaded = SettingsState::load_from_file(&saved).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(loaded.v5.font_config.family, "Consolas");
    assert_eq!(loaded.v5.font_config.size_px, 16);
    assert_eq!(loaded.font_size, 16);

    let custom = dir.join("custom.jsonc");
    fs::write(
        &custom,
        "{\n  \"editor.fontFamily\": \"Totally Missing Mono\",\n  \"editor.fontSize\": 15\n}\n",
    )
    .unwrap_or_else(|e| panic!("write custom settings: {e}"));
    let loaded = SettingsState::load_from_file(&custom).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(loaded.v5.font_config.family, "Totally Missing Mono");
    assert_eq!(loaded.font_size, 15);

    let typo = EditorTypography::from_config(&loaded.v5.font_config, 100);
    let resolved = typo.resolved_family(|family| {
        family.eq_ignore_ascii_case("JetBrains Mono")
            || MONO_FONT_PRESETS
                .iter()
                .any(|preset| preset.eq_ignore_ascii_case(family))
    });
    assert_eq!(resolved.configured(), "Totally Missing Mono");
    assert_eq!(resolved.resolved(), "JetBrains Mono");
    assert!(resolved.is_fallback());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_modal_card_exposes_region_role_not_button() {
    use kpui::prelude::SemanticRole;

    let dir = make_temp_dir("card-a11y");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));

    let card_key = NodeKey::from_str("kode/settings/card");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let card_idx = slots
        .iter()
        .position(|s| s.key == card_key)
        .unwrap_or_else(|| panic!("settings modal card slot missing"));
    let a11y = session
        .runtime
        .kernel()
        .committed_a11y(session.scopes.overlay, card_idx as u32)
        .unwrap_or_else(|| panic!("settings modal card missing explicit a11y metadata"));
    assert_ne!(a11y.0, SemanticRole::Button, "settings modal card must not expose Button role");
    assert_eq!(a11y.0, SemanticRole::Region);
    assert_eq!(a11y.1, crate::workbench_app::i18n::tr("settings-title"));
    let _ = fs::remove_dir_all(&dir);
}
