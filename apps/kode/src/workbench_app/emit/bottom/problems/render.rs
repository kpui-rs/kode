// @author kongweiguang
#![deny(unsafe_code)]

//! Grouped-by-file Problems tree emitter with `kpui::kit::FilterChipBar`, file-type icons,
//! severity count badges, source/code chips, and right-aligned `:line:col` positions.

use kpui::kit::{FilterChip, FilterChipBar, FilterChipBarConfig, FilterChipBarStyles};
use kpui::prelude::{IconId, NodeKey, Route, SemanticExpandState, SemanticRole, SlotWriter, StyleId};

use super::{
    ACTION_CLEAR_FILTERS, ACTION_COLLAPSE_ALL, ACTION_EXPAND_ALL, ACTION_SCOPE_CURRENT,
    ACTION_SCOPE_PROJECT, ACTION_TOGGLE_ERRORS, ACTION_TOGGLE_FILE_BASE, ACTION_TOGGLE_INFO,
    ACTION_TOGGLE_WARNINGS, ProblemsPanelState, ProblemsScope, ProblemsSeverityCounts,
    collapse_diagnostic_message, severity_icon, severity_style, split_display_path,
};
use crate::icons::KodeIcon;
use crate::icons::file_icons::EntryKind;
use crate::icons::theme::resolve_entry_icon;
use crate::workbench_app::emit::common::{RenderContext, icon_button_a11y, key, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::lsp::sync::hover_query::format_source_code_badge;

/// Emits the Problems toolbar (`FilterChipBar`, scope toggle, expand/collapse all) and grouped tree.
pub(crate) fn emit_problems_panel_with_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &ProblemsPanelState,
    items: &[ProblemItemView],
    quick_fix_route: Option<Route<u64>>,
    action_route: Option<Route<u64>>,
) {
    let root = key("kode/bottom/problems");
    let counts = state.counts(items);
    emit_toolbar(writer, context, root.child(1), state, counts, action_route);

    let grouped = state.group_items(items);
    if grouped.is_empty() {
        let empty_msg = if !items.is_empty() && state.has_active_severity_filter() {
            tr("cmd-problems-filtered-empty")
        } else {
            match state.scope {
                ProblemsScope::CurrentFile => tr("statusbar-problems-empty-file"),
                ProblemsScope::Workspace => tr("statusbar-problems-empty-workspace"),
            }
        };
        writer.text_styled(root.child(2), context.styles.text.dim, &empty_msg);
        return;
    }

    let mut row_idx = 0_u64;
    for (file_path, file_items) in grouped {
        let collapsed = state.is_collapsed(file_path);
        let group_node = root.child(100 + row_idx);
        row_idx += 1;
        emit_file_group_row(
            writer,
            context,
            group_node,
            file_path,
            &file_items,
            collapsed,
            action_route,
        );
        if collapsed {
            continue;
        }
        for item in file_items {
            emit_problem_row(
                writer,
                context,
                root.child(100 + row_idx),
                item,
                quick_fix_route,
            );
            row_idx += 1;
        }
    }
}

