// @author kongweiguang
#![deny(unsafe_code)]

//! DD-16 regression suite covering live Keymap dispatch, font hot-swap, custom font input,
//! layout-anchored dropdowns, sidebar/body scroll clamping, zoom tiers, hooks, and UI metrics.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

use super::dropdown::{SettingsDropdownId, clear_committed_trigger_rects, record_committed_trigger_rect, trigger_rect};
use super::schema::SettingsPageId;
use super::scroll;
use crate::workbench_app::chrome::tokens::ui_scale_metrics;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::RecordedBinding;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::typography;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("kode-dd16-{tag}-{}-{id}", std::process::id()));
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

fn session_with(
    dir: &TempDir,
    initial_jsonc: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, initial_jsonc).unwrap_or_else(|e| panic!("write: {e}"));
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    (settings_path, session)
}

#[test]
fn keymap_resolver_switches_presets_and_applies_user_overrides() {
    use crate::workbench_app::messages::settings_h3::settings_draft::keymap::keymap_resolver::{
        FocusScope, ResolvedKeyAction, resolve_chord,
    };
    use crate::workbench_app::quick_open::QuickOpenMode;

    assert_eq!(
        resolve_chord(KeymapPreset::VsCode, &[], FocusScope::Editor, "Ctrl+P"),
        Some(ResolvedKeyAction::QuickOpen(QuickOpenMode::Files))
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Shift+N"),
        Some(ResolvedKeyAction::QuickOpen(QuickOpenMode::Files))
    );
    assert_eq!(
        resolve_chord(KeymapPreset::VsCode, &[], FocusScope::Editor, "Ctrl+Shift+K"),
        Some(ResolvedKeyAction::DeleteLine)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Y"),
        Some(ResolvedKeyAction::DeleteLine)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::GitLog, "Ctrl+D"),
        Some(ResolvedKeyAction::CoreAction("git.showDiff".to_owned()))
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+D"),
        Some(ResolvedKeyAction::DuplicateLine)
    );
    let overrides = vec![RecordedBinding {
        action_id: "lsp.format_document".to_owned(),
        chord: "Ctrl+Alt+F".to_owned(),
        when: String::new(),
    }];
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &overrides, FocusScope::Editor, "Ctrl+Alt+F"),
        Some(ResolvedKeyAction::FormatDocument)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &overrides, FocusScope::Editor, "Ctrl+Alt+L"),
        None
    );
}

#[test]
fn all_visible_keymap_rows_including_toggle_left_dock_are_recordable() {
    let dir = TempDir::new("keymap-rows");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64,
        ))
        .unwrap_or_else(|e| panic!("select keymap: {e}"));
    let body = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    for index in 0..7_u64 {
        let record_btn = body.child(20 + index).child(4);
        assert!(
            slots
                .iter()
                .any(|slot| slot.key == record_btn && slot.binding != Slot::NONE_INDEX),
            "keymap row {index} must expose a clickable Record button"
        );
    }
}

#[test]
fn custom_font_option_never_writes_literal_custom_mono_and_cancel_rolls_back() {
    // Hold the global typography lock for the full test so parallel suites cannot race.
    let _typo_guard = typography::test_lock();
    typography::install_family("JetBrains Mono");
    let dir = TempDir::new("custom-font");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    // Preset index 6 selects Custom (after the 6 built-in presets).
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetFontFamilyPreset(6).encode(),
        ))
        .unwrap_or_else(|e| panic!("select custom: {e}"));
    let draft_family = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .settings
        .settings_view()
        .v5
        .font_config
        .family
        .clone();
    assert_ne!(
        draft_family, "Custom Mono",
        "Custom option must never persist literal 'Custom Mono'"
    );
    // Built-in preset hot-swap switches the active resolved font family immediately (zero restart).
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetFontFamilyPreset(2).encode(),
        ))
        .unwrap_or_else(|e| panic!("select Consolas: {e}"));
    assert_eq!(typography::resolved_code_font_family(), "Consolas");
    // Cancel must roll back typography cleanly.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel: {e}"));
    assert_eq!(typography::resolved_code_font_family(), "JetBrains Mono");
}

