// @author kongweiguang
#![deny(unsafe_code)]

//! Keymaps settings summary card (`IntelliJ IDEA` default preset) and `380px` recorder modal.

use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter};

use super::super::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::messages::Command;
use crate::workbench_app::picker::{KeyChordRecorderState, KeymapPreset, RECORDER_MODAL_W_PX};

#[allow(
    unused_imports,
    reason = "Used by full Keys table during Wave F integration"
)]
pub(crate) use crate::workbench_app::chrome::tokens::KEYMAP_TABLE_ROW_H_PX;

/// Canonical shortcut rows surfaced on the Settings `Keys` page with inline `Record` triggers.
pub(crate) const RECORDABLE_SHORTCUT_IDS: &[&str] = &[
    "search.everywhere",
    "quickopen.actions",
    "quickopen.files",
    "view.settings",
    "file.close_tab",
    "view.toggle_left_dock",
    "git.log",
];

/// Converts effective preset and user overrides into live conflict rows.
#[must_use]
pub(crate) fn conflicts_for_preset(
    preset: KeymapPreset,
    overrides: &[crate::workbench_app::picker::key_recorder::RecordedBinding],
) -> Vec<kode_core::workbench::KeymapConflict> {
    let bindings = effective_bindings_for_preset(preset, overrides);
    kode_core::keymap::detect_keymap_conflicts(&bindings)
        .into_iter()
        .map(|c| kode_core::workbench::KeymapConflict {
            kind: kode_core::workbench::KeymapConflictKind::ExactDuplicate,
            left_command: c.action_a,
            right_command: c.action_b,
            left_sequence: c.chord.clone(),
            right_sequence: c.chord,
        })
        .collect()
}

/// Removes the replaced preset action before combining user bindings for warnings and recording.
pub(crate) fn effective_bindings_for_preset(
    preset: KeymapPreset,
    overrides: &[crate::workbench_app::picker::key_recorder::RecordedBinding],
) -> Vec<kode_core::keymap::KeyBinding> {
    let core_preset = crate::workbench_app::quick_open::commands_catalog::core_preset_id(preset);
    let original = kode_core::keymap::preset_bindings(core_preset);
    let mut bindings = original.clone();
    for ov in overrides {
        if let Some(chord) = kode_core::keymap::parse_chord(&ov.chord) {
            if let Some(action) = preset_action_for_override(preset, &original, &ov.action_id) {
                bindings.retain(|binding| binding.action != action);
            }
            bindings.retain(|binding| binding.action != ov.action_id);
            bindings.push(kode_core::keymap::KeyBinding {
                chord,
                action: ov.action_id.clone(),
                when: if ov.when.trim().is_empty() {
                    None
                } else {
                    kode_core::commands::WhenExpr::parse(&ov.when).ok()
                },
                source: kode_core::keymap::BindingSource::User,
                negated: false,
            });
        }
    }
    bindings
}

/// Resolves the existing preset mapping only when its shortcut identifies one action unambiguously.
fn preset_action_for_override<'a>(
    preset: KeymapPreset,
    bindings: &'a [kode_core::keymap::KeyBinding],
    command: &str,
) -> Option<&'a str> {
    if let Some(binding) = bindings.iter().find(|binding| binding.action == command) {
        return Some(binding.action.as_str());
    }
    if !RECORDABLE_SHORTCUT_IDS.contains(&command) {
        return None;
    }
    let label = crate::workbench_app::quick_open::commands_catalog::preset_shortcut_for_command(
        preset, command,
    );
    let chord = kode_core::keymap::parse_chord(&label)?;
    let mut matches = bindings
        .iter()
        .filter(|binding| !binding.negated && binding.chord == chord);
    let action = matches.next()?.action.as_str();
    matches
        .all(|binding| binding.action == action)
        .then_some(action)
}

