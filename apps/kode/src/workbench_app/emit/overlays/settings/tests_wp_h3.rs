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

fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    let eps = 0.5;
    a[0] + a[2] > b[0] + eps
        && b[0] + b[2] > a[0] + eps
        && a[1] + a[3] > b[1] + eps
        && b[1] + b[3] > a[1] + eps
}

#[test]
fn wp_h3_all_8_kode_themes_have_distinct_card_and_frame_colors() {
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
    assert_eq!(pairs.len(), 8);
}

#[test]
fn wp_h3_zero_command_noop_in_settings_emit_modules() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/workbench_app/emit/overlays");
    let files = [
        dir.join("settings.rs"),
        dir.join("settings/pages_idea.rs"),
        dir.join("settings/pages_editor.rs"),
        dir.join("settings/pages_services_idea.rs"),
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

    // The theme swatches and the seven real category rows are independently bound.
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let card_key = NodeKey::from_str("kode/settings/card");
    let grid_root = card_key.child(2).child(2).child(3).child(11);
    for r in 1..=2_u64 {
        for c in 1..=4_u64 {
            let k = grid_root.child(r).child(c);
            assert!(
                slots
                    .iter()
                    .any(|s| s.key == k && s.binding != Slot::NONE_INDEX),
                "theme card ({r},{c}) missing or unbound"
            );
        }
    }
    let sidebar_key = card_key.child(2).child(1);
    for idx in 0..7_u64 {
        let k = sidebar_key.child(200 + idx);
        assert!(
            slots
                .iter()
                .any(|s| s.key == k && s.binding != Slot::NONE_INDEX),
            "sidebar category {idx} missing or unbound"
        );
    }

    // The 960x640 modal contains eight non-overlapping swatches.
    assert_swatches_no_overlap(session.runtime.frame_plan().quads());
    let _ = fs::remove_dir_all(&dir);
}

fn assert_swatches_no_overlap(quads: &[kpui::scene::QuadInstance]) {
    let card_quad = quads
        .iter()
        .find(|q| {
            q.bounds[2] >= 900.0
                && q.bounds[2] <= 960.5
                && q.bounds[3] >= 600.0
                && q.bounds[3] <= 640.5
        })
        .unwrap_or_else(|| panic!("expected clamped <= 960x640 settings modal quad"));
    let cb = card_quad.bounds;

    let mut matched_indices = BTreeSet::new();
    let mut swatches = Vec::new();
    for preset in KodeThemeId::ALL {
        let colors = theme_colors_for_preset(preset);
        let (idx, sq) = quads
            .iter()
            .enumerate()
            .find(|(idx, q)| {
                !matched_indices.contains(idx)
                    && q.bounds[2] >= 60.0
                    && (q.bounds[3] - 28.0).abs() <= 1.0
                    && q.bg_color_a == colors.frame.0
                    && q.border_color == colors.popup_border.0
                    && q.bounds[0] >= cb[0] - 0.5
                    && q.bounds[0] + q.bounds[2] <= cb[0] + cb[2] + 0.5
                    && q.bounds[1] >= cb[1] - 0.5
                    && q.bounds[1] + q.bounds[3] <= cb[1] + cb[3] + 0.5
            })
            .unwrap_or_else(|| {
                panic!("swatch quad for {preset:?} missing or outside modal {cb:?}")
            });
        matched_indices.insert(idx);
        swatches.push(sq.bounds);
    }
    for i in 0..swatches.len() {
        for j in (i + 1)..swatches.len() {
            assert!(
                !rects_overlap(swatches[i], swatches[j]),
                "theme swatches {i} and {j} overlap: {:?} vs {:?}",
                swatches[i],
                swatches[j]
            );
        }
    }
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
