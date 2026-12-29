// @author kongweiguang
#![deny(unsafe_code)]

//! Keymaps settings summary card (`IntelliJ IDEA` default preset) and `380px` recorder modal.

use kpui::prelude::{BoundAction, NodeKey, Route, SlotWriter};

use super::super::common::{RenderContext, spacer};
use crate::workbench_app::picker::{KeyChordRecorderState, KeymapPreset};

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

/// Emits one keybinding row displaying the effective chord and a clickable `Record` button.
#[allow(
    clippy::too_many_arguments,
    reason = "Row key, copy, metadata, and action bindings share one stable render call"
)]
pub(crate) fn emit_recordable_shortcut_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    chord: &str,
    cmd_id: &str,
    on_record: BoundAction,
    on_clear: Option<BoundAction>,
) {
    emit_recordable_shortcut_row_with_when(
        writer, context, node, label, chord, cmd_id, None, on_record, on_clear,
    );
}

/// Emits one keybinding row with an optional context (`when`) pill and clickable `Record` button.
#[allow(
    clippy::too_many_arguments,
    reason = "Row key, copy, context pill, and action bindings share one stable render call"
)]
pub(crate) fn emit_recordable_shortcut_row_with_when(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    chord: &str,
    cmd_id: &str,
    when_hint: Option<&str>,
    on_record: BoundAction,
    on_clear: Option<BoundAction>,
) {
    writer.container(node, context.styles.shell.settings.keymap_row, |w| {
        w.container(
            node.child(1),
            context.styles.shell.settings.title_badge_group,
            |w| {
                w.text_styled(node.child(1).child(1), context.styles.text.body, label);
                if let Some(when) = when_hint {
                    w.container(
                        node.child(1).child(2),
                        context.styles.shell.settings.provenance_badge,
                        |w| {
                            w.text_styled(
                                node.child(1).child(2).child(1),
                                context.styles.text.dim,
                                when,
                            );
                        },
                    );
                }
            },
        );
        w.container(
            node.child(2),
            context.styles.shell.settings.header_group,
            |w| {
                w.text_styled(node.child(3), context.styles.text.muted, chord);
                if let Some(clear) = on_clear {
                    let clear_btn = node.child(5);
                    let clear_lbl = crate::workbench_app::i18n::tr("common-output-clear");
                    w.begin_container(clear_btn, context.styles.shell.settings.action_btn);
                    w.on_click(clear);
                    w.a11y(kpui::prelude::SemanticRole::Button, &clear_lbl);
                    w.text_styled(clear_btn.child(1), context.styles.text.muted, &clear_lbl);
                    w.end();
                }
                let btn = node.child(4);
                let btn_lbl = crate::workbench_app::i18n::tr("settings-keymap-record-btn");
                let a11y_lbl = crate::workbench_app::i18n::tr_args(
                    "settings-keymap-record-a11y",
                    &[("id", kode_core::i18n::ArgValue::Str(cmd_id))],
                );
                w.begin_container(btn, context.styles.shell.settings.action_btn);
                w.on_click(on_record);
                w.a11y(kpui::prelude::SemanticRole::Button, &a11y_lbl);
                w.text_styled(btn.child(1), context.styles.text.accent, &btn_lbl);
                w.end();
            },
        );
    });
}

/// One preset shortcut row beyond the 7 canonical rows, keeping its unfiltered recorder index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExtraPresetBinding {
    pub(crate) stable_idx: usize,
    pub(crate) action_id: String,
    pub(crate) label: String,
    pub(crate) chord: String,
    pub(crate) when_hint: Option<String>,
}

const CORE_PRESET_ACTION_IDS: [&str; 7] = [
    "workbench.searchEverywhere",
    "workbench.commandPalette",
    "workbench.quickOpen",
    "settings.open",
    "view.closeTab",
    "view.toggleProject",
    "view.toggleGitLog",
];

