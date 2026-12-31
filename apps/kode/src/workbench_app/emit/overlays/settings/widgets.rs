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

/// Emits a section heading with a single horizontal rule stretching right (matching classic forms).
pub(super) fn section_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
) {
    let f = &context.styles.shell.settings.form;
    writer.container(node, f.section_header_row, |writer| {
        writer.text_styled(node.child(1), f.section_title, title);
        writer.container(node.child(2), f.section_rule, |_| {});
    });
}

/// Emits a section heading with a single horizontal rule stretching right (matching classic forms).
pub(super) fn section_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.container(node, context.styles.shell.settings.section_card, |writer| {
        section_header(writer, context, node.child(1), title);
        body(writer);
    });
}

/// Emits the 16x16 checkbox glyph shared by form rows and server/formatter tables.
pub(super) fn checkbox_glyph(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    key: NodeKey,
    checked: bool,
) {
    let f = &context.styles.shell.settings.form;
    writer.container(
        key,
        if checked { f.checkbox_box_on } else { f.checkbox_box_off },
        |writer| {
            if checked {
                writer.icon_source(
                    key.child(1),
                    crate::icons::KodeIcon::Check.source(),
                    context.styles.text.white,
                );
            }
        },
    );
}

/// Emits a labeled checkbox row with an optional click binding and indented description.
pub(super) fn checkbox_row_opt(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    description: Option<&str>,
    checked: bool,
    action: Option<BoundAction>,
) {
    let f = &context.styles.shell.settings.form;
    let query = active_search_query(context);
    let wrapper = if setting_row_matches(query, label, description.unwrap_or(""), "") {
        context.styles.shell.settings.setting_row_highlighted
    } else {
        context.styles.shell.settings.grid_col
    };
    writer.begin_container(node, wrapper);
    if action.is_none() {
        writer.a11y(kpui::prelude::SemanticRole::Region, label);
    }
    let row_key = node.child(10);
    writer.begin_container(row_key, f.checkbox_row);
    if let Some(act) = action {
        writer.on_click(act);
    }
    writer.a11y(kpui::prelude::SemanticRole::CheckBox, label);
    writer.a11y_value(if checked { "ON" } else { "OFF" });
    checkbox_glyph(writer, context, row_key.child(1), checked);
    writer.text_styled(row_key.child(2), f.checkbox_label, label);
    writer.end();
    if let Some(desc) = description.filter(|d| !d.is_empty()) {
        writer.container(node.child(11), f.form_desc_indent, |writer| {
            writer.text_styled(node.child(11).child(1), f.form_desc, desc);
        });
    }
    writer.end();
}

/// Emits a compact left-aligned `Label: [Control]` row with optional muted description below.
pub(super) fn form_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut SlotWriter),
) {
    let f = &context.styles.shell.settings.form;
    let query = active_search_query(context);
    let style = if setting_row_matches(query, label, description.unwrap_or(""), "") {
        context.styles.shell.settings.setting_row_highlighted
    } else {
        f.form_row
    };
    writer.container(node, style, |writer| {
        writer.container(node.child(1), f.form_label_col, |writer| {
            writer.text_styled(node.child(1).child(1), f.form_label, &format!("{label}:"));
        });
        writer.container(node.child(2), f.form_control_col, |writer| {
            control(writer);
            if let Some(desc) = description.filter(|d| !d.is_empty()) {
                writer.text_styled(node.child(2).child(2), f.form_desc, desc);
            }
        });
    });
}

/// Emits a crisp 16x16 checkbox row with inline label and optional indented description.
pub(super) fn checkbox_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    description: Option<&str>,
    checked: bool,
    action: BoundAction,
) {
    checkbox_row_opt(writer, context, node, label, description, checked, Some(action));
}

/// Emits a labeled `form_row` hosting a segmented selector bar.
pub(super) fn emit_select_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    control_node: NodeKey,
    label: &str,
    description: Option<&str>,
    options: &[(&str, bool, BoundAction)],
) {
    form_row(writer, context, row_node, label, description, |writer| {
        segmented_selector(writer, context, control_node, options);
    });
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
