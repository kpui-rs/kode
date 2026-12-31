// @author kongweiguang
#![deny(unsafe_code)]

//! Wave P7-3A tests: preset-synced Command Palette badges, MRU pinning, `>`/`@`/`:` switching,
//! Settings provenance/reset/validation, and live Keymap conflict detection + chord recorder.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::workbench::config::sync_validation::validate_settings_jsonc;
use kpui::prelude::{HeadlessHost, NodeKey, Size, Slot, WindowId};
use kpui::types::Px;

use super::provenance::{resettable_key_code, resolve_key_provenance};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::keymap_settings::conflicts_for_preset;
use crate::workbench_app::messages::chrome_layout::W10Msg;
use crate::workbench_app::messages::search_quick_open::apply_quick_open_accept;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::RecordedBinding;
use crate::workbench_app::quick_open::{
    QuickOpenAccept, QuickOpenAction, QuickOpenItemKind, QuickOpenMode,
};

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p7-3a-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

fn palette_badge_for_files(st: &WorkbenchState) -> Option<&str> {
    st.shell
        .w6
        .quick_open
        .items
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                QuickOpenItemKind::Command {
                    id: "quickopen.files",
                    ..
                }
            )
        })
        .map(|i| i.badge.as_str())
}

#[test]
fn palette_syncs_badges_with_keymap_preset() {
    let dir = make_temp_dir("palette");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));

    session
        .dispatch_message(WorkbenchMsg::OpenQuickOpen(2))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        palette_badge_for_files(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0),
        Some("Ctrl+Shift+N")
    );

    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(1)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        palette_badge_for_files(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0),
        Some("Ctrl+P")
    );

    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(2)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        palette_badge_for_files(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0),
        Some("Ctrl+Shift+R")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn palette_mru_pins_command_and_switches_modes_and_locales() {
    let dir = make_temp_dir("palette-mru");
    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut direct_state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    apply_quick_open_accept(
        &mut direct_state,
        QuickOpenAccept::RunCommand {
            id: "dev.toggle_perf_hud",
            action: QuickOpenAction::TogglePerfHud,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    direct_state
        .shell
        .w6
        .quick_open
        .open_with_mode(QuickOpenMode::Commands);
    assert!(matches!(
        direct_state
            .shell
            .w6
            .quick_open
            .items
            .first()
            .map(|i| &i.kind),
        Some(QuickOpenItemKind::Command {
            id: "dev.toggle_perf_hud",
            ..
        })
    ));
    direct_state.shell.w6.quick_open.set_query("@".to_owned());
    assert_eq!(
        direct_state.shell.w6.quick_open.mode(),
        QuickOpenMode::Symbols
    );
    direct_state.shell.w6.quick_open.set_query(":12".to_owned());
    assert_eq!(
        direct_state.shell.w6.quick_open.mode(),
        QuickOpenMode::GoToLine
    );
    direct_state.shell.w6.quick_open.set_query(">".to_owned());
    assert_eq!(
        direct_state.shell.w6.quick_open.mode(),
        QuickOpenMode::Commands
    );

    let en_ftl = include_str!("../../../../../../../crates/kode_core/locales/en-US/settings.ftl");
    let zh_ftl = include_str!("../../../../../../../crates/kode_core/locales/zh-CN/settings.ftl");
    for key in [
        "settings-tier-default =",
        "settings-tier-global =",
        "settings-tier-profile =",
        "settings-tier-workspace =",
        "settings-tier-session =",
        "settings-reset-key =",
        "settings-validation-banner =",
        "settings-keymap-record-btn =",
    ] {
        assert!(en_ftl.contains(key), "missing en-US key: {key}");
        assert!(zh_ftl.contains(key), "missing zh-CN key: {key}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_per_key_reset_preserves_comments_and_validates_jsonc_schema() {
    let dir = make_temp_dir("settings");
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));

    // Override fontSize to 20 and verify provenance = Global.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetFontSizePreset(20).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.settings.font_size, 20);
        let (tier, overridden) =
            resolve_key_provenance(&st.0.shell.settings.jsonc_source, "editor.fontSize");
        assert_eq!(
            tier,
            kode_core::workbench::config::tiers::ConfigTier5::Global
        );
        assert!(overridden);
    }

    // Reset only `editor.fontSize` and verify comments survive + value returns to 16.
    let font_code = resettable_key_code("editor.fontSize")
        .unwrap_or_else(|| panic!("editor.fontSize must be resettable"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::ResetSettingKey(font_code).encode(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            st.0.shell.settings.font_size,
            crate::workbench_app::shell_state::SettingsState::default().font_size
        );
        assert!(
            st.0.shell
                .settings
                .jsonc_source
                .contains("comments are preserved")
        );
        let (tier, overridden) =
            resolve_key_provenance(&st.0.shell.settings.jsonc_source, "editor.fontSize");
        assert_eq!(
            tier,
            kode_core::workbench::config::tiers::ConfigTier5::Default
        );
        assert!(!overridden);
    }

    // Untouched default Settings must have zero schema validation errors and no Modified badge.
    let defaults = crate::workbench_app::shell_state::SettingsState::default();
    let (_, default_errors) = validate_settings_jsonc(&defaults.jsonc_source);
    assert!(
        default_errors.is_empty(),
        "default JSONC must have 0 validation errors, got: {default_errors:?}"
    );
    assert!(!defaults.v5.has_modified_values());
    assert!(defaults.last_updated_key.is_none());

    // Confirm invalid JSONC schema values are caught for the inline banner (`EX-H01`).
    let invalid = "{\n  \"editor.fontSize\": 999,\n  \"files.autoSave\": \"nope\"\n}\n";
    let (_, errors) = validate_settings_jsonc(invalid);
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].key, "editor.fontSize");
    assert_eq!(errors[1].key, "files.autoSave");

    let _ = fs::remove_dir_all(&dir);
}

