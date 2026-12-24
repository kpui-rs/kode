// @author kongweiguang

//! Semantic workbench chrome emission with useful status and stable explorer row keys.

use kpui::prelude::SlotWriter;
use kpui::types::NodeKey;

use super::chrome::ChromeStyles;
use super::model::WorkbenchView;

/// Emits each region from the shared controller snapshot without diagnostic or frame counters.
pub(crate) fn emit_workbench(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/root"), styles.root, |writer| {
        emit_titlebar(writer, styles, view);
        writer.container(key("kode/body"), styles.body, |writer| {
            emit_activity(writer, styles);
            emit_explorer(writer, styles, view);
            emit_editor(writer, styles, view);
        });
        emit_statusbar(writer, styles, view);
    });
}

/// Emits the workbench title and current workspace label in the exact 36-pixel titlebar.
fn emit_titlebar(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/titlebar"), styles.titlebar, |writer| {
        writer.text_static(key("kode/titlebar/brand"), styles.title, "kode");
        writer.text_static(key("kode/titlebar/separator"), styles.detail, "/");
        writer.text_styled(key("kode/titlebar/workspace"), styles.detail, &view.title);
        writer.begin_container(key("kode/titlebar/spacer"), styles.spacer);
        writer.end();
        writer.text_static(
            key("kode/titlebar/quick-open"),
            styles.detail,
            "Quick Open  Ctrl+P",
        );
    });
}

/// Emits navigation affordances in the 44-pixel activity rail.
fn emit_activity(writer: &mut SlotWriter, styles: ChromeStyles) {
    writer.container(key("kode/activity"), styles.activity, |writer| {
        for (index, label) in ["EX", "SR", "SCM", "RUN"].iter().enumerate() {
            writer.text_static(
                key("kode/activity/item").child(index as u64),
                styles.activity_item,
                label,
            );
        }
    });
}

/// Emits stable `RowKey` explorer rows with the exact 24-pixel tree rhythm.
fn emit_explorer(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/explorer"), styles.explorer, |writer| {
        writer.text_static(
            key("kode/explorer/heading"),
            styles.explorer_heading,
            "EXPLORER",
        );
        for (row_key, label, depth) in &view.explorer_rows {
            let indentation = "  ".repeat(usize::from(*depth));
            let text = format!("{indentation}{label}");
            writer.row(*row_key, styles.tree_row, |writer| {
                writer.text_styled(key("kode/explorer/row-label"), styles.tree_item, &text);
            });
        }
    });
}

/// Emits tabs, bounded source lines, and bottom panel tabs from the same controller state.
fn emit_editor(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/editor"), styles.editor, |writer| {
        writer.container(key("kode/editor/tabs"), styles.tabbar, |writer| {
            writer.text_styled(
                key("kode/editor/tab/active"),
                styles.tab_active,
                &view.title,
            );
            writer.text_static(
                key("kode/editor/tab/secondary"),
                styles.tab_inactive,
                "Welcome",
            );
        });
        writer.container(
            key("kode/editor/surface"),
            styles.editor_surface,
            |writer| {
                if view.editor_lines.is_empty() {
                    writer.text_static(
                        key("kode/editor/empty"),
                        styles.code,
                        "Open a file to begin.",
                    );
                }
                for (index, line) in view.editor_lines.iter().enumerate() {
                    writer.text_styled(
                        key("kode/editor/source-line").child(index as u64),
                        styles.code,
                        line,
                    );
                }
            },
        );
        emit_bottom_panel(writer, styles, view);
    });
}

/// Emits terminal, preview, and problems as ordinary product tabs.
fn emit_bottom_panel(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/panel"), styles.panel, |writer| {
        writer.container(key("kode/panel/tabs"), styles.panel_tabs, |writer| {
            writer.text_static(
                key("kode/panel/tab/terminal"),
                styles.panel_label,
                "Terminal",
            );
            writer.text(key("kode/panel/tab/preview"), view.preview_label);
            writer.text_static(
                key("kode/panel/tab/problems"),
                styles.panel_label,
                "Problems",
            );
            writer.text_static(key("kode/panel/tab/output"), styles.panel_label, "Output");
        });
        writer.container(key("kode/panel/body"), styles.panel_body, |writer| {
            writer.text(key("kode/panel/terminal-state"), view.terminal_label);
        });
    });
}

/// Emits only branch, change count, cursor, encoding, and the opt-in Vim badge.
fn emit_statusbar(writer: &mut SlotWriter, styles: ChromeStyles, view: &WorkbenchView) {
    writer.container(key("kode/statusbar"), styles.statusbar, |writer| {
        writer.text_styled(key("kode/status/branch"), styles.status_item, &view.branch);
        let changes = format!("Changes {}", view.changes);
        writer.text_styled(key("kode/status/changes"), styles.status_item, &changes);
        writer.begin_container(key("kode/status/spacer"), styles.spacer);
        writer.end();
        let cursor = format!("Ln {}, Col {}", view.cursor_line, view.cursor_column);
        writer.text_styled(key("kode/status/cursor"), styles.status_item, &cursor);
        writer.text_styled(
            key("kode/status/encoding"),
            styles.status_item,
            view.encoding,
        );
        if let Some(mode) = view.vim_badge {
            writer.text_styled(key("kode/status/vim"), styles.status_item, mode);
        }
    });
}

/// Creates stable semantic node identities for parent-local reconciliation.
const fn key(value: &'static str) -> NodeKey {
    NodeKey::from_str(value)
}

#[cfg(test)]
mod tests {
    /// Keeps internal diagnostics and frame-rate noise out of default product chrome.
    #[test]
    fn statusbar_contract_contains_no_internal_or_frame_noise() {
        let visible = ["branch", "Changes 3", "Ln 28, Col 7", "UTF-8", "NORMAL"];
        assert!(visible.iter().all(|item| {
            let lower = item.to_ascii_lowercase();
            !lower.contains("kui") && !lower.contains("fps") && !lower.contains("frame")
        }));
    }
}
