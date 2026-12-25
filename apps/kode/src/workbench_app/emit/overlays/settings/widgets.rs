// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable rounded cards, pill toggle switches, segmented controls, and trust badges.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action, text_button};
use crate::workbench_app::messages::Command;

/// Emits one rounded section card with a compact heading and tight stacked rows.
pub(super) fn section_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.container(node, context.styles.shell.settings.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, title);
        body(writer);
    });
}

/// Emits one setting row with title, description, optional trust lock badge, and trailing control.
pub(super) fn setting_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    description: &str,
    locked_by_trust: bool,
    control: impl FnOnce(&mut SlotWriter),
) {
    writer.container(node, context.styles.shell.settings.setting_row, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.setting_text_col,
            |writer| {
                writer.container(
                    node.child(2),
                    context.styles.shell.settings.header_group,
                    |writer| {
                        writer.text_styled(node.child(3), context.styles.text.body, title);
                        if locked_by_trust {
                            trust_badge(writer, context, node.child(4), true);
                        }
                    },
                );
                writer.text_styled(node.child(5), context.styles.text.dim, description);
            },
        );
        control(writer);
    });
}

/// Visual and interactive state for a pill-shaped toggle switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SwitchState {
    Off,
    On,
    LockedOff,
    LockedOn,
}

impl SwitchState {
    /// Builds an interactive switch state for an unlocked setting.
    pub(super) const fn unlocked(enabled: bool) -> Self {
        if enabled { Self::On } else { Self::Off }
    }

    /// Builds a read-only switch state for a trust-locked setting.
    pub(super) const fn locked(enabled: bool) -> Self {
        if enabled {
            Self::LockedOn
        } else {
            Self::LockedOff
        }
    }

    /// Selects locked or unlocked visual state from the trust-gate flag.
    pub(super) const fn for_flag(enabled: bool, is_locked: LockState) -> Self {
        match is_locked {
            LockState::Locked => Self::locked(enabled),
            LockState::Unlocked => Self::unlocked(enabled),
        }
    }
}

/// Whether a setting control is currently locked by Workspace Trust policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LockState {
    Unlocked,
    Locked,
}

impl LockState {
    /// Converts a trust check result into a typed lock state.
    pub(super) const fn from_flag(locked: bool) -> Self {
        if locked { Self::Locked } else { Self::Unlocked }
    }
}

/// Emits a pill-shaped on/off toggle switch with a rounded track and circular knob.
pub(super) fn pill_switch(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: SwitchState,
    action: BoundAction,
) {
    let (enabled, locked) = match state {
        SwitchState::On => (true, false),
        SwitchState::Off => (false, false),
        SwitchState::LockedOn => (true, true),
        SwitchState::LockedOff => (false, true),
    };
    let track_style = if enabled {
        context.styles.shell.settings.switch_track_on
    } else {
        context.styles.shell.settings.switch_track_off
    };
    let click = if locked {
        command_action(context, Command::Noop)
    } else {
        action
    };
    writer.begin_container(node, track_style);
    writer.on_click(click);
    writer.begin_container(node.child(1), context.styles.shell.settings.switch_knob);
    writer.end();
    writer.end();
}

/// Emits a rounded segmented selector group whose buttons never clip CJK labels.
pub(super) fn segmented_selector(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    options: &[(&str, bool, BoundAction)],
) {
    writer.container(
        node,
        context.styles.shell.settings.segmented_group,
        |writer| {
            for (index, (label, active, action)) in options.iter().enumerate() {
                let style = context.styles.shell.controls.button_for(label, *active);
                let fg = if *active {
                    context.styles.text.white
                } else {
                    context.styles.text.body
                };
                text_button(
                    writer,
                    node.child(1 + index as u64),
                    style,
                    label,
                    fg,
                    *action,
                );
            }
        },
    );
}

/// Emits a compact `- value +` stepper inside a rounded segmented frame.
pub(super) fn numeric_stepper(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    value_label: &str,
    dec_command: Command,
    inc_command: Command,
) {
    writer.container(
        node,
        context.styles.shell.settings.segmented_group,
        |writer| {
            text_button(
                writer,
                node.child(1),
                context.styles.shell.controls.button_for("-", false),
                "-",
                context.styles.text.body,
                command_action(context, dec_command),
            );
            writer.text_styled(node.child(2), context.styles.text.body, value_label);
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for("+", false),
                "+",
                context.styles.text.body,
                command_action(context, inc_command),
            );
        },
    );
}

/// Emits either an amber restricted-key lock badge or a green trusted badge.
pub(super) fn trust_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    locked: bool,
) {
    let (style, fg, label) = if locked {
        (
            context.styles.shell.settings.trust_badge_locked,
            context.styles.text.warn,
            "需信任",
        )
    } else {
        (
            context.styles.shell.settings.trust_badge_ok,
            context.styles.text.git_a,
            "已信任",
        )
    };
    writer.container(node, style, |writer| {
        writer.text_static(node.child(1), fg, label);
    });
}

/// Emits one key/value summary row inside quota and About cards.
pub(super) fn info_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    value: &str,
) {
    writer.container(node, context.styles.shell.settings.quota_row, |writer| {
        writer.text_styled(node.child(1), context.styles.text.muted, label);
        writer.text_styled(node.child(2), context.styles.text.body, value);
    });
}