/// Ensures both built-in presets and explicit collisions feed the conflict summary.
fn assert_keymap_conflict_detection() {
    for preset in KeymapPreset::ALL {
        assert!(conflicts_for_preset(preset, &[]).is_empty());
    }
    let collision = conflicts_for_preset(
        KeymapPreset::IntelliJIdea,
        &[
            RecordedBinding {
                action_id: "custom.dup_a".to_owned(),
                chord: "Ctrl+Shift+Alt+Q".to_owned(),
                when: String::new(),
            },
            RecordedBinding {
                action_id: "custom.dup_b".to_owned(),
                chord: "Ctrl+Shift+Alt+Q".to_owned(),
                when: String::new(),
            },
        ],
    );
    assert_eq!(collision.len(), 1);
    // Rebinding removes all preset shortcuts for the same command before conflict detection.
    let unchanged = RecordedBinding {
        action_id: "quickopen.files".to_owned(),
        chord: "Ctrl+Shift+N".to_owned(),
        when: String::new(),
    };
    assert!(conflicts_for_preset(KeymapPreset::IntelliJIdea, &[unchanged]).is_empty());
    let changed = [
        RecordedBinding {
            action_id: "quickopen.files".to_owned(),
            chord: "Ctrl+Alt+P".to_owned(),
            when: String::new(),
        },
        RecordedBinding {
            action_id: "custom.reuse".to_owned(),
            chord: "Ctrl+Shift+N".to_owned(),
            when: String::new(),
        },
    ];
    assert!(conflicts_for_preset(KeymapPreset::IntelliJIdea, &changed).is_empty());
}

