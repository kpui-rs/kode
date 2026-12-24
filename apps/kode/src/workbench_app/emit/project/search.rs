// @author kongweiguang

//! Controller-backed global Search panel with option toggles and openable hit rows.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, command_action, key, text_button};
use crate::search_panel::SearchPanelState as PanelState;
use crate::workbench_app::messages::Command;

/// Emits the query field, exact option toggles, and bounded live hit list.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/search");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.input);
        writer.on_click(
            context
                .routes
                .search_query
                .bind(context.intern(&context.shell.search_query)),
        );
        writer.icon(node.child(2), IconId::Search, context.styles.text.muted);
        if context.shell.search_query.is_empty() {
            writer.text_static(node.child(3), context.styles.text.dim, "在项目中搜索…");
        } else {
            writer.text_styled(
                node.child(3),
                context.styles.text.body,
                &context.shell.search_query,
            );
        }
        writer.end();
        writer.container(
            node.child(4),
            context.styles.shell.frame.topbar_group,
            |writer| {
                option(
                    writer,
                    context,
                    node.child(5),
                    "Aa",
                    context.shell.search_case_sensitive,
                    Command::ToggleSearchCase,
                );
                option(
                    writer,
                    context,
                    node.child(6),
                    "\\b",
                    context.shell.search_whole_word,
                    Command::ToggleSearchWholeWord,
                );
                option(
                    writer,
                    context,
                    node.child(7),
                    ".*",
                    context.shell.search_regex,
                    Command::ToggleSearchRegex,
                );
            },
        );
        writer.text_styled(node.child(8), context.styles.text.dim, &metadata(context));
        for (index, hit) in context.view.search.hits.iter().enumerate() {
            let row_node = node.child(20 + index as u64);
            let label = format!(
                "{}:{}:{}  {}",
                hit.path, hit.line, hit.column, hit.matched_text
            );
            writer.begin_container(row_node, context.styles.shell.dock.tree_row);
            writer.on_click(context.routes.open_file.bind(context.intern(&hit.path)));
            writer.icon(row_node.child(1), IconId::File, context.styles.text.muted);
            writer.text_styled(row_node.child(2), context.styles.text.muted, &label);
            writer.end();
        }
    });
}

/// Emits one search option with independent active styling and a real command binding.
fn option(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    label: &str,
    active: bool,
    command: Command,
) {
    let style = if active {
        context.styles.shell.frame.stripe_button_active
    } else {
        context.styles.shell.controls.button
    };
    let foreground = if active {
        context.styles.text.white
    } else {
        context.styles.text.muted
    };
    text_button(
        writer,
        node,
        style,
        label,
        foreground,
        command_action(context, command),
    );
}

/// Formats only bounded search lifecycle metadata.
fn metadata(context: &RenderContext<'_>) -> String {
    match context.view.search.state {
        PanelState::Closed => "Ready".to_string(),
        PanelState::Searching => "Searching…".to_string(),
        PanelState::Complete => format!(
            "{} hits · {} files{}",
            context.view.search.hits.len(),
            context.view.search.files_scanned,
            if context.view.search.truncated {
                " · truncated"
            } else {
                ""
            }
        ),
    }
}