/// Resolves the stable action ID for any Keymap row recorder index (`0..7` core, `7..` preset).
#[must_use]
pub(crate) fn recordable_action_id(
    preset: KeymapPreset,
    overrides: &[crate::workbench_app::picker::key_recorder::RecordedBinding],
    index: usize,
) -> Option<String> {
    if let Some(&id) = RECORDABLE_SHORTCUT_IDS.get(index) {
        return Some(id.to_owned());
    }
    let extra_idx = index.checked_sub(RECORDABLE_SHORTCUT_IDS.len())?;
    extra_preset_bindings(preset, overrides, "", true)
        .into_iter()
        .find(|row| row.stable_idx == extra_idx)
        .map(|row| row.action_id)
}

/// Collects preset bindings beyond the 7 canonical recordable rows matching `query`.
pub(crate) fn extra_preset_bindings(
    preset: KeymapPreset,
    overrides: &[crate::workbench_app::picker::key_recorder::RecordedBinding],
    query: &str,
    show_all: bool,
) -> Vec<ExtraPresetBinding> {
    effective_bindings_for_preset(preset, overrides)
        .into_iter()
        .filter(|b| !CORE_PRESET_ACTION_IDS.contains(&b.action.as_str()))
        .enumerate()
        .filter_map(|(stable_idx, binding)| {
            let label = humanize_action_id(&binding.action);
            let chord = kode_core::keymap::format_chord(&binding.chord);
            let when_hint = binding
                .when
                .as_ref()
                .map(kode_core::commands::WhenExpr::format_canonical);
            let matches = label.to_lowercase().contains(query)
                || chord.to_lowercase().contains(query)
                || binding.action.contains(query);
            if query.is_empty() || show_all || matches {
                Some(ExtraPresetBinding {
                    stable_idx,
                    action_id: binding.action,
                    label,
                    chord,
                    when_hint,
                })
            } else {
                None
            }
        })
        .collect()
}

/// Converts dotted command IDs (`editor.gotoLine`) into readable titles (`Editor: Goto Line`).
fn humanize_action_id(id: &str) -> String {
    let mut parts = id.splitn(2, '.');
    let scope = parts.next().unwrap_or(id);
    let name = parts.next().unwrap_or("");
    let title_word = |w: &str| {
        let mut out = String::new();
        for (i, ch) in w.chars().enumerate() {
            if i == 0 {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
            } else if ch.is_uppercase() {
                out.push(' ');
                out.push(ch);
            } else if ch == '_' {
                out.push(' ');
            } else {
                out.push(ch);
            }
        }
        out
    };
    if name.is_empty() {
        title_word(scope)
    } else {
        format!("{}: {}", title_word(scope), title_word(name))
    }
}

/// Optional route hooks for the `Keys` settings page preset switcher and importers.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeymapSettingsRoutes {
    pub(crate) select_preset: Option<Route<u64>>,
    pub(crate) import_jetbrains: Option<BoundAction>,
    pub(crate) import_vscode: Option<BoundAction>,
    pub(crate) reset_overrides: Option<BoundAction>,
}

/// Emits the active keymap preset dropdown plus override summary and reset/import actions.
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
        let preset_label = active_preset.label();
        let a11y_label = crate::workbench_app::i18n::tr("settings-keymap-preset-title");
        if routes.select_preset.is_some() {
            super::settings::dropdown::emit_trigger(
                w,
                context,
                node.child(1),
                super::settings::dropdown::SettingsDropdownId::KeymapPreset,
                &preset_label,
                &a11y_label,
            );
        } else {
            w.text_styled(node.child(1), context.styles.text.accent, &preset_label);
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
            w.begin_container(btn, context.styles.shell.settings.action_btn);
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
    super::settings::keymap_recorder_modal::emit(writer, context, state, on_confirm, on_cancel);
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

    #[test]
    fn recordable_action_id_covers_core_and_extra_preset_rows() {
        for (idx, &expected) in RECORDABLE_SHORTCUT_IDS.iter().enumerate() {
            assert_eq!(
                recordable_action_id(KeymapPreset::default(), &[], idx).as_deref(),
                Some(expected)
            );
        }
        let extra = extra_preset_bindings(KeymapPreset::default(), &[], "", true);
        assert!(!extra.is_empty(), "preset must expose extra rows beyond the 7 core bindings");
        assert_eq!(
            recordable_action_id(KeymapPreset::default(), &[], RECORDABLE_SHORTCUT_IDS.len())
                .as_deref(),
            Some(extra[0].action_id.as_str())
        );
    }
}
