// @author kongweiguang
#![deny(unsafe_code)]

//! Problems bottom-dock panel (`Alt+6`) with Current File/Workspace scope, severity & text filters, and Quick Fix.

use std::collections::BTreeMap;

use kode_core::i18n::ArgValue;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::lsp::ProblemItemView;

/// Scope mode of the Problems panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProblemsScope {
    #[default]
    CurrentFile,
    Workspace,
}

/// Filterable UI state for the Problems panel (`Alt+6`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProblemsPanelState {
    pub(crate) scope: ProblemsScope,
    pub(crate) show_errors: bool,
    pub(crate) show_warnings: bool,
    pub(crate) show_info: bool,
    pub(crate) filter_text: String,
}

impl ProblemsPanelState {
    /// Creates a default state displaying all severities in Current File scope.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            scope: ProblemsScope::CurrentFile,
            show_errors: true,
            show_warnings: true,
            show_info: true,
            filter_text: String::new(),
        }
    }

    /// Filters and groups diagnostic rows by file path.
    #[must_use]
    pub(crate) fn group_items<'a>(
        &self,
        items: &'a [ProblemItemView],
    ) -> BTreeMap<&'a str, Vec<&'a ProblemItemView>> {
        let needle = self.filter_text.trim().to_ascii_lowercase();
        let mut grouped: BTreeMap<&'a str, Vec<&'a ProblemItemView>> = BTreeMap::new();
        for item in items {
            if item.is_error && !self.show_errors {
                continue;
            }
            if !item.is_error && !self.show_warnings {
                continue;
            }
            if !needle.is_empty()
                && !item.message.to_ascii_lowercase().contains(&needle)
                && !item.path.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            grouped.entry(item.path.as_str()).or_default().push(item);
        }
        grouped
    }
}

/// Emits the Problems panel toolbar, clickable scope pills, empty state, and grouped rows.
pub(crate) fn emit_problems_panel(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &ProblemsPanelState,
    items: &[ProblemItemView],
    quick_fix_action: Option<BoundAction>,
) {
    use crate::workbench_app::emit::common::command_action;
    use crate::workbench_app::messages::Command;

    let root = key("kode/bottom/problems");
    let grouped = state.group_items(items);
    writer.container(root, context.styles.shell.dock.body, |writer| {
        let bar = root.child(1);
        writer.container(bar, context.styles.shell.frame.topbar_group, |writer| {
            let current_active = state.scope == ProblemsScope::CurrentFile;
            let cur_style = if current_active {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            };
            let ws_style = if !current_active {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            };
            let current_label = tr("statusbar-problems-current");
            let workspace_label = tr("statusbar-problems-workspace");
            writer.begin_container(bar.child(1), context.styles.shell.git_diff.log_chip);
            writer.on_click(command_action(context, Command::ProblemsCurrent));
            writer.a11y(SemanticRole::ToggleButton, &current_label);
            writer.text_styled(bar.child(1).child(1), cur_style, &current_label);
            writer.end();
            writer.begin_container(bar.child(2), context.styles.shell.git_diff.log_chip);
            writer.on_click(command_action(context, Command::ProblemsProject));
            writer.a11y(SemanticRole::ToggleButton, &workspace_label);
            writer.text_styled(bar.child(2).child(1), ws_style, &workspace_label);
            writer.end();
            let counts = tr_args(
                "statusbar-problems-counts",
                &[
                    ("files", ArgValue::Int(grouped.len() as i64)),
                    ("items", ArgValue::Int(items.len() as i64)),
                ],
            );
            writer.text_styled(bar.child(3), context.styles.text.dim, &counts);
        });
        if grouped.is_empty() {
            let empty_msg = match state.scope {
                ProblemsScope::CurrentFile => tr("statusbar-problems-empty-file"),
                ProblemsScope::Workspace => tr("statusbar-problems-empty-workspace"),
            };
            writer.text_styled(root.child(2), context.styles.text.dim, &empty_msg);
            return;
        }
        let mut row_idx = 0_u64;
        for (file_path, file_items) in grouped {
            let group_node = root.child(100 + row_idx);
            row_idx += 1;
            let header = format!("{file_path} ({})", file_items.len());
            writer.text_styled(group_node, context.styles.text.body, &header);
            for item in file_items {
                emit_problem_row(
                    writer,
                    context,
                    root.child(100 + row_idx),
                    item,
                    quick_fix_action,
                );
                row_idx += 1;
            }
        }
    });
}

fn emit_problem_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: &ProblemItemView,
    quick_fix_action: Option<BoundAction>,
) {
    let sev_style = if item.is_error {
        context.styles.text.error
    } else {
        context.styles.text.warn
    };
    let line_text = format!(":{}:{}  {}", item.line, item.column, item.message);
    writer.begin_container(node, context.styles.shell.dock.tree_row);
    writer.on_click(context.routes.open_location.bind(context.intern_location(
        &item.path,
        item.line,
        item.column,
    )));
    writer.a11y(SemanticRole::ListItem, &line_text);
    writer.text_styled(node.child(1), sev_style, if item.is_error { "⊘" } else { "△" });
    writer.text_styled(node.child(2), context.styles.text.body, &line_text);
    if let Some(action) = quick_fix_action {
        writer.begin_container(node.child(3), context.styles.shell.git_diff.log_chip);
        writer.on_click(action);
        let quick_fix = tr("statusbar-problems-quick-fix");
        writer.text_styled(node.child(3).child(1), context.styles.text.inherit_sm, &quick_fix);
        writer.end();
    }
    writer.end();
}