#[test]
fn keymap_page_reports_live_conflicts_and_binds_record_and_restore() {
    assert_keymap_conflict_detection();

    let dir = make_temp_dir("keymap-ui");
    let settings_path = dir.join("settings.jsonc");
    fs::write(&settings_path, r#"{"keyboard.keymap":{"preset":"intellij-idea","bindings":[{"action":"custom.dup_a","chord":"Ctrl+Shift+Alt+Q","when":""},{"action":"custom.dup_b","chord":"Ctrl+Shift+Alt+Q","when":""}]}}"#).unwrap_or_else(|e| panic!("{e}"));
    let settings = crate::workbench_app::shell_state::SettingsState::load_from_file(&settings_path)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SetSettingsCategory(3))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_keymap_controls(&session);

    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::OpenKeyRecorder(2)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_keymap_recorder_layer(&session);
    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::CancelKeyRecorder))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .w6
            .floating_picker
            .recorder
            .active
    );
    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::ResetKeymapOverrides))
        .unwrap_or_else(|e| panic!("{e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.w6.keymap_overrides.len(), 2);
    assert!(
        state
            .0
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|draft| draft.keymap_draft.overrides.is_empty() && draft.is_dirty())
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            crate::workbench_app::messages::settings_h3::settings_draft::CANCEL,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .w6
            .keymap_overrides
            .len(),
        2
    );
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

/// Checks that the visible Keymap controls carry real actions.
fn assert_keymap_controls(session: &crate::fixture::WorkbenchSession<HeadlessHost>) {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let content = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3);
    for key in [
        content.child(9).child(14),
        content.child(8).child(3),
        content.child(20).child(4),
    ] {
        assert!(
            slots
                .iter()
                .any(|slot| slot.key == key && slot.binding != Slot::NONE_INDEX)
        );
    }
}

/// A recorder above the settings scrim remains visible and receives its own actions.
fn assert_keymap_recorder_layer(session: &crate::fixture::WorkbenchSession<HeadlessHost>) {
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"))
            .0
            .shell
            .w6
            .floating_picker
            .recorder
            .active
    );
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let settings = slots
        .iter()
        .position(|slot| slot.key == NodeKey::from_str("kode/settings/card"))
        .unwrap_or_else(|| panic!("settings missing"));
    let recorder = slots
        .iter()
        .position(|slot| slot.key == NodeKey::from_str("kode/keymap_recorder/scrim"))
        .unwrap_or_else(|| panic!("recorder missing"));
    assert!(recorder > settings, "recorder must paint above Settings");
}

#[test]
fn keymap_recorder_confirm_syncs_palette_and_reset_restores_default() {
    let dir = make_temp_dir("keymap-rec");
    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut direct_state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    direct_state
        .shell
        .w6
        .floating_picker
        .open_inline_recorder("quickopen.files".to_owned(), "Ctrl+Shift+N".to_owned());
    direct_state.shell.w6.floating_picker.recorder.strokes = vec!["Ctrl+Alt+P".to_owned()];
    crate::workbench_app::messages::chrome_layout::confirm_key_recorder(&mut direct_state);
    assert_eq!(direct_state.shell.w6.keymap_override_count, 1);
    direct_state
        .shell
        .w6
        .quick_open
        .open_with_mode(QuickOpenMode::Commands);
    assert_eq!(palette_badge_for_files(&direct_state), Some("Ctrl+Alt+P"));

    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::ResetKeymapOverrides))
        .unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(st.0.shell.w6.keymap_preset, KeymapPreset::IntelliJIdea);
    assert_eq!(st.0.shell.w6.keymap_override_count, 0);

    let toggle_raw = SettingsH3Action::ToggleGitInlineBlame.encode();
    assert_eq!(
        SettingsH3Action::decode(toggle_raw),
        Some(SettingsH3Action::ToggleGitInlineBlame)
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(toggle_raw))
        .unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(st.0.shell.w6.blame_visible);
    assert!(
        st.0.shell
            .settings
            .jsonc_source
            .contains("\"git.inlineBlame\": true")
    );
    let _ = fs::remove_dir_all(&dir);
}
