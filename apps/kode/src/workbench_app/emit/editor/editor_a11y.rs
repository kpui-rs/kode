// @author kongweiguang
#![deny(unsafe_code)]

//! Editor UIA naming and bounded accessibility text projection helpers.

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
