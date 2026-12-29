// @author kongweiguang
#![deny(unsafe_code)]

//! Problems bottom-dock panel (`Alt+6`) with Current File/Workspace scope, severity & text filters,
//! subdirectory-safe jump paths, and per-row Quick Fix button.

use std::collections::BTreeMap;

use kpui::prelude::{NodeKey, Route, SemanticRole, SlotWriter, StyleId};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;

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
            match item.severity {
                DiagnosticSeverityKind::Error if !self.show_errors => continue,
                DiagnosticSeverityKind::Warning if !self.show_warnings => continue,
                DiagnosticSeverityKind::Info | DiagnosticSeverityKind::Hint if !self.show_info => {
                    continue;
                }
                _ => {}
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
    let sev_style = severity_style(context, item.severity);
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
        severity_icon(item.severity).source(),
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

/// Maps diagnostic severity onto crisp vector icons matching the header count semantics.
const fn severity_icon(severity: DiagnosticSeverityKind) -> KodeIcon {
    match severity {
        DiagnosticSeverityKind::Error => KodeIcon::ErrorCircle,
        DiagnosticSeverityKind::Warning => KodeIcon::WarningTriangle,
        DiagnosticSeverityKind::Info | DiagnosticSeverityKind::Hint => KodeIcon::Info,
    }
}

/// Maps diagnostic severity onto the matching theme foreground style.
const fn severity_style(
    context: &RenderContext<'_>,
    severity: DiagnosticSeverityKind,
) -> StyleId {
    match severity {
        DiagnosticSeverityKind::Error => context.styles.text.error,
        DiagnosticSeverityKind::Warning => context.styles.text.warn,
        DiagnosticSeverityKind::Info => context.styles.text.accent,
        DiagnosticSeverityKind::Hint => context.styles.text.dim,
    }
}

/// Minimum byte length before substring containment treats a secondary clause as redundant.
const DEDUP_CONTAIN_MIN_BYTES: usize = 12;

/// Flattens multi-line LSP diagnostic messages onto one clean line, dropping duplicate or
/// already-contained secondary clauses so rows never repeat text or overflow.
fn collapse_diagnostic_message(raw: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    let mut kept_lower = String::new();
    for line in raw.lines() {
        let mut normalized = String::new();
        for word in line.split_whitespace() {
            if !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push_str(word);
        }
        if normalized.is_empty() {
            continue;
        }
        for (idx, part) in normalized.split("; ").enumerate() {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let deduped = collapse_exact_repeat(trimmed);
            let candidate_lower = deduped.to_ascii_lowercase();
            let is_duplicate = kept
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(deduped))
                || (candidate_lower.len() >= DEDUP_CONTAIN_MIN_BYTES
                    && kept_lower.contains(&candidate_lower));
            if is_duplicate {
                continue;
            }
            if !kept_lower.is_empty() {
                kept_lower.push(' ');
            }
            kept_lower.push_str(&candidate_lower);
            if idx > 0
                && let Some(last) = kept.last_mut()
            {
                last.push_str("; ");
                last.push_str(deduped);
            } else {
                kept.push(deduped.to_owned());
            }
        }
    }
    let mut out = String::with_capacity(kept_lower.len().min(180));
    for word in kept.iter().flat_map(|s| s.split_whitespace()) {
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

/// Collapses a single-line verbatim double paste (`"msg msg"`) back to `"msg"`.
fn collapse_exact_repeat(text: &str) -> &str {
    let bytes = text.as_bytes();
    if bytes.len() >= 3 && bytes.len() % 2 == 1 {
        let mid = bytes.len() / 2;
        if bytes[mid] == b' '
            && text.is_char_boundary(mid)
            && text[..mid].eq_ignore_ascii_case(&text[mid + 1..])
        {
            return &text[..mid];
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{
        DiagnosticSeverityKind, ProblemsPanelState, collapse_diagnostic_message,
        split_display_path,
    };
    use crate::icons::KodeIcon;
    use crate::workbench_app::lsp::ProblemItemView;

    #[test]
    fn collapses_multiline_diagnostic_message_onto_single_line() {
        let flat = collapse_diagnostic_message("mismatched types\n  expected `i32`, found `&str`");
        assert_eq!(flat, "mismatched types expected `i32`, found `&str`");
        assert!(!flat.contains('\n'));
    }

    #[test]
    fn deduplicates_identical_and_contained_secondary_diagnostic_text() {
        assert_eq!(
            collapse_diagnostic_message(
                "expected one of `!`, `(`, found `;`\nexpected one of `!`, `(`, found `;`"
            ),
            "expected one of `!`, `(`, found `;`"
        );
        assert_eq!(
            collapse_diagnostic_message(
                "Syntax Error: expected one of `!`, `(`, found `;`\nexpected one of `!`, `(`"
            ),
            "Syntax Error: expected one of `!`, `(`, found `;`"
        );
        assert_eq!(
            collapse_diagnostic_message(
                "expected one of `!`, `(`; expected one of `!`, `(`"
            ),
            "expected one of `!`, `(`"
        );
        assert_eq!(
            collapse_diagnostic_message(
                "expected one of `!`, `(` expected one of `!`, `(`"
            ),
            "expected one of `!`, `(`"
        );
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
    fn maps_problem_severity_to_distinct_vector_icons_and_filters_info() {
        assert_eq!(
            super::severity_icon(DiagnosticSeverityKind::Error),
            KodeIcon::ErrorCircle
        );
        assert_eq!(
            super::severity_icon(DiagnosticSeverityKind::Warning),
            KodeIcon::WarningTriangle
        );
        assert_eq!(
            super::severity_icon(DiagnosticSeverityKind::Info),
            KodeIcon::Info
        );
        assert_eq!(
            super::severity_icon(DiagnosticSeverityKind::Hint),
            KodeIcon::Info
        );

        let items = vec![
            ProblemItemView {
                path: "lib.rs".to_owned(),
                line: 1,
                column: 1,
                is_error: true,
                severity: DiagnosticSeverityKind::Error,
                message: "err".to_owned(),
            },
            ProblemItemView {
                path: "lib.rs".to_owned(),
                line: 2,
                column: 1,
                is_error: false,
                severity: DiagnosticSeverityKind::Warning,
                message: "warn".to_owned(),
            },
            ProblemItemView {
                path: "lib.rs".to_owned(),
                line: 3,
                column: 1,
                is_error: false,
                severity: DiagnosticSeverityKind::Info,
                message: "info".to_owned(),
            },
            ProblemItemView {
                path: "lib.rs".to_owned(),
                line: 4,
                column: 1,
                is_error: false,
                severity: DiagnosticSeverityKind::Hint,
                message: "hint".to_owned(),
            },
        ];
        let mut state = ProblemsPanelState::new();
        state.show_warnings = false;
        let without_warn = state.group_items(&items);
        let kept: Vec<_> = without_warn["lib.rs"].iter().map(|i| i.message.as_str()).collect();
        assert_eq!(kept, vec!["err", "info", "hint"]);

        state.show_info = false;
        let errors_only = state.group_items(&items);
        assert_eq!(errors_only["lib.rs"].len(), 1);
        assert_eq!(errors_only["lib.rs"][0].message, "err");
    }

    #[test]
    fn problems_summary_formats_singular_and_plural_counts() {
        use crate::workbench_app::i18n::{tr_args_in, tr_in};
        use kode_core::i18n::{ArgValue, LocaleId};

        let scope = tr_in(LocaleId::EnUs, "terminal-bottom-current-file");
        let fmt = |errors: i64, warnings: i64| {
            tr_args_in(
                LocaleId::EnUs,
                "common-problems-summary",
                &[
                    ("scope", ArgValue::Str(&scope)),
                    ("errors", ArgValue::Int(errors)),
                    ("warnings", ArgValue::Int(warnings)),
                ],
            )
        };
        assert_eq!(fmt(0, 1), "Current File · 0 errors · 1 warning");
        assert_eq!(fmt(1, 0), "Current File · 1 error · 0 warnings");
        assert_eq!(fmt(1, 1), "Current File · 1 error · 1 warning");
        assert_eq!(fmt(2, 2), "Current File · 2 errors · 2 warnings");

        let zh_scope = tr_in(LocaleId::ZhCn, "terminal-bottom-current-file");
        let zh = tr_args_in(
            LocaleId::ZhCn,
            "common-problems-summary",
            &[
                ("scope", ArgValue::Str(&zh_scope)),
                ("errors", ArgValue::Int(0)),
                ("warnings", ArgValue::Int(1)),
            ],
        );
        assert_eq!(zh, format!("{zh_scope} · 0 个错误 · 1 个警告"));
    }
}