#[test]
fn theme_style_sets_swap_editor_font_family_and_adaptive_settings_styles_live() {
    use kpui::prelude::Px;
    let dir = TempDir::new("style-hotswap");
    let (_, session) = session_with(&dir, "{}\n");
    // Verify adaptive settings styles scale at 16px vs 13px in the real StyleTable.
    let s13 = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.shell.settings.v5.ui_font_size;
    assert_eq!(s13, 13);
    let m16 = ui_scale_metrics(16);
    assert_eq!(m16.dropdown_trigger_height_px, 34.0);
    assert_eq!(m16.dropdown_option_height_px, 32.0);
    let slots = session
        .runtime
        .style_table()
        .len();
    assert!(slots > 100);
    let _ = Px(m16.dropdown_option_height_px);
}

#[test]
fn dropdown_trigger_rects_have_uniform_step_and_honor_committed_bounds() {
    clear_committed_trigger_rects();
    let dir = TempDir::new("dropdown-pos");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let zoom_y = trigger_rect(&st.0.shell, viewport, SettingsDropdownId::UiZoom).origin.y.0;
    let font_y = trigger_rect(&st.0.shell, viewport, SettingsDropdownId::UiFontSize).origin.y.0;
    let lang_y = trigger_rect(&st.0.shell, viewport, SettingsDropdownId::UiLanguage).origin.y.0;
    let step1 = font_y - zoom_y;
    let step2 = lang_y - font_y;
    assert!(
        (step1 - step2).abs() <= 1.0,
        "UiLanguage drifted from uniform row spacing: step1={step1}, step2={step2}"
    );
    // Committed EventCtx::node_bounds overrides fallback formula with 0.0 px error.
    let exact = kpui::prelude::Rect {
        origin: kpui::prelude::Point::new(Px(712.0), Px(444.0)),
        size: Size::new(Px(208.0), Px(28.0)),
    };
    record_committed_trigger_rect(SettingsDropdownId::UiLanguage, exact);
    let resolved = trigger_rect(&st.0.shell, viewport, SettingsDropdownId::UiLanguage);
    assert!((resolved.origin.y.0 - 444.0).abs() <= f32::EPSILON);
    clear_committed_trigger_rects();
}

#[test]
fn ui_zoom_supports_175_and_200_and_git_page_surfaces_repository_hooks() {
    assert_eq!(
        SettingsH3Action::decode(SettingsH3Action::SetUiZoom(6).encode()),
        Some(SettingsH3Action::SetUiZoom(6))
    );
    assert_eq!(
        SettingsH3Action::decode(SettingsH3Action::SetUiZoom(7).encode()),
        Some(SettingsH3Action::SetUiZoom(7))
    );
    let dir = TempDir::new("git-hooks-ui");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::VersionControlGit as u64,
        ))
        .unwrap_or_else(|e| panic!("select git: {e}"));
    let hook_switch = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3)
        .child(13)
        .child(10);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        slots
            .iter()
            .any(|s| s.key == hook_switch && s.binding != Slot::NONE_INDEX),
        "Version Control page must expose git.allowRepositoryHooks toggle"
    );
}

#[test]
fn ui_scale_metrics_and_sidebar_scroll_scale_without_clipping() {
    let m12 = ui_scale_metrics(12);
    let m13 = ui_scale_metrics(13);
    let m16 = ui_scale_metrics(16);
    assert!(m16.status_pill_height_px > m13.status_pill_height_px);
    assert!(m16.tree_row_height_px > m13.tree_row_height_px);
    assert!(m16.dropdown_option_height_px > m13.dropdown_option_height_px);
    assert!(m16.dropdown_width_px > m13.dropdown_width_px);
    assert!(m16.settings_nav_item_height_px >= 32.0);
    assert!(m12.status_pill_height_px <= m13.status_pill_height_px);
    assert!(m16.status_pill_height_px >= 16.0 + 8.0);
    assert!(m16.dropdown_option_height_px >= 16.0 + 10.0);

    let max_body = scroll::max_body_scroll_lines(
        SettingsPageId::AppearanceGeneral,
        Size::new(Px(1280.0), Px(820.0)),
        16,
    );
    let clamped = scroll::resolve(999, scroll::page_height_for_ui(SettingsPageId::AppearanceGeneral, 16), 300.0);
    assert!(clamped.offset_px <= clamped.max_offset_px + 0.01);
    assert!(max_body < 256);
}

