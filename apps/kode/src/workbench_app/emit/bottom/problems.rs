// @author kongweiguang
#![deny(unsafe_code)]

//! Problems bottom-dock panel (`Alt+6`) with Current File/Workspace scope, severity & text filters,
//! subdirectory-safe jump paths, and per-row Quick Fix button.

use std::collections::BTreeMap;

use kpui::prelude::{NodeKey, Route, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::i18n::tr;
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

    /// Filters and groups diagnostic rows by full normalized relative file path.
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

/// Splits a file path into `(basename, optional_parent_dir)` for crisp header display.
#[must_use]
pub(crate) fn split_display_path<'a>(full_path: &'a str, workspace_root: &str) -> (&'a str, String) {
    let clean_root = kode_core::strip_verbatim_prefix(workspace_root);
    let clean_full = kode_core::strip_verbatim_prefix(full_path);
    let norm_root = clean_root
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_owned();
    let normalized = clean_full.replace('\\', "/");
    let rel = if !norm_root.is_empty() {
        let prefix = format!("{norm_root}/");
        if normalized.len() >= prefix.len()
            && normalized.is_char_boundary(prefix.len())
            && normalized[..prefix.len()].eq_ignore_ascii_case(&prefix)
        {
            normalized[prefix.len()..].to_owned()
        } else {
            normalized
        }
    } else {
        normalized
    };
    if let Some((dir, _base)) = rel.rsplit_once('/') {
        let base_slice = full_path.rsplit(['/', '\\']).next().unwrap_or(full_path);
        (base_slice, dir.to_owned())
    } else {
        let base_slice = full_path.rsplit(['/', '\\']).next().unwrap_or(full_path);
        (base_slice, String::new())
    }
}

/// Emits grouped Problems rows cleanly inside the parent bottom-dock body (no duplicate header).
pub(crate) fn emit_problems_panel(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &ProblemsPanelState,
    items: &[ProblemItemView],
    quick_fix_route: Option<Route<u64>>,
) {
    let root = key("kode/bottom/problems");
    let grouped = state.group_items(items);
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
        let (basename, dir) = split_display_path(file_path, context.workspace_root);
        let count_label = format!("{basename} ({})", file_items.len());
        writer.container(group_node, context.styles.shell.frame.fit_row, |writer| {
            writer.text_styled(group_node.child(1), context.styles.text.body, &count_label);
            if !dir.is_empty() {
                let dir_label = format!("  {dir}");
                writer.text_styled(group_node.child(2), context.styles.text.dim, &dir_label);
            }
        });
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

fn emit_problem_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: &ProblemItemView,
    quick_fix_route: Option<Route<u64>>,
) {
    let sev_style = if item.is_error {
        context.styles.text.error
    } else {
        context.styles.text.warn
    };
    let single_line = collapse_diagnostic_message(&item.message);
    let line_text = format!(":{}:{}  {single_line}", item.line, item.column);
    // Keep the full relative/normalized path for navigation so subdirectory files jump accurately.
    let loc_id = context.intern_location(&item.path, item.line, item.column);
    let jump_action = context.routes.open_location.bind(loc_id);
    writer.begin_container(node, context.styles.shell.dock.tree_row);
    writer.on_click(jump_action);
    writer.a11y(SemanticRole::ListItem, &line_text);
    writer.icon_source(
        node.child(1),
        severity_icon(item.is_error).source(),
        sev_style,
    );
    writer.text_styled(node.child(2), context.styles.text.body, &line_text);
    if let Some(route) = quick_fix_route {
        writer.begin_container(node.child(3), context.styles.shell.git_diff.log_chip);
        writer.on_click(route.bind(loc_id));
        let quick_fix = tr("statusbar-problems-quick-fix");
        writer.text_styled(
            node.child(3).child(1),
            context.styles.text.inherit_sm,
            &quick_fix,
        );
        writer.end();
    }
    writer.end();
}

/// Maps diagnostic severity onto the matching crisp vector icon used by the statusbar.
const fn severity_icon(is_error: bool) -> KodeIcon {
    if is_error {
        KodeIcon::ErrorCircle
    } else {
        KodeIcon::WarningTriangle
    }
}

/// Flattens multi-line LSP diagnostic messages onto one clean line so rows never overflow.
fn collapse_diagnostic_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(180));
    for word in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() >= 180 {
            out.push('…');
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{collapse_diagnostic_message, split_display_path};

    #[test]
    fn collapses_multiline_diagnostic_message_onto_single_line() {
        let flat = collapse_diagnostic_message("mismatched types\n  expected `i32`, found `&str`");
        assert_eq!(flat, "mismatched types expected `i32`, found `&str`");
        assert!(!flat.contains('\n'));
    }

    #[test]
    fn splits_subdirectory_path_into_basename_and_dimmed_dir() {
        let (base, dir) = split_display_path("C:/repo/src/sub/demo.rs", "C:/repo");
        assert_eq!(base, "demo.rs");
        assert_eq!(dir, "src/sub");
        let (base_v, dir_v) = split_display_path(r"\\?\C:\repo\src\sub\demo.rs", r"\\?\C:\repo");
        assert_eq!(base_v, "demo.rs");
        assert_eq!(dir_v, "src/sub");
        let (base_m, dir_m) = split_display_path(r"C:\repo\src\demo.rs", r"\\?\C:\repo");
        assert_eq!(base_m, "demo.rs");
        assert_eq!(dir_m, "src");
        let (base_s, dir_s) = split_display_path("//?/C:/repo/src/broken.rs", r"\\?\C:\repo");
        assert_eq!(base_s, "broken.rs");
        assert_eq!(dir_s, "src");
    }

    #[test]
    fn maps_problem_severity_to_vector_icons() {
        assert_eq!(super::severity_icon(true), crate::icons::KodeIcon::ErrorCircle);
        assert_eq!(super::severity_icon(false), crate::icons::KodeIcon::WarningTriangle);
    }
}
