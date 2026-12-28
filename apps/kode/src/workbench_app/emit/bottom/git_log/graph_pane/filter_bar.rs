// @author kongweiguang

//! Git Log filter bar: search box, regex/case toggles, 4 dropdown chips, and tabular hit count.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, g3_action, icon_button};
use super::super::graph_lanes_ui::truncate_width;
use super::super::popups::GitLogW9Routes;
use super::super::log_models::GitLogFilterDropdown;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};

/// Emits the Git Log filter bar with `.*`, `Cc`, 4 dropdowns, and loaded match count.
pub(super) fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let filter = &data.filter;
    writer.container(node, styles.log_filter_bar, |writer| {
        // Use `dock.input` (`grow()` width, text cursor, hover/focus border) so the search box stays wide.
        let query_node = node.child(2);
        writer.begin_container(query_node, context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusGitLogFilter));
        writer.icon_source(
        query_node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
        let live_query = if !context.shell.w6.git_log_query.is_empty() {
            context.shell.w6.git_log_query.as_str()
        } else {
            filter.query.as_str()
        };
        let clipped: String = live_query.chars().take(120).collect();
        let placeholder = tr("git-filter-query-hint");
        let (query_label, query_style) = if live_query.trim().is_empty() {
            (placeholder.as_str(), context.styles.text.dim)
        } else {
            (clipped.as_str(), context.styles.text.body)
        };
        writer.text_styled(query_node.child(2), query_style, query_label);
        writer.end();
        chip_toggle(
            writer,
            context,
            node.child(3),
            ".*",
            filter.regex,
            G3Command::GitLogToggleRegex,
        );
        chip_toggle(
            writer,
            context,
            node.child(4),
            "Cc",
            filter.case_sensitive,
            G3Command::GitLogToggleCase,
        );
        emit_filter_dropdown_chips(writer, context, node, routes);
        if data.active_filter_count > 0 {
            icon_button(
                writer,
                node.child(9),
                styles.diff_icon_btn,
                KodeIcon::Trash,
                context.styles.text.accent,
                g3_action(context, G3Command::GitLogClearFilters),
            );
        }
        icon_button(
            writer,
            node.child(10),
            styles.diff_icon_btn,
            KodeIcon::Refresh,
            context.styles.text.muted,
            g3_action(context, G3Command::GitLogRefresh),
        );
        icon_button(
            writer,
            node.child(11),
            styles.diff_icon_btn,
            KodeIcon::Locate,
            context.styles.text.muted,
            g3_action(context, G3Command::GitLogLocateHead),
        );
        let total_label = if data.has_more {
            format!("{}+", data.commits.len())
        } else {
            format!("{}", data.commits.len())
        };
        writer.text_styled(node.child(12), context.styles.text.dim, &total_label);
    });
}

fn emit_filter_dropdown_chips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let filter = &data.filter;
    let branch_lbl = tr("git-filter-branch");
    dropdown_chip(
        writer,
        context,
        node.child(5),
        filter.branch.as_deref().unwrap_or(&branch_lbl),
        filter.branch.is_some() || data.active_dropdown == GitLogFilterDropdown::Branch,
        GitLogFilterDropdown::Branch,
        routes,
    );
    let user_lbl = tr("git-filter-user");
    dropdown_chip(
        writer,
        context,
        node.child(6),
        filter.author.as_deref().unwrap_or(&user_lbl),
        filter.author.is_some() || data.active_dropdown == GitLogFilterDropdown::Author,
        GitLogFilterDropdown::Author,
        routes,
    );
    let date_lbl = tr("git-filter-date");
    dropdown_chip(
        writer,
        context,
        node.child(7),
        filter.date_from.as_deref().unwrap_or(&date_lbl),
        filter.date_from.is_some() || data.active_dropdown == GitLogFilterDropdown::Date,
        GitLogFilterDropdown::Date,
        routes,
    );
    let path_lbl = tr("git-filter-path");
    dropdown_chip(
        writer,
        context,
        node.child(8),
        filter.path.as_deref().unwrap_or(&path_lbl),
        filter.path.is_some() || data.active_dropdown == GitLogFilterDropdown::Path,
        GitLogFilterDropdown::Path,
        routes,
    );
}

fn dropdown_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    dropdown: GitLogFilterDropdown,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let short = format!("{} ▾", truncate_width(label, 10));
    writer.begin_container(
        node,
        if active {
            styles.log_chip_active
        } else {
            styles.log_chip
        },
    );
    if let Some(route) = routes.toggle_dropdown {
        writer.on_click(route.bind(dropdown.raw()));
    }
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.text_styled(node.child(1), fg, &short);
    writer.end();
}

fn chip_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    command: G3Command,
) {
    let styles = &context.styles.shell.git_diff;
    let style = if active {
        styles.log_chip_active
    } else {
        styles.log_chip
    };
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, style);
    writer.on_click(g3_action(context, command));
    writer.text_styled(node.child(1), fg, label);
    writer.end();
}
