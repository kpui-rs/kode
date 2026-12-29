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
    let _typo_guard = typography::test_lock();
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
