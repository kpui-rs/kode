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
