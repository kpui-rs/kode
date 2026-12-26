// @author kongweiguang
#![deny(unsafe_code)]

//! Settings Appearance row for optional Windows 11 `window.backdrop` DWM frame materials.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::RenderContext;
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use super::widgets::{h3_action, segmented_selector};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::window_domain::WindowBackdropMode;

/// Emits the `None | Mica | Mica Alt | Acrylic` backdrop selector inside Appearance settings.
pub(super) fn emit_window_backdrop_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    setting_row_with_meta(
        writer,
        context,
        parent.child(23),
        SettingRowMeta {
            title: &tr("common-settings-backdrop-title"),
            description: &tr("common-settings-backdrop-desc"),
            jsonc_key: "window.backdrop",
            locked_by_trust: false,
        },
        |writer| {
            let active = WindowBackdropMode::from_config(
                context.shell.settings.v5.window_backdrop.as_str(),
            );
            let none_lbl = tr("common-settings-backdrop-none");
            let mica_lbl = tr("common-settings-backdrop-mica");
            let mica_alt_lbl = tr("common-settings-backdrop-mica-alt");
            let acrylic_lbl = tr("common-settings-backdrop-acrylic");
            let options = [
                (
                    none_lbl.as_str(),
                    active == WindowBackdropMode::None,
                    h3_action(context, SettingsH3Action::SetWindowBackdrop(0)),
                ),
                (
                    mica_lbl.as_str(),
                    active == WindowBackdropMode::Mica,
                    h3_action(context, SettingsH3Action::SetWindowBackdrop(1)),
                ),
                (
                    mica_alt_lbl.as_str(),
                    active == WindowBackdropMode::MicaAlt,
                    h3_action(context, SettingsH3Action::SetWindowBackdrop(2)),
                ),
                (
                    acrylic_lbl.as_str(),
                    active == WindowBackdropMode::Acrylic,
                    h3_action(context, SettingsH3Action::SetWindowBackdrop(3)),
                ),
            ];
            segmented_selector(writer, context, parent.child(24), &options);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use kpui::platform::{PlatformCommand, SystemBackdrop};
    use kpui::types::WindowId;

    use crate::workbench_app::window_domain::{apply_window_backdrop, sync_window_backdrop};

    #[test]
    fn set_window_backdrop_persists_jsonc_keeps_editor_opaque_and_queues_command() {
        let dir = std::env::temp_dir().join(format!("kode-p75-backdrop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let settings_path = dir.join("settings.jsonc");
        std::fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("{e}"));
        let wb = crate::workbench_app::controller::KodeWorkbench::new_skeleton(&dir)
            .unwrap_or_else(|e| panic!("{e}"));
        let win = WindowId::from_raw(7);
        let mut state =
            crate::workbench_app::messages::WorkbenchState::new(Rc::new(RefCell::new(wb)), win);
        state.shell.settings =
            crate::workbench_app::shell_state::SettingsState::load_from_startup_path(&settings_path);

        apply_window_backdrop(&mut state, 1).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.shell.settings.v5.window_backdrop, "mica");
        assert!(WindowBackdropMode::Mica.editor_remains_opaque());
        assert!(
            state
                .shell
                .settings
                .jsonc_source
                .contains("\"window.backdrop\": \"mica\"")
        );
        assert_eq!(
            state.pending_commands,
            vec![PlatformCommand::SetSystemBackdrop {
                window: win,
                backdrop: SystemBackdrop::Mica,
            }]
        );

        let mut last = None;
        let mut startup_cmds = Vec::new();
        sync_window_backdrop(&mut last, "none", win, &mut startup_cmds);
        assert!(startup_cmds.is_empty());
        assert_eq!(last, Some(WindowBackdropMode::None));

        let mut last_mica = None;
        let mut mica_cmds = Vec::new();
        sync_window_backdrop(&mut last_mica, "mica-alt", win, &mut mica_cmds);
        assert_eq!(
            mica_cmds,
            vec![PlatformCommand::SetSystemBackdrop {
                window: win,
                backdrop: SystemBackdrop::MicaAlt,
            }]
        );

        // No duplicate command when reducer already enqueued one in the same turn.
        let mut last_dup = Some(WindowBackdropMode::None);
        let mut dup_cmds = vec![PlatformCommand::SetSystemBackdrop {
            window: win,
            backdrop: SystemBackdrop::Acrylic,
        }];
        sync_window_backdrop(&mut last_dup, "acrylic", win, &mut dup_cmds);
        assert_eq!(dup_cmds.len(), 1);
        assert_eq!(last_dup, Some(WindowBackdropMode::Acrylic));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_h3_action_round_trips_window_backdrop_codes() {
        for idx in 0..4_u8 {
            let act = SettingsH3Action::SetWindowBackdrop(idx);
            assert_eq!(SettingsH3Action::decode(act.encode()), Some(act));
        }
        assert_eq!(SettingsH3Action::decode(0x1404), None);
    }
}
