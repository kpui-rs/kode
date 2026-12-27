// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for persisted layout preferences, responsive clamping, and JSONC round-trips.

use super::*;

#[test]
fn defaults_and_sanitization_clamp_invalid_and_extreme_values() {
    let defaults = PersistedLayoutPrefs::default();
    assert_eq!(defaults.left_dock_width_px, DEFAULT_LEFT_DOCK_WIDTH_PX);
    assert_eq!(defaults.right_dock_width_px, DEFAULT_RIGHT_DOCK_WIDTH_PX);
    assert_eq!(
        defaults.bottom_drawer_height_px,
        DEFAULT_BOTTOM_DRAWER_HEIGHT_PX
    );
    assert_eq!(defaults.git_refs_width_px, DEFAULT_GIT_REFS_WIDTH_PX);
    assert_eq!(defaults.git_details_width_px, DEFAULT_GIT_DETAILS_WIDTH_PX);

    let wild = PersistedLayoutPrefs {
        left_dock_width_px: f32::NAN,
        right_dock_width_px: 9999.0,
        bottom_drawer_height_px: -50.0,
        git_refs_width_px: f32::INFINITY,
        git_details_width_px: 40.0,
        ..PersistedLayoutPrefs::default()
    }
    .sanitized();
    assert_eq!(wild.left_dock_width_px, DEFAULT_LEFT_DOCK_WIDTH_PX);
    assert_eq!(wild.right_dock_width_px, MAX_RIGHT_DOCK_WIDTH_PX);
    assert_eq!(wild.bottom_drawer_height_px, MIN_BOTTOM_DRAWER_HEIGHT_PX);
    assert_eq!(wild.git_refs_width_px, DEFAULT_GIT_REFS_WIDTH_PX);
    assert_eq!(wild.git_details_width_px, MIN_GIT_DETAILS_WIDTH_PX);
}

#[test]
fn responsive_clamping_protects_center_editor_without_mutating_persisted_prefs() {
    let prefs = PersistedLayoutPrefs {
        left_dock_width_px: 420.0,
        right_dock_width_px: 380.0,
        bottom_drawer_height_px: 320.0,
        git_refs_width_px: 260.0,
        git_details_width_px: 420.0,
        ..PersistedLayoutPrefs::default()
    };

    let docks = SideDockVisibility {
        left: true,
        right: true,
    };
    let git_panes = GitPaneVisibility {
        refs_visible: true,
        details_visible: true,
    };

    // Standard 1440x900 desktop preserves exact persisted dimensions.
    assert_eq!(prefs.effective_left_width(1440.0, docks), 420.0);
    assert_eq!(prefs.effective_right_width(1440.0, docks), 380.0);
    assert_eq!(prefs.effective_bottom_height(900.0, false), 320.0);
    assert_eq!(prefs.effective_git_refs_width(1440.0, git_panes), 260.0);
    assert_eq!(prefs.effective_git_details_width(1440.0, git_panes), 420.0);

    // Narrow 480x360 viewport clamps effective sizes while leaving persisted prefs intact
    // and preserving at least EDITOR_MIN_H (96px) for the center editor.
    assert_eq!(prefs.effective_left_width(480.0, docks), 0.0);
    assert_eq!(prefs.effective_right_width(480.0, docks), 0.0);
    let inner_h_360 = 360.0 - TOP_BAR - STATUSBAR_HEIGHT_PX - VERTICAL_CHROME_GAPS_PX;
    let eff_b_360 = prefs.effective_bottom_height(360.0, false);
    assert!(inner_h_360 - PANEL_GAP - eff_b_360 >= 96.0 - 0.01);
    assert_eq!(prefs.effective_git_refs_width(480.0, git_panes), 0.0);
    assert_eq!(prefs.effective_git_details_width(480.0, git_panes), 0.0);

    // Tight 860px dual-dock viewport guarantees >= 240px center editor width.
    let eff_l = prefs.effective_left_width(860.0, docks);
    let eff_r = prefs.effective_right_width(860.0, docks);
    let center = 860.0 - 2.0 * STRIPE_W - eff_l - eff_r - 2.0 * DOCK_SPLITTER_GAP_PX;
    assert!(
        center >= MIN_CENTER_EDITOR_WIDTH_PX - 0.01,
        "center width dropped to {center}"
    );

    // Persisted preferences are never mutated by responsive queries.
    assert_eq!(prefs.left_dock_width_px, 420.0);
    assert_eq!(prefs.right_dock_width_px, 380.0);
    assert_eq!(prefs.bottom_drawer_height_px, 320.0);
    assert_eq!(prefs.git_refs_width_px, 260.0);
    assert_eq!(prefs.git_details_width_px, 420.0);
}

#[test]
fn load_from_jsonc_tolerates_missing_malformed_and_out_of_range_fields() {
    let invalid = PersistedLayoutPrefs::load_from_jsonc("{ not valid jsonc");
    assert_eq!(invalid, PersistedLayoutPrefs::default());

    let partial = PersistedLayoutPrefs::load_from_jsonc(
        r#"{
            // preserve comment
            "workbench.layout.leftDockWidth": 999,
            "workbench.layout.rightDockWidth": "wide",
            "workbench.layout.bottomDrawerHeight": 196.4,
            "workbench.layout.gitRefsWidth": 50
        }"#,
    );
    assert_eq!(partial.left_dock_width_px, MAX_LEFT_DOCK_WIDTH_PX);
    assert_eq!(partial.right_dock_width_px, DEFAULT_RIGHT_DOCK_WIDTH_PX);
    assert!((partial.bottom_drawer_height_px - 196.4).abs() < 0.01);
    assert_eq!(partial.git_refs_width_px, MIN_GIT_REFS_WIDTH_PX);
    assert_eq!(partial.git_details_width_px, DEFAULT_GIT_DETAILS_WIDTH_PX);
}

#[test]
fn apply_layout_prefs_jsonc_and_settings_state_preserve_comments() {
    let base = "{\n  // user layout comment\n  \"workbench.theme\": \"dark\"\n}\n";
    let custom = PersistedLayoutPrefs {
        left_dock_width_px: 312.6,
        right_dock_width_px: 290.0,
        bottom_drawer_height_px: 248.0,
        git_refs_width_px: 190.0,
        git_details_width_px: 340.0,
        ..PersistedLayoutPrefs::default()
    };
    let updated = apply_layout_prefs_jsonc(base, &custom)
        .unwrap_or_else(|error| panic!("apply_layout_prefs_jsonc failed: {error}"));
    assert!(updated.contains("// user layout comment"));
    let reloaded = PersistedLayoutPrefs::load_from_jsonc(&updated);
    assert_eq!(reloaded.left_dock_width_px, 313.0);
    assert_eq!(reloaded.right_dock_width_px, 290.0);
    assert_eq!(reloaded.bottom_drawer_height_px, 248.0);
    assert_eq!(reloaded.git_refs_width_px, 190.0);
    assert_eq!(reloaded.git_details_width_px, 340.0);

    let mut settings = SettingsState::default();
    custom
        .save_to_settings_state(&mut settings)
        .unwrap_or_else(|error| panic!("save_to_settings_state failed: {error}"));
    assert_eq!(
        PersistedLayoutPrefs::from_settings_state(&settings),
        reloaded
    );
}