/// Emits the 8 pure-Kode theme thumbnail picker grid plus the Follow System indicator.
pub(super) fn theme_thumbnail_grid_8(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let selected = context.shell.settings.v5.selected_theme_id.as_str();
    let follow_system = context.shell.settings.v5.follow_system_theme;
    writer.container(
        node,
        context.styles.shell.settings.segmented_group,
        |writer| {
            for (index, theme_id) in crate::theme::KodeThemeId::ALL.into_iter().enumerate() {
                let active = selected == theme_id.id();
                let label = theme_id.display_name();
                let style = context.styles.shell.controls.button_for(label, active);
                let fg = if active {
                    context.styles.text.white
                } else {
                    context.styles.text.body
                };
                let target_polarity = if theme_id.is_dark() {
                    crate::workbench_app::theme::UiTheme::Dark
                } else {
                    crate::workbench_app::theme::UiTheme::Light
                };
                text_button(
                    writer,
                    node.child(1 + index as u64),
                    style,
                    label,
                    fg,
                    context.routes.set_theme.bind(target_polarity.raw()),
                );
            }
            let follow_style = context
                .styles
                .shell
                .controls
                .button_for("Follow System", follow_system);
            text_button(
                writer,
                node.child(20),
                follow_style,
                "Follow System",
                if follow_system {
                    context.styles.text.white
                } else {
                    context.styles.text.body
                },
                command_action(context, Command::Noop),
            );
        },
    );
}

/// Emits the 6 built-in monospace font presets, Custom label, ligatures toggle, and `14..18px` bar.
pub(super) fn font_family_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let font = &context.shell.settings.v5.font_config;
    writer.container(
        node,
        context.styles.shell.settings.setting_text_col,
        |writer| {
            font_presets_row(writer, context, node.child(1), &font.family, !font.is_builtin_family());
            font_size_and_ligatures_row(writer, context, node.child(2), font.ligatures);
        },
    );
}

/// Emits the 6 built-in monospace font preset pills plus the Custom fallback pill.
fn font_presets_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    family: &str,
    custom_active: bool,
) {
    writer.container(
        node,
        context.styles.shell.settings.segmented_group,
        |writer| {
            for (idx, preset) in kode_core::workbench::MONO_FONT_PRESETS
                .into_iter()
                .enumerate()
            {
                let active = family.eq_ignore_ascii_case(preset);
                let fg = if active {
                    context.styles.text.white
                } else {
                    context.styles.text.body
                };
                text_button(
                    writer,
                    node.child(10 + idx as u64),
                    context.styles.shell.controls.button_for(preset, active),
                    preset,
                    fg,
                    command_action(context, Command::Noop),
                );
            }
            let custom_fg = if custom_active {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            text_button(
                writer,
                node.child(19),
                context
                    .styles
                    .shell
                    .controls
                    .button_for("Custom", custom_active),
                "Custom",
                custom_fg,
                command_action(context, Command::Noop),
            );
        },
    );
}

/// Emits the `14/15/16/17/18px` quick font-size buttons and ligatures toggle pill.
fn font_size_and_ligatures_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    ligatures: bool,
) {
    writer.container(
        node,
        context.styles.shell.settings.segmented_group,
        |writer| {
            for (idx, size) in kode_core::workbench::FONT_SIZE_PRESETS
                .into_iter()
                .enumerate()
            {
                let active = context.shell.settings.font_size == size;
                let label = format!("{size}px");
                let fg = if active {
                    context.styles.text.white
                } else {
                    context.styles.text.body
                };
                text_button(
                    writer,
                    node.child(30 + idx as u64),
                    context.styles.shell.controls.button_for(&label, active),
                    &label,
                    fg,
                    command_action(context, Command::Noop),
                );
            }
            let lig_label = if ligatures { "连字: 开" } else { "连字: 关" };
            let lig_fg = if ligatures {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            text_button(
                writer,
                node.child(39),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(lig_label, ligatures),
                lig_label,
                lig_fg,
                command_action(context, Command::Noop),
            );
        },
    );
}

/// Emits the `Compact / Default / Comfortable` UI density selector.
pub(super) fn density_selector(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let density = context.shell.settings.v5.ui_density;
    let options = [
        (
            "Compact",
            density == kode_core::workbench::UiDensity::Compact,
            command_action(context, Command::Noop),
        ),
        (
            "Default",
            density == kode_core::workbench::UiDensity::Default,
            command_action(context, Command::Noop),
        ),
        (
            "Comfortable",
            density == kode_core::workbench::UiDensity::Comfortable,
            command_action(context, Command::Noop),
        ),
    ];
    segmented_selector(writer, context, node, &options);
}

/// Emits a compact modified-settings banner showing the last written JSONC key or v5 status.
pub(super) fn modified_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = &context.shell.settings;
    if settings.last_updated_key.is_none()
        && !settings.v5.has_modified_values()
        && settings.v5.disk_conflict.is_none()
    {
        return;
    }
    let summary = match settings.v5.disk_conflict {
        Some(kode_core::workbench::DiskConflictStatus::ExternalModified) => {
            "外部文件已修改：保存前请 Reload / Overwrite / Diff"
        }
        Some(kode_core::workbench::DiskConflictStatus::CorruptJsonc) => {
            "配置文件存在 JSONC 语法错误：已暂停覆盖写入"
        }
        _ => settings
            .last_updated_key
            .as_deref()
            .unwrap_or("已修改默认设置"),
    };
    info_row(writer, context, node, "修改状态", summary);
}
