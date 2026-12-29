// @author kongweiguang
#![deny(unsafe_code)]

//! Editor UIA naming and bounded accessibility text projection helpers.

use kpui::prelude::{SemanticRole, SlotWriter};

use super::split::SplitPaneProps;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::EditorLineView;

/// Returns the active document title for UIA `Document` naming without concatenating code text.
pub(crate) fn editor_document_name(context: &RenderContext<'_>) -> String {
    context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .map(|tab| tab.label.clone())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| crate::workbench_app::i18n::tr("editor-a11y-pane"))
}

/// Returns the base accessible document title for one split pane from its active tab or path.
fn split_pane_base_name(pane: &SplitPaneProps<'_>) -> String {
    pane.tabs
        .iter()
        .find(|tab| tab.active)
        .map(|tab| tab.label.clone())
        .filter(|label| !label.is_empty())
        .or_else(|| {
            let name = std::path::Path::new(pane.active_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(pane.active_path);
            (!name.is_empty()).then(|| name.to_owned())
        })
        .unwrap_or_else(|| crate::workbench_app::i18n::tr("editor-a11y-pane"))
}

/// Returns distinct accessible `Document` names for primary and secondary split panes.
///
/// When both panes display the same file name, appends a 1-based pane suffix so UIA clients can
/// distinguish each pane unambiguously while preserving plain file names for distinct files.
pub(crate) fn split_pane_document_names(
    primary: &SplitPaneProps<'_>,
    secondary: &SplitPaneProps<'_>,
) -> (String, String) {
    let first = split_pane_base_name(primary);
    let second = split_pane_base_name(secondary);
    if first == second {
        (
            format!("{first} (Pane {})", primary.pane_id.saturating_add(1)),
            format!("{second} (Pane {})", secondary.pane_id.saturating_add(1)),
        )
    } else {
        (first, second)
    }
}

/// Attaches UIA `Document` role, accessible name, and bounded text value to a split pane surface.
pub(crate) fn emit_split_pane_document_a11y(
    writer: &mut SlotWriter,
    pane: &SplitPaneProps<'_>,
    doc_name: &str,
) {
    writer.a11y(SemanticRole::Document, doc_name);
    if pane.has_document && pane.error.is_none() {
        let preview = collect_editor_a11y_value(pane.lines);
        if !preview.is_empty() {
            writer.a11y_value(&preview);
        }
    }
}

/// Joins visible editor lines into a bounded UTF-8 snapshot for UIA `Value`/`Text` patterns.
pub(crate) fn collect_editor_a11y_value(lines: &[EditorLineView]) -> String {
    const MAX_EDITOR_A11Y_BYTES: usize = 16 * 1024;
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        let sep = usize::from(idx > 0);
        if out.len() + sep + line.text.len() > MAX_EDITOR_A11Y_BYTES {
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&line.text);
    }
    out
}