/// Emits the preset-synced recordable shortcut rows inside the Settings `Keys` card.
pub(crate) fn emit_shortcut_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    let preset = context.shell.w6.keymap_preset;
    let sc = |id: &str| -> String {
        if let Some(ov) = context
            .shell
            .w6
            .keymap_overrides
            .iter()
            .find(|b| b.action_id == id)
        {
            return ov.chord.clone();
        }
        crate::workbench_app::quick_open::commands_catalog::preset_shortcut_for_command(preset, id)
    };
    let rows = [
        (
            0_u64,
            11_u64,
            "common-settings-sc-everywhere",
            "search.everywhere",
        ),
        (
            1_u64,
            12_u64,
            "common-settings-sc-actions",
            "quickopen.actions",
        ),
        (2_u64, 13_u64, "common-settings-sc-files", "quickopen.files"),
        (
            3_u64,
            14_u64,
            "common-settings-sc-settings",
            "view.settings",
        ),
        (
            4_u64,
            15_u64,
            "common-settings-sc-close-tab",
            "file.close_tab",
        ),
    ];
    for (rec_idx, child_id, label_key, cmd_id) in rows {
        let chord = sc(cmd_id);
        emit_recordable_shortcut_row(
            writer,
            context,
            parent.child(child_id),
            &crate::workbench_app::i18n::tr(label_key),
            &chord,
            cmd_id,
            context.routes.w10.open_key_recorder.bind(rec_idx),
        );
    }
    let dock_pair = format!("{} / {}", sc("view.toggle_left_dock"), sc("git.log"));
    super::settings::emit_info_row_pub(
        writer,
        context,
        parent.child(18),
        &crate::workbench_app::i18n::tr("common-settings-sc-docks"),
        &dock_pair,
    );
    super::settings::emit_info_row_pub(
        writer,
        context,
        parent.child(19),
        &crate::workbench_app::i18n::tr("common-settings-sc-dismiss"),
        "Esc",
    );
}

/// Emits one keybinding row displaying the effective chord and a clickable `Record` button.
pub(crate) fn emit_recordable_shortcut_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    chord: &str,
    cmd_id: &str,
    on_record: BoundAction,
) {
    writer.container(node, context.styles.shell.settings.quota_row, |w| {
        w.text_styled(node.child(1), context.styles.text.muted, label);
        w.container(
            node.child(2),
            context.styles.shell.settings.header_group,
            |w| {
                w.text_styled(node.child(3), context.styles.text.body, chord);
                let btn = node.child(4);
                let btn_lbl = crate::workbench_app::i18n::tr("settings-keymap-record-btn");
                let a11y_lbl = crate::workbench_app::i18n::tr_args(
                    "settings-keymap-record-a11y",
                    &[("id", kode_core::i18n::ArgValue::Str(cmd_id))],
                );
                w.begin_container(
                    btn,
                    context.styles.shell.controls.button_for(&btn_lbl, false),
                );
                w.on_click(on_record);
                w.a11y(kpui::prelude::SemanticRole::Button, &a11y_lbl);
                w.text_styled(btn.child(1), context.styles.text.accent, &btn_lbl);
                w.end();
            },
        );
    });
}

/// Optional route hooks for the `Keys` settings page preset switcher and importers.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeymapSettingsRoutes {
    pub(crate) select_preset: Option<Route<u64>>,
    pub(crate) import_jetbrains: Option<BoundAction>,
    pub(crate) import_vscode: Option<BoundAction>,
    pub(crate) reset_overrides: Option<BoundAction>,
}

