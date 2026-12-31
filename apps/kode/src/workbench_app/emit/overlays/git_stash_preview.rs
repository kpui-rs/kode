// @author kongweiguang
#![deny(unsafe_code)]

//! Compact diff-stat preview pane and inline destructive drop confirmation for the Unstash modal.

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    StashPreviewFile, StashPreviewState,
};
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};

/// Maximum changed-file rows displayed inside the compact Unstash preview pane.
const MAX_VISIBLE_PREVIEW_FILES: usize = 6;
/// Maximum diff snippet lines displayed inside the compact Unstash preview pane.
const MAX_VISIBLE_SNIPPET_LINES: usize = 6;

/// Emits the live changed-files and `+N/-M` diff preview pane for the selected stash.
pub(super) fn emit_preview_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    preview: &StashPreviewState,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_files_box, |writer| match preview {
        StashPreviewState::Idle => {}
        StashPreviewState::Loading { selector } => {
            let text = tr_args(
                "git-stash-modal-preview-loading",
                &[("selector", ArgValue::Str(selector))],
            );
            writer.text_styled(node.child(1), context.styles.text.dim, &text);
        }
        StashPreviewState::Failed { message, .. } => {
            writer.text_styled(node.child(1), context.styles.text.error, message);
        }
        StashPreviewState::Loaded {
            selector,
            files,
            total_added,
            total_deleted,
            snippet_lines,
            truncated_files,
        } => {
            emit_preview_header(
                writer,
                context,
                node.child(1),
                selector,
                files.len().saturating_add(*truncated_files),
                *total_added,
                *total_deleted,
            );
            if files.is_empty() {
                let empty = tr("git-stash-modal-preview-empty");
                writer.text_styled(node.child(2), context.styles.text.dim, &empty);
                return;
            }
            let shown = files.len().min(MAX_VISIBLE_PREVIEW_FILES);
            for (idx, file) in files[..shown].iter().enumerate() {
                emit_preview_file_row(writer, context, node.child(10 + idx as u64), file);
            }
            let hidden = files.len().saturating_sub(shown).saturating_add(*truncated_files);
            if hidden > 0 {
                let more = tr_args(
                    "git-stash-modal-preview-more",
                    &[("count", ArgValue::Int(hidden as i64))],
                );
                writer.text_styled(node.child(20), context.styles.text.dim, &more);
            }
            if !snippet_lines.is_empty() {
                emit_snippet_box(writer, context, node.child(30), snippet_lines);
            }
        }
    });
}

fn emit_preview_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    header: NodeKey,
    selector: &str,
    file_count: usize,
    total_added: usize,
    total_deleted: usize,
) {
    writer.container(header, context.styles.shell.frame.fit_row, |writer| {
        let title = tr_args(
            "git-stash-modal-preview-header",
            &[("selector", ArgValue::Str(selector))],
        );
        writer.text_styled(header.child(1), context.styles.text.muted, &title);
        spacer(writer, context, header.child(2));
        let files_badge = tr_args(
            "git-stash-modal-files",
            &[("count", ArgValue::Int(file_count as i64))],
        );
        writer.text_styled(header.child(3), context.styles.text.dim, &files_badge);
        if total_added > 0 {
            writer.text_styled(
                header.child(4),
                context.styles.text.git_a,
                &format!("+{total_added}"),
            );
        }
        if total_deleted > 0 {
            writer.text_styled(
                header.child(5),
                context.styles.text.git_d,
                &format!("-{total_deleted}"),
            );
        }
    });
}

fn emit_preview_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    file: &StashPreviewFile,
) {
    writer.container(row, context.styles.shell.frame.fit_row, |writer| {
        let (badge, badge_style) = if file.is_new {
            ("A", context.styles.text.git_a)
        } else if file.is_deleted {
            ("D", context.styles.text.git_d)
        } else {
            ("M", context.styles.text.git_m)
        };
        writer.text_styled(row.child(1), badge_style, badge);
        writer.text_styled(row.child(2), context.styles.text.body, &file.path);
        spacer(writer, context, row.child(3));
        if file.is_binary {
            let bin = tr("git-stash-modal-preview-binary");
            writer.text_styled(row.child(4), context.styles.text.dim, &bin);
        } else {
            if file.added > 0 {
                writer.text_styled(
                    row.child(4),
                    context.styles.text.git_a,
                    &format!("+{}", file.added),
                );
            }
            if file.deleted > 0 {
                writer.text_styled(
                    row.child(5),
                    context.styles.text.git_d,
                    &format!("-{}", file.deleted),
                );
            }
        }
    });
}

fn emit_snippet_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    box_node: NodeKey,
    snippet_lines: &[String],
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(box_node, styles.log_meta_box, |writer| {
        for (idx, line) in snippet_lines.iter().take(MAX_VISIBLE_SNIPPET_LINES).enumerate() {
            let line_style = if line.starts_with("@@ ") {
                context.styles.text.accent
            } else if line.starts_with('+') {
                context.styles.text.git_a
            } else if line.starts_with('-') {
                context.styles.text.git_d
            } else {
                context.styles.text.dim
            };
            writer.text_styled(box_node.child(1 + idx as u64), line_style, line);
        }
    });
}

/// Emits the inline destructive confirmation banner inside the Unstash modal body.
pub(super) fn emit_drop_confirm_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    selector: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_meta_box);
    let title = tr_args(
        "git-stash-modal-drop-confirm-title",
        &[("selector", ArgValue::Str(selector))],
    );
    writer.a11y(SemanticRole::Region, &title);
    writer.text_styled(node.child(1), context.styles.text.error, &title);
    let desc = tr("git-stash-modal-drop-confirm-desc");
    writer.text_styled(node.child(2), context.styles.text.warn, &desc);
    writer.end();
}

/// Emits the `Cancel` / destructive `Drop Stash` footer while drop confirmation is armed.
pub(super) fn emit_drop_confirm_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer: NodeKey,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    writer.container(footer, context.styles.shell.frame.fit_row, |writer| {
        spacer(writer, context, footer.child(1));
        let cancel_label = tr("common-cancel");
        text_button(
            writer,
            footer.child(2),
            controls.button,
            &cancel_label,
            context.styles.text.body,
            sel(GitLogController::ref_stash_cancel_drop_payload()),
        );
        let confirm_label = tr("git-stash-modal-drop-confirm-btn");
        text_button(
            writer,
            footer.child(3),
            controls.button,
            &confirm_label,
            context.styles.text.error,
            sel(GitLogController::ref_stash_confirm_drop_payload()),
        );
    });
}