/// Emits the Problems filter bar using `kpui::kit::FilterChipBar` plus scope and tree controls.
fn emit_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &ProblemsPanelState,
    counts: ProblemsSeverityCounts,
    action_route: Option<Route<u64>>,
) {
    let err_label = tr("cmd-problems-errors");
    let warn_label = tr("cmd-problems-warnings");
    let info_label = tr("cmd-problems-info");
    let clear_label = tr("cmd-problems-clear");

    let mut err_chip = FilterChip::new(err_label.clone())
        .with_count(counts.errors)
        .with_active(state.show_errors)
        .with_leading_icon(IconId::ErrorCircle)
        .with_a11y_label(format!("{err_label} ({})", counts.errors));
    let mut warn_chip = FilterChip::new(warn_label.clone())
        .with_count(counts.warnings)
        .with_active(state.show_warnings)
        .with_leading_icon(IconId::WarningTriangle)
        .with_a11y_label(format!("{warn_label} ({})", counts.warnings));
    let mut info_chip = FilterChip::new(info_label.clone())
        .with_count(counts.info)
        .with_active(state.show_info)
        .with_leading_icon(IconId::Info)
        .with_a11y_label(format!("{info_label} ({})", counts.info));

    if let Some(route) = action_route {
        err_chip = err_chip.with_action(route.bind(ACTION_TOGGLE_ERRORS));
        warn_chip = warn_chip.with_action(route.bind(ACTION_TOGGLE_WARNINGS));
        info_chip = info_chip.with_action(route.bind(ACTION_TOGGLE_INFO));
    }

    let mut config = FilterChipBarConfig::new(vec![err_chip, warn_chip, info_chip])
        .with_a11y_label(tr("common-panel-problems"));
    if state.has_active_severity_filter()
        && let Some(route) = action_route
    {
        config = config
            .with_clear_action(clear_label.clone(), route.bind(ACTION_CLEAR_FILTERS))
            .with_clear_a11y_label(clear_label);
    }

    let diff_styles = &context.styles.shell.git_diff;
    let chip_styles = FilterChipBarStyles::uniform(context.styles.shell.frame.fit_row)
        .with_chip(diff_styles.log_chip)
        .with_active_chip(diff_styles.log_chip_active)
        .with_disabled_chip(diff_styles.log_chip)
        .with_label(context.styles.text.muted)
        .with_active_label(context.styles.text.body)
        .with_count(context.styles.text.dim)
        .with_active_count(context.styles.text.accent)
        .with_icon(context.styles.text.muted)
        .with_active_icon(context.styles.text.accent)
        .with_clear_button(diff_styles.log_chip)
        .with_clear_label(context.styles.text.accent);

    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        FilterChipBar::new(config).emit(writer, node.child(1), chip_styles);
        writer.begin_container(node.child(2), context.styles.shell.frame.spacer);
        writer.end();
        if let Some(route) = action_route {
            emit_scope_and_tree_controls(writer, context, node, state, route);
        }
    });
}

/// Emits the `Current File` / `Project` scope toggle chips plus `Expand All` / `Collapse All`.
fn emit_scope_and_tree_controls(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &ProblemsPanelState,
    route: Route<u64>,
) {
    let diff_styles = &context.styles.shell.git_diff;
    let cur_lbl = tr("terminal-bottom-current-file");
    let proj_lbl = tr("terminal-bottom-project");
    let cur_active = state.scope == ProblemsScope::CurrentFile;
    text_button(
        writer,
        node.child(3),
        if cur_active { diff_styles.log_chip_active } else { diff_styles.log_chip },
        &cur_lbl,
        if cur_active { context.styles.text.body } else { context.styles.text.muted },
        route.bind(ACTION_SCOPE_CURRENT),
    );
    text_button(
        writer,
        node.child(4),
        if cur_active { diff_styles.log_chip } else { diff_styles.log_chip_active },
        &proj_lbl,
        if cur_active { context.styles.text.muted } else { context.styles.text.body },
        route.bind(ACTION_SCOPE_PROJECT),
    );
    let expand_lbl = tr("cmd-problems-expand-all");
    let collapse_lbl = tr("cmd-problems-collapse-all");
    icon_button_a11y(
        writer,
        node.child(5),
        context.styles.shell.controls.icon_button,
        KodeIcon::ExpandAll,
        context.styles.text.muted,
        route.bind(ACTION_EXPAND_ALL),
        (SemanticRole::Button, &expand_lbl),
    );
    icon_button_a11y(
        writer,
        node.child(6),
        context.styles.shell.controls.icon_button,
        KodeIcon::CollapseAll,
        context.styles.text.muted,
        route.bind(ACTION_COLLAPSE_ALL),
        (SemanticRole::Button, &collapse_lbl),
    );
}