/// Emits the active keymap preset bar (`IntelliJ IDEA (default) | VS Code | Eclipse`) + importers.
pub(crate) fn emit_preset_summary(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    active_preset: KeymapPreset,
    override_count: usize,
    routes: KeymapSettingsRoutes,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.fit_row, |w| {
        for (idx, preset) in KeymapPreset::ALL.into_iter().enumerate() {
            let active = preset == active_preset;
            let pill = node.child(idx as u64 + 1);
            w.begin_container(
                pill,
                if active {
                    styles.log_chip_active
                } else {
                    styles.log_chip
                },
            );
            if let Some(route) = routes.select_preset {
                w.on_click(route.bind(idx as u64));
            }
            let preset_label = preset.label();
            w.text_styled(
                pill.child(1),
                if active {
                    context.styles.text.accent
                } else {
                    context.styles.text.muted
                },
                &preset_label,
            );
            w.end();
        }
        spacer(w, context, node.child(10));
        let count_label = crate::workbench_app::i18n::tr_args(
            "common-keymap-overrides",
            &[(
                "count",
                kode_core::i18n::ArgValue::Int(override_count as i64),
            )],
        );
        w.text_styled(node.child(11), context.styles.text.dim, &count_label);
        if let Some(jb) = routes.import_jetbrains {
            let btn = node.child(12);
            w.begin_container(btn, styles.log_chip);
            w.on_click(jb);
            let lbl = crate::workbench_app::i18n::tr("common-keymap-import-jb");
            w.text_styled(btn.child(1), context.styles.text.body, &lbl);
            w.end();
        }
        if let Some(vsc) = routes.import_vscode {
            let btn = node.child(13);
            w.begin_container(btn, styles.log_chip);
            w.on_click(vsc);
            let lbl = crate::workbench_app::i18n::tr("common-keymap-import-vsc");
            w.text_styled(btn.child(1), context.styles.text.body, &lbl);
            w.end();
        }
        if let Some(reset) = routes.reset_overrides {
            let btn = node.child(14);
            w.begin_container(btn, styles.log_chip);
            w.on_click(reset);
            let a11y_lbl = crate::workbench_app::i18n::tr("common-keymap-reset-a11y");
            let lbl = crate::workbench_app::i18n::tr("common-keymap-reset");
            w.a11y(kpui::prelude::SemanticRole::Button, &a11y_lbl);
            w.text_styled(btn.child(1), context.styles.text.muted, &lbl);
            w.end();
        }
    });
}

/// Emits a concise inline keybinding conflict summary row for the Settings `Keys` page.
pub(crate) fn emit_conflict_summary(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    conflicts: &[kode_core::workbench::KeymapConflict],
    restore_default: Option<BoundAction>,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.fit_row, |w| {
        let summary = if conflicts.is_empty() {
            crate::workbench_app::i18n::tr("common-keymap-conflicts-zero")
        } else {
            crate::workbench_app::i18n::tr_args(
                "common-keymap-conflicts-count",
                &[(
                    "count",
                    kode_core::i18n::ArgValue::Int(conflicts.len() as i64),
                )],
            )
        };
        let style = if conflicts.is_empty() {
            context.styles.text.dim
        } else {
            context.styles.text.warn
        };
        w.text_styled(node.child(1), style, &summary);
        for (idx, line) in format_conflict_lines(conflicts)
            .into_iter()
            .take(2)
            .enumerate()
        {
            w.text_styled(node.child(10 + idx as u64), context.styles.text.warn, &line);
        }
        spacer(w, context, node.child(2));
        if let Some(reset) = restore_default {
            let btn = node.child(3);
            w.begin_container(btn, styles.log_chip);
            w.on_click(reset);
            let a11y_lbl = crate::workbench_app::i18n::tr("common-keymap-reset-a11y");
            let lbl = crate::workbench_app::i18n::tr("common-keymap-reset");
            w.a11y(kpui::prelude::SemanticRole::Button, &a11y_lbl);
            w.text_styled(btn.child(1), context.styles.text.body, &lbl);
            w.end();
        }
    });
}

/// Returns formatted single-line diagnostics for every detected keybinding conflict.
#[must_use]
pub(crate) fn format_conflict_lines(
    conflicts: &[kode_core::workbench::KeymapConflict],
) -> Vec<String> {
    conflicts
        .iter()
        .map(|conflict| {
            let kind_label = crate::workbench_app::i18n::tr(match conflict.kind {
                kode_core::workbench::KeymapConflictKind::ExactDuplicate => {
                    "common-keymap-conflict-dup"
                }
                kode_core::workbench::KeymapConflictKind::ChordPrefix => {
                    "common-keymap-conflict-prefix"
                }
            });
            format!(
                "[{kind_label}] {} ({}) ↔ {} ({})",
                conflict.left_command,
                conflict.left_sequence,
                conflict.right_command,
                conflict.right_sequence
            )
        })
        .collect()
}

