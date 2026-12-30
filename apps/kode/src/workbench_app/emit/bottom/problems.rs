// @author kongweiguang
#![deny(unsafe_code)]

//! Problems bottom-dock panel (`Alt+6`) state, filtering, grouping, action codec, and re-exports.

mod render;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use kpui::prelude::{Route, SlotWriter, StyleId};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;

/// Encoded action payloads multiplexed through `W9Msg::ProblemsAction(u64)`.
pub(crate) const ACTION_TOGGLE_ERRORS: u64 = 1;
pub(crate) const ACTION_TOGGLE_WARNINGS: u64 = 2;
pub(crate) const ACTION_TOGGLE_INFO: u64 = 3;
pub(crate) const ACTION_CLEAR_FILTERS: u64 = 4;
pub(crate) const ACTION_SCOPE_CURRENT: u64 = 5;
pub(crate) const ACTION_SCOPE_PROJECT: u64 = 6;
pub(crate) const ACTION_EXPAND_ALL: u64 = 7;
pub(crate) const ACTION_COLLAPSE_ALL: u64 = 8;
/// High-bit tag combined with an interned `path_id` to toggle collapse state for one file group.
pub(crate) const ACTION_TOGGLE_FILE_BASE: u64 = 1 << 60;

/// Scope mode of the Problems panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProblemsScope {
    #[default]
    CurrentFile,
    Workspace,
}

/// Aggregated severity counts for filter chips and per-file group badges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProblemsSeverityCounts {
    pub(crate) errors: usize,
    pub(crate) warnings: usize,
    pub(crate) info: usize,
}

impl ProblemsSeverityCounts {
    /// Tally severities from a slice of problem items (Info and Hint share the Info bucket).
    #[must_use]
    pub(crate) fn from_items(items: &[ProblemItemView]) -> Self {
        let mut counts = Self::default();
        for item in items {
            counts.add(item.severity);
        }
        counts
    }

    /// Tally severities from a slice of borrowed problem items (used per file group).
    #[must_use]
    pub(crate) fn from_refs(items: &[&ProblemItemView]) -> Self {
        let mut counts = Self::default();
        for item in items {
            counts.add(item.severity);
        }
        counts
    }

    fn add(&mut self, severity: DiagnosticSeverityKind) {
        match severity {
            DiagnosticSeverityKind::Error => self.errors += 1,
            DiagnosticSeverityKind::Warning => self.warnings += 1,
            DiagnosticSeverityKind::Info | DiagnosticSeverityKind::Hint => self.info += 1,
        }
    }
}

/// Filterable UI state for the Problems panel (`Alt+6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemsPanelState {
    pub(crate) scope: ProblemsScope,
    pub(crate) show_errors: bool,
    pub(crate) show_warnings: bool,
    pub(crate) show_info: bool,
    pub(crate) filter_text: String,
    pub(crate) collapsed_files: BTreeSet<String>,
}

impl Default for ProblemsPanelState {
    /// Defaults to all severities visible and all file groups expanded in Current File scope.
    fn default() -> Self {
        Self::new()
    }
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
            collapsed_files: BTreeSet::new(),
        }
    }

    /// Returns total Errors / Warnings / Info counts across `items` ignoring chip toggles.
    #[must_use]
    pub(crate) fn counts(&self, items: &[ProblemItemView]) -> ProblemsSeverityCounts {
        ProblemsSeverityCounts::from_items(items)
    }

    /// Returns `true` when any severity chip has been turned off by the user.
    #[must_use]
    pub(crate) const fn has_active_severity_filter(&self) -> bool {
        !self.show_errors || !self.show_warnings || !self.show_info
    }

    /// Restores all three severity filter chips to visible.
    pub(crate) fn clear_severity_filters(&mut self) {
        self.show_errors = true;
        self.show_warnings = true;
        self.show_info = true;
    }

    /// Returns whether `file_path`'s group header is currently collapsed.
    #[must_use]
    pub(crate) fn is_collapsed(&self, file_path: &str) -> bool {
        self.collapsed_files.contains(file_path)
    }

    /// Toggles collapse state for one file group header.
    pub(crate) fn toggle_file(&mut self, file_path: &str) {
        if !self.collapsed_files.remove(file_path) {
            self.collapsed_files.insert(file_path.to_owned());
        }
    }

    /// Expands every file group header.
    pub(crate) fn expand_all(&mut self) {
        self.collapsed_files.clear();
    }

    /// Collapses every file group currently present in `items`.
    pub(crate) fn collapse_all(&mut self, items: &[ProblemItemView]) {
        self.collapsed_files.clear();
        for item in items {
            self.collapsed_files.insert(item.path.clone());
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
    let base_slice = full_path.rsplit(['/', '\\']).next().unwrap_or(full_path);
    if let Some((dir, _base)) = rel.rsplit_once('/') {
        (base_slice, dir.to_owned())
    } else {
        (base_slice, String::new())
    }
}

/// Emits grouped Problems rows cleanly inside the parent dock body.
///
/// Pass `show_scope_toggles = false` when the enclosing dock header already displays the
/// `Current File | Project` tabs so the toolbar avoids repeating scope controls.
pub(crate) fn emit_problems_panel(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &ProblemsPanelState,
    items: &[ProblemItemView],
    quick_fix_route: Option<Route<u64>>,
    show_scope_toggles: bool,
) {
    render::emit_problems_panel_with_actions(
        writer,
        context,
        state,
        items,
        quick_fix_route,
        Some(context.routes.lsp_w9.problems_action),
        show_scope_toggles,
    );
}

/// Maps diagnostic severity onto crisp vector icons matching the header count semantics.
pub(super) const fn severity_icon(severity: DiagnosticSeverityKind) -> KodeIcon {
    match severity {
        DiagnosticSeverityKind::Error => KodeIcon::ErrorCircle,
        DiagnosticSeverityKind::Warning => KodeIcon::WarningTriangle,
        DiagnosticSeverityKind::Info | DiagnosticSeverityKind::Hint => KodeIcon::Info,
    }
}

/// Maps diagnostic severity onto the matching theme foreground style.
pub(super) const fn severity_style(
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
pub(crate) fn collapse_diagnostic_message(raw: &str) -> String {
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
