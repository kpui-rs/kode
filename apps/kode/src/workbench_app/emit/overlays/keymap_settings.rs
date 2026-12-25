// @author kongweiguang
#![deny(unsafe_code)]

//! Keymaps settings summary card (`IntelliJ IDEA` default preset) and `380px` recorder modal.

use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter,
};

use super::super::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::messages::Command;
use crate::workbench_app::picker::{
    KeyChordRecorderState, KeymapPreset, RECORDER_MODAL_W_PX,
};

/// Table row height matching `kode/10` section 4.2.
#[allow(dead_code, reason = "Used by full Keys table during Wave F integration")]
pub(crate) const KEYMAP_TABLE_ROW_H_PX: f32 = 28.0;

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
            w.text_static(
                pill.child(1),
                if active {
                    context.styles.text.accent
                } else {
                    context.styles.text.muted
                },
                preset.label(),
            );
            w.end();
        }
        spacer(w, context, node.child(10));
        let count_label = format!("覆写: {override_count}");
        w.text_styled(node.child(11), context.styles.text.dim, &count_label);
        if let Some(jb) = routes.import_jetbrains {
            let btn = node.child(12);
            w.begin_container(btn, styles.log_chip);
            w.on_click(jb);
            w.text_static(btn.child(1), context.styles.text.body, "导入 JetBrains");
            w.end();
        }
        if let Some(vsc) = routes.import_vscode {
            let btn = node.child(13);
            w.begin_container(btn, styles.log_chip);
            w.on_click(vsc);
            w.text_static(btn.child(1), context.styles.text.body, "导入 VS Code");
            w.end();
        }
        if let Some(reset) = routes.reset_overrides {
            let btn = node.child(14);
            w.begin_container(btn, styles.log_chip);
            w.on_click(reset);
            w.a11y(kpui::prelude::SemanticRole::Button, "恢复默认快捷键");
            w.text_static(btn.child(1), context.styles.text.muted, "恢复默认");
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
            "快捷键冲突: 0".to_owned()
        } else {
            format!("快捷键冲突: {}", conflicts.len())
        };
        let style = if conflicts.is_empty() {
            context.styles.text.dim
        } else {
            context.styles.text.warn
        };
        w.text_styled(node.child(1), style, &summary);
        for (idx, line) in format_conflict_lines(conflicts).into_iter().take(2).enumerate() {
            w.text_styled(node.child(10 + idx as u64), context.styles.text.warn, &line);
        }
        spacer(w, context, node.child(2));
        if let Some(reset) = restore_default {
            let btn = node.child(3);
            w.begin_container(btn, styles.log_chip);
            w.on_click(reset);
            w.a11y(kpui::prelude::SemanticRole::Button, "恢复默认快捷键");
            w.text_static(btn.child(1), context.styles.text.body, "恢复默认");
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
            let kind_label = match conflict.kind {
                kode_core::workbench::KeymapConflictKind::ExactDuplicate => "重复绑定",
                kode_core::workbench::KeymapConflictKind::ChordPrefix => "前缀冲突",
            };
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

    let heading = format!("录制快捷键: {}", state.action_id);
    writer.text_styled(modal.child(1), context.styles.text.title, &heading);

    let chord_label = if state.strokes.is_empty() {
        "请按下快捷键组合（支持双键 Chord）".to_owned()
    } else {
        state.chord_string()
    };
    writer.container(modal.child(2), context.styles.shell.dock.input, |w| {
        w.text_styled(modal.child(2).child(1), context.styles.text.accent, &chord_label);
    });

    if let Some(conflict) = state.conflict_warning.as_deref() {
        writer.text_styled(modal.child(3), context.styles.text.warn, conflict);
    }

    writer.container(modal.child(4), context.styles.shell.frame.fit_row, |w| {
        w.text_static(
            modal.child(4).child(1),
            context.styles.text.dim,
            "Enter 保存 · Esc 取消",
        );
        spacer(w, context, modal.child(4).child(2));
        let cancel_btn = modal.child(4).child(3);
        w.begin_container(cancel_btn, styles.log_chip);
        w.on_click(cancel);
        w.text_static(cancel_btn.child(1), context.styles.text.body, "取消");
        w.end();
        let save_btn = modal.child(4).child(4);
        w.begin_container(save_btn, styles.log_chip_active);
        if let Some(save) = on_confirm {
            w.on_click(save);
        }
        w.text_static(save_btn.child(1), context.styles.text.accent, "保存");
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
        assert!(lines[0].contains("重复绑定") && lines[0].contains("file.save"));
        assert!(lines[1].contains("前缀冲突") && lines[1].contains("ctrl+k ctrl+c"));
    }
}
