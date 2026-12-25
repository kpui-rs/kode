// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable rounded cards, pill toggle switches, 2×4 theme swatch grid, and compact bars.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action, text_button};
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

/// Concise non-overlapping display labels for the 2×4 theme swatch grid.
const THEME_CARD_LABELS: [(&str, KodeThemeId); 8] = [
    ("Dark", KodeThemeId::Dark),
    ("Midnight", KodeThemeId::Midnight),
    ("Slate", KodeThemeId::Slate),
    ("Contrast", KodeThemeId::ContrastDark),
    ("Light", KodeThemeId::Light),
    ("Paper", KodeThemeId::Paper),
    ("Mist", KodeThemeId::Mist),
    ("Hi-Light", KodeThemeId::ContrastLight),
];

/// Binds one WP-H3 Settings action onto the dedicated `settings_h3` route.
pub(super) fn h3_action(context: &RenderContext<'_>, action: SettingsH3Action) -> BoundAction {
    context.routes.settings_h3.bind(action.encode())
}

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
        h3_action(context, SettingsH3Action::TrustLockedNotice)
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
    let (style, fg, key) = if locked {
        (context.styles.shell.settings.trust_badge_locked, context.styles.text.warn, "common-settings-trust-needed")
    } else {
        (context.styles.shell.settings.trust_badge_ok, context.styles.text.git_a, "common-settings-trusted")
    };
    let label = crate::workbench_app::i18n::tr(key);
    writer.container(node, style, |writer| {
        writer.text_styled(node.child(1), fg, &label);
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

/// Emits the 8 pure-Kode theme swatch cards in a clipped **2-row × 4-column** grid.
pub(super) fn theme_thumbnail_grid_8(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let selected = context.shell.settings.v5.selected_theme_id.as_str();
    let s = &context.styles.shell.settings;
    writer.container(node, s.grid_col, |writer| {
        for (row_idx, chunk) in THEME_CARD_LABELS.chunks(4).enumerate() {
            let row_node = node.child(1 + row_idx as u64);
            writer.container(row_node, s.grid_row, |writer| {
                for (col_idx, (label, theme_id)) in chunk.iter().enumerate() {
                    let preset_idx = row_idx * 4 + col_idx;
                    let active = selected == theme_id.id();
                    let style = if active {
                        s.theme_card_active
                    } else {
                        s.theme_card
                    };
                    let sw = s.theme_swatches[preset_idx];
                    let card_node = row_node.child(1 + col_idx as u64);
                    writer.begin_container(card_node, style);
                    writer.on_click(h3_action(context, SettingsH3Action::SetThemePreset(preset_idx as u8)));
                    let sw_node = card_node.child(1);
                    writer.container(sw_node, sw.frame, |writer| {
                        writer.container(sw_node.child(1), sw.rail_left, |_| {});
                        writer.container(sw_node.child(2), sw.pane, |writer| {
                            writer.container(sw_node.child(3), sw.accent, |_| {});
                        });
                        writer.container(sw_node.child(4), sw.rail_right, |_| {});
                    });
                    writer.text_static(card_node.child(2), context.styles.text.body, label);
                    writer.end();
                }
            });
        }
    });
}

/// Emits the 6 monospace font presets (wrapped 2 rows), Custom button, and `14..18px` size bar.
pub(super) fn font_family_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let font = &context.shell.settings.v5.font_config;
    let s = &context.styles.shell.settings;
    writer.container(node, s.grid_col, |writer| {
        font_presets_row(writer, context, node.child(1), &font.family, 0, 3, false);
        font_presets_row(
            writer,
            context,
            node.child(2),
            &font.family,
            3,
            6,
            !font.is_builtin_family(),
        );
        font_size_bar(writer, context, node.child(3));
    });
}

/// Emits one compact clipped row of monospace font preset buttons.
fn font_presets_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    family: &str,
    start: usize,
    end: usize,
    include_custom_active: bool,
) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.grid_row, |writer| {
        for idx in start..end {
            let preset = kode_core::workbench::MONO_FONT_PRESETS[idx];
            let active = family.eq_ignore_ascii_case(preset);
            let style = if active {
                s.compact_btn_active
            } else {
                s.compact_btn
            };
            let fg = if active {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            text_button(
                writer,
                node.child(1 + idx as u64),
                style,
                preset,
                fg,
                h3_action(context, SettingsH3Action::SetFontFamilyPreset(idx as u8)),
            );
        }
        if end == 6 {
            let style = if include_custom_active {
                s.compact_btn_active
            } else {
                s.compact_btn
            };
            let fg = if include_custom_active {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            let custom_lbl = crate::workbench_app::i18n::tr("common-settings-custom");
            text_button(
                writer,
                node.child(19),
                style,
                &custom_lbl,
                fg,
                h3_action(context, SettingsH3Action::SetFontFamilyPreset(6)),
            );
        }
    });
}