/// Emits one collapsible file-group row with chevron, colored file icon, path, and count badges.
fn emit_file_group_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    file_path: &str,
    file_items: &[&ProblemItemView],
    collapsed: bool,
    action_route: Option<Route<u64>>,
) {
    let (basename, dir) = split_display_path(file_path, context.workspace_root);
    let counts = ProblemsSeverityCounts::from_refs(file_items);
    let chevron = if collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let (file_icon_src, file_icon_style) = resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        basename,
        EntryKind::File,
    );
    let a11y_label = format!(
        "{basename} ({})",
        file_items.len()
    );
    writer.begin_container(node, context.styles.shell.dock.tree_row);
    if let Some(route) = action_route {
        let path_id = context.intern(file_path);
        writer.on_click(route.bind(ACTION_TOGGLE_FILE_BASE | path_id));
    }
    writer.a11y(SemanticRole::TreeItem, &a11y_label);
    writer.a11y_expand_state(if collapsed {
        SemanticExpandState::Collapsed
    } else {
        SemanticExpandState::Expanded
    });
    writer.icon_source(node.child(1), chevron.source(), context.styles.text.muted);
    writer.icon_source(node.child(2), file_icon_src, file_icon_style);
    writer.text_styled(node.child(3), context.styles.text.body, basename);
    if !dir.is_empty() {
        let dir_label = format!("  {dir}");
        writer.text_styled(node.child(4), context.styles.text.dim, &dir_label);
    }
    writer.begin_container(node.child(5), context.styles.shell.frame.spacer);
    writer.end();
    emit_count_badges(writer, context, node.child(6), counts);
    writer.end();
}

/// Emits compact colored Error / Warning / Info count badges for one file group.
fn emit_count_badges(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    counts: ProblemsSeverityCounts,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        if counts.errors > 0 {
            let label = format!("{}", counts.errors);
            emit_single_badge(
                writer,
                node.child(1),
                KodeIcon::ErrorCircle,
                context.styles.text.error,
                &label,
                context.styles.shell.frame.fit_row,
            );
        }
        if counts.warnings > 0 {
            let label = format!("{}", counts.warnings);
            emit_single_badge(
                writer,
                node.child(2),
                KodeIcon::WarningTriangle,
                context.styles.text.warn,
                &label,
                context.styles.shell.frame.fit_row,
            );
        }
        if counts.info > 0 {
            let label = format!("{}", counts.info);
            emit_single_badge(
                writer,
                node.child(3),
                KodeIcon::Info,
                context.styles.text.accent,
                &label,
                context.styles.shell.frame.fit_row,
            );
        }
    });
}

fn emit_single_badge(
    writer: &mut SlotWriter,
    node: NodeKey,
    icon: KodeIcon,
    style: StyleId,
    label: &str,
    row_style: StyleId,
) {
    writer.container(node, row_style, |writer| {
        writer.icon_source(node.child(1), icon.source(), style);
        writer.text_styled(node.child(2), style, label);
    });
}

/// Emits one diagnostic child row with severity icon, message, source/code chip, and `:line:col`.
fn emit_problem_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: &ProblemItemView,
    quick_fix_route: Option<Route<u64>>,
) {
    let sev_style = severity_style(context, item.severity);
    let single_line = collapse_diagnostic_message(&item.message);
    let badge = format_source_code_badge(item.source.as_deref(), item.code.as_deref());
    let loc_label = format!(":{}:{}", item.line, item.column);
    let a11y_label = match &badge {
        Some(code) => format!("{single_line} [{code}] {loc_label}"),
        None => format!("{single_line} {loc_label}"),
    };
    let loc_id = context.intern_location(&item.path, item.line, item.column);
    let jump_action = context.routes.open_location.bind(loc_id);

    writer.begin_container(node, context.styles.shell.dock.tree_row);
    writer.on_click(jump_action);
    writer.a11y(SemanticRole::ListItem, &a11y_label);
    // Indent child diagnostic rows cleanly under their parent file group header.
    writer.text_static(node.child(1), context.styles.text.dim, "    ");
    writer.icon_source(
        node.child(2),
        severity_icon(item.severity).source(),
        sev_style,
    );
    writer.text_styled(node.child(3), context.styles.text.body, &single_line);
    if let Some(code_text) = badge {
        let chip_label = format!(" {code_text} ");
        writer.text_styled(node.child(4), context.styles.text.dim, &chip_label);
    }
    writer.begin_container(node.child(5), context.styles.shell.frame.spacer);
    writer.end();
    writer.text_styled(node.child(6), context.styles.text.dim, &loc_label);
    if let Some(route) = quick_fix_route {
        writer.begin_container(node.child(7), context.styles.shell.git_diff.log_chip);
        writer.on_click(route.bind(loc_id));
        let quick_fix = tr("statusbar-problems-quick-fix");
        writer.text_styled(
            node.child(7).child(1),
            context.styles.text.inherit_sm,
            &quick_fix,
        );
        writer.end();
    }
    writer.end();
}
