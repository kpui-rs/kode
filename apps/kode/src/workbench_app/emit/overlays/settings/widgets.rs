// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable rounded cards, pill toggle switches, segmented bars, and info rows.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, text_button};
use super::schema::{SettingsPageId, setting_row_matches};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use kode_core::i18n::ArgValue;

/// Returns the active live search query, or `""` while numeric/custom font fields borrow the input.
pub(super) fn active_search_query<'a>(context: &'a RenderContext<'_>) -> &'a str {
    if context.shell.settings.font_size_editing {
        ""
    } else {
        context.shell.settings.search_query.as_str()
    }
}

/// Computes whether a page should narrow to matching rows only.
///
/// Returns `true` when `query` is non-empty and matches at least one row directly; returns
/// `false` when `query` is empty or only matched the category/page name as a broad hit.
pub(super) fn should_filter_page_rows(
    context: &RenderContext<'_>,
    rows: &[(&str, &str, &str)],
) -> bool {
    let query = active_search_query(context);
    if query.trim().is_empty() {
        return false;
    }
    rows.iter()
        .any(|(title_key, desc_key, jsonc_key)| {
            setting_row_matches(query, &tr(title_key), &tr(desc_key), jsonc_key)
        })
}

/// Evaluates whether a single row should render under the active filter mode.
pub(super) fn row_visible(
    context: &RenderContext<'_>,
    filter_rows: bool,
    title_key: &str,
    desc_key: &str,
    jsonc_key: &str,
) -> bool {
    !filter_rows
        || setting_row_matches(
            active_search_query(context),
            &tr(title_key),
            &tr(desc_key),
            jsonc_key,
        )
}

/// Emits a clean empty-state card when the active search query matches zero rows on the page.
pub(super) fn emit_empty_search_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    _page: SettingsPageId,
    query: &str,
) {
    let trimmed = query.trim();
    let heading = tr_args(
        "settings-no-match-rows",
        &[("query", ArgValue::Str(trimmed))],
    );
    let hint = tr("settings-search-empty-hint");
    writer.container(node.child(90), context.styles.shell.settings.section_card, |writer| {
        writer.text_styled(node.child(91), context.styles.text.body, &heading);
        writer.text_styled(node.child(92), context.styles.text.dim, &hint);
    });
}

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
    let query = active_search_query(context);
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