/// Emits the `14/15/16/17/18px` quick size preset buttons inside a single equal-width row.
fn font_size_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.grid_row, |writer| {
        for (idx, size) in kode_core::workbench::FONT_SIZE_PRESETS
            .into_iter()
            .enumerate()
        {
            let active = context.shell.settings.font_size == size;
            let label = format!("{size}px");
            let style = if active {
                s.compact_btn_active
            } else {
                s.compact_btn
            };
            let fg = if active {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            text_button(
                writer,
                node.child(1 + idx as u64),
                style,
                &label,
                fg,
                h3_action(context, SettingsH3Action::SetFontSizePreset(size)),
            );
        }
    });
}

/// Emits the `Compact / Default / Comfortable` UI density selector filling one clipped row.
pub(super) fn density_selector(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let density = context.shell.settings.v5.ui_density;
    let s = &context.styles.shell.settings;
    let choices = [
        ("common-settings-density-compact", kode_core::workbench::UiDensity::Compact, 0_u8),
        ("common-settings-density-default", kode_core::workbench::UiDensity::Default, 1_u8),
        ("common-settings-density-comfortable", kode_core::workbench::UiDensity::Comfortable, 2_u8),
    ];
    writer.container(node, s.grid_row, |writer| {
        for (idx, (key, variant, code)) in choices.into_iter().enumerate() {
            let label = crate::workbench_app::i18n::tr(key);
            let active = density == variant;
            let style = if active { s.compact_btn_active } else { s.compact_btn };
            let fg = if active { context.styles.text.white } else { context.styles.text.body };
            text_button(writer, node.child(1 + idx as u64), style, &label, fg, h3_action(context, SettingsH3Action::SetUiDensity(code)));
        }
    });
}

/// Emits a compact Zed/VS Code style modified-setting indicator with inline Reset to Default action.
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
    let (dot_style, label, show_reset) = match settings.v5.disk_conflict {
        Some(kode_core::workbench::DiskConflictStatus::ExternalModified) => (
            context.styles.text.warn,
            crate::workbench_app::i18n::tr("common-settings-mod-external"),
            false,
        ),
        Some(kode_core::workbench::DiskConflictStatus::CorruptJsonc) => (
            context.styles.text.error,
            crate::workbench_app::i18n::tr("common-settings-mod-corrupt"),
            false,
        ),
        _ => {
            let badge = crate::workbench_app::i18n::tr("common-settings-mod-badge");
            let text = match settings.last_updated_key.as_deref() {
                Some(key) => format!("{badge} · {key}"),
                None => badge,
            };
            (context.styles.text.accent, text, true)
        }
    };
    writer.container(node, context.styles.shell.settings.setting_row, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.header_group,
            |writer| {
                writer.text_static(node.child(2), dot_style, "▎");
                writer.text_styled(node.child(3), context.styles.text.dim, &label);
            },
        );
        if show_reset {
            let reset_lbl = crate::workbench_app::i18n::tr("common-settings-reset-defaults");
            text_button(
                writer,
                node.child(4),
                context.styles.shell.controls.button_for(&reset_lbl, false),
                &reset_lbl,
                context.styles.text.body,
                h3_action(context, SettingsH3Action::ResetToDefaults),
            );
        }
    });
}