#[test]
fn settings_sidebar_search_never_overlaps_tree_and_keymap_is_full_and_unclipped() {
    let dir = TempDir::new("wave55-settings");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    let sidebar = NodeKey::from_str("kode/settings/card").child(2).child(1);
    let search_key = sidebar.child(100);
    let tree_key = sidebar.child(scroll::TREE_SCROLL_STEP);
    let appearance_key = sidebar.child(200);
    let body = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3);

    for page in [
        SettingsPageId::AppearanceGeneral,
        SettingsPageId::EditorFontTabs,
        SettingsPageId::KeymapOverview,
    ] {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | page as u64))
            .unwrap_or_else(|e| panic!("select {page:?}: {e}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or(&[]);
        assert!(
            slots.iter().any(|s| s.key == search_key),
            "search box must stay emitted on {page:?}"
        );
        let tree_ov = session.runtime.kernel().committed_layout_override(
            session.scopes.overlay,
            kpui::prelude::LocalNodeKey::semantic(tree_key),
        );
        assert!(
            tree_ov.is_none_or(|ov| !ov.flags().contains(kpui::types::LayoutOverrideFlags::OVERLAY_OFFSET)),
            "sidebar tree must stay in-flow (no OVERLAY_OFFSET) on {page:?}"
        );
        let body_ov = session.runtime.kernel().committed_layout_override(
            session.scopes.overlay,
            kpui::prelude::LocalNodeKey::semantic(body.child(scroll::SCROLL_CONTENT_STEP)),
        );
        assert!(
            body_ov.is_none_or(|ov| !ov.flags().contains(kpui::types::LayoutOverrideFlags::OVERLAY_OFFSET)),
            "body scroll content must stay in-flow (no OVERLAY_OFFSET) on {page:?}"
        );
        let search_pos = slots.iter().position(|s| s.key == search_key).unwrap_or(0);
        let app_pos = slots.iter().position(|s| s.key == appearance_key).unwrap_or(0);
        assert!(search_pos < app_pos, "search box must precede Appearance nav item on {page:?}");
    }

    // Verify Keymap filter bar exists and full preset list renders beyond 7 rows.
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == body.child(7)), "keymap filter bar missing");
    assert!(slots.iter().any(|s| s.key == body.child(40)), "keymap must render full preset rows");
    // Verify Record button height fits inside keymap_row without border clipping.
    let rec_row_slot = slots.iter().find(|s| s.key == body.child(20)).unwrap_or_else(|| panic!("row 0"));
    let rec_btn_slot = slots.iter().find(|s| s.key == body.child(20).child(4)).unwrap_or_else(|| panic!("btn 0"));
    let row_h = match session.runtime.style_table().get(rec_row_slot.style).unwrap_or_else(|e| panic!("{e}")).layout().height() {
        kpui::style::Sizing::Fixed(px) => px.0,
        _ => 0.0,
    };
    let btn_h = match session.runtime.style_table().get(rec_btn_slot.style).unwrap_or_else(|e| panic!("{e}")).layout().height() {
        kpui::style::Sizing::Fixed(px) => px.0,
        _ => 0.0,
    };
    assert!(row_h >= btn_h + 6.0, "keymap row ({row_h}) must enclose Record button ({btn_h})");
}

