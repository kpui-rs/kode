// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable rounded cards, pill toggle switches, 2×4 theme swatch grid, and compact bars.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, text_button};
use super::schema::setting_row_matches;
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

/// Concise non-overlapping display labels for the 2×4 theme swatch grid.
const THEME_CARD_LABELS: [(&str, KodeThemeId); 8] = [
    ("settings-theme-dark", KodeThemeId::Dark),
    ("settings-theme-midnight", KodeThemeId::Midnight),
    ("settings-theme-slate", KodeThemeId::Slate),
    ("settings-theme-hc-dark", KodeThemeId::ContrastDark),
    ("settings-theme-light", KodeThemeId::Light),
    ("settings-theme-paper", KodeThemeId::Paper),
    ("settings-theme-mist", KodeThemeId::Mist),
    ("settings-theme-hc-light", KodeThemeId::ContrastLight),
];

/// Binds one WP-H3 Settings action onto the dedicated `settings_h3` route.
pub(super) fn h3_action(context: &RenderContext<'_>, action: SettingsH3Action) -> BoundAction {
    context.routes.settings_h3.bind(action.encode())
}

/// Emits a section heading and separator to align its settings without nested cards.
pub(super) fn section_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.container(node, context.styles.shell.settings.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, title);
        writer.container(
            node.child(2),
            context.styles.shell.controls.menu_separator,
            |_| {},
        );
        body(writer);
    });
}

/// Emits one setting row with title, description, and trailing control.
pub(super) fn setting_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    description: &str,
    control: impl FnOnce(&mut SlotWriter),
) {
    let query = if context.shell.settings.font_size_editing {
        ""
    } else {
        context.shell.settings.search_query.as_str()
    };
    let style = if setting_row_matches(query, title, description, "") {
        context.styles.shell.settings.setting_row_highlighted
    } else {
        context.styles.shell.settings.setting_row
    };
    writer.container(node, style, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.setting_text_col,
            |writer| {
                writer.container(
                    node.child(2),
                    context.styles.shell.settings.header_group,
                    |writer| {
                        writer.text_styled(node.child(3), context.styles.text.body, title);
                    },
                );
                writer.text_styled(
                    node.child(5),
                    context.styles.shell.settings.setting_desc,
                    description,
                );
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
}

impl SwitchState {
    /// Derives the interactive appearance from the current setting value.
    pub(super) const fn for_flag(enabled: bool) -> Self {
        if enabled { Self::On } else { Self::Off }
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
    let enabled = matches!(state, SwitchState::On);
    let track_style = if enabled {
        context.styles.shell.settings.switch_track_on
    } else {
        context.styles.shell.settings.switch_track_off
    };
    writer.begin_container(node, track_style);
    writer.on_click(action);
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
                let style = if *active {
                    context.styles.shell.settings.segment_btn_active
                } else {
                    context.styles.shell.settings.segment_btn
                };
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
    let selected = context
        .shell
        .settings
        .settings_view()
        .v5
        .selected_theme_id
        .as_str();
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
                    writer.on_click(h3_action(
                        context,
                        SettingsH3Action::SetThemePreset(preset_idx as u8),
                    ));
                    let sw_node = card_node.child(1);
                    writer.container(sw_node, sw.frame, |writer| {
                        writer.container(sw_node.child(1), sw.rail_left, |_| {});
                        writer.container(sw_node.child(2), sw.pane, |writer| {
                            writer.container(sw_node.child(3), sw.accent, |_| {});
                        });
                        writer.container(sw_node.child(4), sw.rail_right, |_| {});
                    });
                    writer.text_styled(
                        card_node.child(2),
                        context.styles.text.body,
                        &crate::workbench_app::i18n::tr(label),
                    );
                    writer.end();
                }
            });
        }
    });
}