/// Emits the centered `380px` `KeyChordRecorder` modal when `state.active == true`.
pub(crate) fn emit_key_chord_recorder_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &KeyChordRecorderState,
    on_confirm: Option<BoundAction>,
    on_cancel: Option<BoundAction>,
) {
    if !state.active {
        return;
    }
    let scrim = key("kode/keymap_recorder/scrim");
    let modal = key("kode/keymap_recorder/modal");
    let styles = &context.styles.shell.git_diff;
    let cancel = on_cancel.unwrap_or_else(|| command_action(context, Command::CloseOverlays));

    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(cancel);
    writer.begin_container(modal, context.styles.shell.controls.dialog);
    if let Ok(ov) = LayoutOverride::new_checked(
        RECORDER_MODAL_W_PX,
        0.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(command_action(context, Command::Noop));

    let heading = crate::workbench_app::i18n::tr_args(
        "common-keymap-record-title",
        &[("id", kode_core::i18n::ArgValue::Str(&state.action_id))],
    );
    writer.text_styled(modal.child(1), context.styles.text.title, &heading);

    let chord_label = if state.strokes.is_empty() {
        crate::workbench_app::i18n::tr("common-keymap-record-prompt")
    } else {
        state.chord_string()
    };
    writer.container(modal.child(2), context.styles.shell.dock.input, |w| {
        w.text_styled(
            modal.child(2).child(1),
            context.styles.text.accent,
            &chord_label,
        );
    });

    if let Some(conflict) = state.conflict_warning.as_deref() {
        writer.text_styled(modal.child(3), context.styles.text.warn, conflict);
    }

    writer.container(modal.child(4), context.styles.shell.frame.fit_row, |w| {
        let hints = crate::workbench_app::i18n::tr("common-keymap-record-hints");
        w.text_styled(modal.child(4).child(1), context.styles.text.dim, &hints);
        spacer(w, context, modal.child(4).child(2));
        let cancel_btn = modal.child(4).child(3);
        w.begin_container(cancel_btn, styles.log_chip);
        w.on_click(cancel);
        let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
        w.text_styled(cancel_btn.child(1), context.styles.text.body, &cancel_lbl);
        w.end();
        let save_btn = modal.child(4).child(4);
        w.begin_container(save_btn, styles.log_chip_active);
        if let Some(save) = on_confirm {
            w.on_click(save);
        }
        let save_lbl = crate::workbench_app::i18n::tr("common-save");
        w.text_styled(save_btn.child(1), context.styles.text.accent, &save_lbl);
        w.end();
    });

    writer.end();
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workbench::{KeymapConflict, KeymapConflictKind};

    /// Confirms conflict formatting distinguishes exact duplicates from chord-prefix collisions.
    #[test]
    fn format_conflict_lines_reports_both_conflict_kinds() {
        let lines = format_conflict_lines(&[
            KeymapConflict {
                kind: KeymapConflictKind::ExactDuplicate,
                left_command: "file.save".to_owned(),
                right_command: "custom.save".to_owned(),
                left_sequence: "ctrl+s".to_owned(),
                right_sequence: "ctrl+s".to_owned(),
            },
            KeymapConflict {
                kind: KeymapConflictKind::ChordPrefix,
                left_command: "git.commit".to_owned(),
                right_command: "editor.comment".to_owned(),
                left_sequence: "ctrl+k".to_owned(),
                right_sequence: "ctrl+k ctrl+c".to_owned(),
            },
        ]);
        assert_eq!(lines.len(), 2);
        let dup = crate::workbench_app::i18n::tr("common-keymap-conflict-dup");
        let prefix = crate::workbench_app::i18n::tr("common-keymap-conflict-prefix");
        assert!(lines[0].contains(&dup) && lines[0].contains("file.save"));
        assert!(lines[1].contains(&prefix) && lines[1].contains("ctrl+k ctrl+c"));
    }
}