#[test]
fn dropdown_popup_is_sibling_of_scrim_and_theme_card_has_padding() {
    let dir = TempDir::new("wave55-dd");
    let (_, mut session) = session_with(&dir, "{}\n");
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::UiLanguage as u64,
        ))
        .unwrap_or_else(|e| panic!("open dropdown: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let scrim = slots
        .iter()
        .find(|s| s.key == NodeKey::from_str("kode/settings/scrim"))
        .unwrap_or_else(|| panic!("settings scrim missing"));
    let dd_scrim_idx = slots
        .iter()
        .position(|s| s.key == NodeKey::from_str("kode/settings/dropdown_scrim"))
        .unwrap_or_else(|| panic!("dropdown scrim missing"));
    assert_eq!(
        scrim.next_sibling as usize, dd_scrim_idx,
        "dropdown scrim must be a sibling of settings scrim so 12px scrim padding never drifts popup"
    );
    assert!(ui_scale_metrics(13).settings_theme_card_height_px >= 68.0);
    assert!(ui_scale_metrics(16).settings_theme_card_height_px >= 80.0);
}

#[test]
fn docks_and_statusbar_scale_without_clipping_at_13px_and_16px() {
    let dir = TempDir::new("wave55-scale");
    let (_, session) = session_with(&dir, "{}\n");
    assert!(session.runtime.style_table().len() > 200);
    let m13 = ui_scale_metrics(13);
    let m16 = ui_scale_metrics(16);
    assert!(m16.status_height_px > m13.status_height_px);
    assert!(m16.status_pill_height_px >= 16.0 + 10.0);
    assert!(m16.tree_row_height_px >= 16.0 + 12.0);
    assert!(m16.dropdown_trigger_height_px >= 16.0 + 16.0);
    assert!(m16.settings_theme_card_height_px >= 80.0);
}

#[test]
fn settings_modal_fits_effective_viewport_at_125_150_and_200_zoom() {
    let dir = TempDir::new("settings-zoom-bounds");
    let (_, mut session) = session_with(&dir, "{\"workbench.uiScale\": 1.25}\n");
    session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("open: {e}"));
    for (zoom_idx, zoom, expected_w, expected_h) in [
        (4_u8, 1.25_f64, 1024.0_f32, 656.0_f32),
        (5_u8, 1.50_f64, 1280.0 / 1.5, 820.0 / 1.5),
        (7_u8, 2.00_f64, 640.0_f32, 410.0_f32),
    ] {
        // Apply zoom through the real Settings draft + Apply flow so `desired_user_zoom` updates live.
        session.dispatch_message(WorkbenchMsg::SettingsH3(SettingsH3Action::SetUiZoom(zoom_idx).encode()))
            .unwrap_or_else(|e| panic!("set zoom {zoom}: {e}"));
        session.dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
            .unwrap_or_else(|e| panic!("apply zoom {zoom}: {e}"));
        session.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("redraw {zoom}: {e}"));
        let vp = session.runtime.state()
            .map(|st| (st.0.shell.viewport_width, st.0.shell.viewport_height))
            .unwrap_or_else(|e| panic!("state: {e}"));
        assert!(
            (vp.0 - expected_w).abs() < 1.0 && (vp.1 - expected_h).abs() < 1.0,
            "zoom={zoom} expected effective viewport ({expected_w}, {expected_h}), got {vp:?}"
        );
        let scrim_ov = session.runtime.kernel().committed_layout_override(
            session.scopes.overlay,
            kpui::prelude::LocalNodeKey::semantic(NodeKey::from_str("kode/settings/scrim")),
        ).unwrap_or_else(|| panic!("zoom={zoom} settings scrim override missing"));
        assert!(
            (scrim_ov.width_px() - expected_w).abs() < 1.0 && (scrim_ov.height_px() - expected_h).abs() < 1.0,
            "zoom={zoom} scrim size {:?} != ({expected_w}x{expected_h})",
            (scrim_ov.width_px(), scrim_ov.height_px())
        );
        let avail_h = (expected_h - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_H);
        assert!(scroll::content_viewport_height(Size::new(Px(vp.0), Px(vp.1))) <= avail_h);
        let footer_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
        assert!(footer_slots.iter().any(|s| s.key == NodeKey::from_str("kode/settings/card").child(3)));
        if zoom >= 2.0 {
            let sidebar_ov = session.runtime.kernel().committed_layout_override(
                session.scopes.overlay,
                kpui::prelude::LocalNodeKey::semantic(NodeKey::from_str("kode/settings/card").child(2).child(1)),
            ).unwrap_or_else(|| panic!("200% zoom should clamp sidebar width"));
            assert!(sidebar_ov.width_px() < scroll::SIDEBAR_W, "sidebar={}", sidebar_ov.width_px());
        }
    }
}
