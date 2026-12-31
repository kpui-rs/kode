// @author kongweiguang
#![deny(unsafe_code)]

//! Centered floating modals for unified `Reset Current Branch to Here…` (`Soft`/`Mixed`/`Hard`/`Keep`)
//! and `Edit Commit Message…` (`F2`) rewording of `HEAD`.

#[path = "git_stash_modal.rs"]
mod git_stash_modal;

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::bottom::git_log::log_models::{
    ResetBranchModalState, ResetMode, RewordPromptState,
};
use super::super::common::{RenderContext, key};
use super::modal_kit::{
    ModalButtonSpec, ModalShellSpec, emit_footer_buttons, emit_input_box, emit_modal_shell,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};

/// Emits active Reset Current Branch or Reword Commit Message modal overlays.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let data = &context.view.git_log;
    if let Some(modal) = data.reset_modal.as_ref() {
        emit_reset_branch_modal(
            writer,
            context,
            key("kode/git_log/reset_modal_overlay"),
            modal,
        );
    }
    if let Some(prompt) = data.reword_prompt.as_ref() {
        emit_reword_prompt_modal(
            writer,
            context,
            key("kode/git_log/reword_modal_overlay"),
            prompt,
        );
    }
    git_stash_modal::emit(writer, context);
}

/// Emits the unified centered `Reset Current Branch to Here` modal with 4 radio strategies.
pub(crate) fn emit_reset_branch_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    modal: &ResetBranchModalState,
) {
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let dialog = node.child(1);
    let title = tr("git-w25-reset-modal-title");
    let spec = ModalShellSpec::standard(
        context,
        node,
        dialog,
        sel(GitLogController::ref_cancel_reset_modal_payload()),
        Some(&title),
    );
    emit_modal_shell(writer, context, spec, |writer| {
        writer.text_styled(dialog.child(1), context.styles.text.title, &title);
        let branch_note = tr_args(
            "git-w25-reset-modal-branch",
            &[("branch", ArgValue::Str(&modal.branch_name))],
        );
        let summary = format!("{branch_note}  \u{2192}  {}  {}", modal.short_oid, modal.subject);
        writer.text_styled(dialog.child(2), context.styles.text.muted, &summary);
        let options = dialog.child(3);
        writer.container(options, context.styles.shell.git_diff.log_meta_box, |writer| {
            for (idx, mode) in ResetMode::ALL.into_iter().enumerate() {
                emit_reset_mode_radio(
                    writer,
                    context,
                    options.child(1 + idx as u64),
                    mode,
                    modal.mode == mode,
                    sel(GitLogController::ref_select_reset_mode_payload(mode.raw())),
                );
            }
        });
        if modal.mode.is_destructive() {
            emit_reset_warning_box(writer, context, dialog.child(4), modal);
        }
        emit_reset_modal_footer(writer, context, dialog.child(5), modal.mode.is_destructive());
    });
}

fn emit_reset_warning_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    warn_box: NodeKey,
    modal: &ResetBranchModalState,
) {
    writer.container(warn_box, context.styles.shell.git_diff.log_meta_box, |writer| {
        writer.text_styled(
            warn_box.child(1),
            context.styles.text.error,
            &tr("git-w25-reset-hard-warning"),
        );
        if !modal.backup_note.is_empty() {
            writer.text_styled(
                warn_box.child(2),
                context.styles.text.dim,
                &modal.backup_note,
            );
        }
        if !modal.affected_paths.is_empty() {
            let preview = modal
                .affected_paths
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            writer.text_styled(warn_box.child(3), context.styles.text.warn, &preview);
        }
    });
}

fn emit_reset_modal_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer: NodeKey,
    is_hard: bool,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let cancel_label = tr("common-cancel");
    let reset_label = tr("git-w25-reset-btn");
    let buttons = [
        ModalButtonSpec::new(
            footer.child(2),
            &cancel_label,
            controls.button,
            context.styles.text.body,
            sel(GitLogController::ref_cancel_reset_modal_payload()),
        ),
        ModalButtonSpec::new(
            footer.child(3),
            &reset_label,
            controls.button_for(&reset_label, !is_hard),
            if is_hard { context.styles.text.error } else { context.styles.text.white },
            sel(GitLogController::ref_confirm_reset_modal_payload()),
        ),
    ];
    emit_footer_buttons(writer, context, footer, Some(footer.child(1)), &buttons);
}

fn emit_reset_mode_radio(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    mode: ResetMode,
    selected: bool,
    action: kpui::prelude::BoundAction,
) {
    let controls = &context.styles.shell.controls;
    let label = mode.label();
    let desc = mode.description();
    let is_hard = mode.is_destructive();
    // Keep identical horizontal padding for selected and unselected rows so all radio circles align.
    writer.begin_container(row, controls.menu_item);
    writer.a11y(SemanticRole::Button, &format!("{label}: {desc}"));
    writer.a11y_value(if selected { "checked" } else { "unchecked" });
    writer.on_click(action);

    let indicator = if selected { "\u{25c9}" } else { "\u{25cb}" };
    let ind_style = if selected && is_hard {
        context.styles.text.error
    } else if selected {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    writer.text_styled(row.child(1), ind_style, indicator);

    let label_style = if is_hard && selected {
        context.styles.text.error
    } else if selected {
        context.styles.text.title
    } else {
        context.styles.text.body
    };
    writer.text_styled(row.child(2), label_style, &label);
    writer.text_styled(row.child(3), context.styles.text.dim, &desc);
    writer.end();
}

/// Emits the centered `Edit Commit Message…` (`F2`) reword prompt modal for `HEAD`.
pub(crate) fn emit_reword_prompt_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &RewordPromptState,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let dialog = node.child(1);
    let title = tr_args(
        "git-w25-reword-title",
        &[("short", ArgValue::Str(&prompt.short_oid))],
    );
    let spec = ModalShellSpec::standard(
        context,
        node,
        dialog,
        sel(GitLogController::ref_cancel_reword_prompt_payload()),
        Some(&title),
    );
    emit_modal_shell(writer, context, spec, |writer| {
        let hdr = dialog.child(1);
        writer.container(hdr, context.styles.shell.frame.fit_row, |writer| {
            writer.icon_source(
                hdr.child(1),
                KodeIcon::Rename.source(),
                context.styles.text.accent,
            );
            writer.text_styled(hdr.child(2), context.styles.text.title, &title);
        });
        emit_input_box(
            writer,
            context,
            dialog.child(2),
            &prompt.input,
            &tr("git-w25-reword-placeholder"),
        );
        if let Some(err) = prompt.error.as_deref() {
            writer.text_styled(dialog.child(3), context.styles.text.error, err);
        }
        let footer = dialog.child(4);
        let cancel_label = tr("common-cancel");
        let save_label = tr("git-w25-reword-save");
        let buttons = [
            ModalButtonSpec::new(
                footer.child(2),
                &cancel_label,
                controls.button,
                context.styles.text.body,
                sel(GitLogController::ref_cancel_reword_prompt_payload()),
            ),
            ModalButtonSpec::new(
                footer.child(3),
                &save_label,
                controls.button_for(&save_label, true),
                context.styles.text.white,
                sel(GitLogController::ref_confirm_reword_prompt_payload()),
            ),
        ];
        emit_footer_buttons(writer, context, footer, Some(footer.child(1)), &buttons);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_mode_roundtrips_flags_and_destructive_marker() {
        assert_eq!(ResetMode::ALL.len(), 4);
        assert_eq!(ResetMode::Soft.flag(), "--soft");
        assert_eq!(ResetMode::Mixed.flag(), "--mixed");
        assert_eq!(ResetMode::Hard.flag(), "--hard");
        assert_eq!(ResetMode::Keep.flag(), "--keep");
        assert!(ResetMode::Hard.is_destructive());
        assert!(!ResetMode::Soft.is_destructive());
        assert!(!ResetMode::Mixed.is_destructive());
        assert!(!ResetMode::Keep.is_destructive());
        for mode in ResetMode::ALL {
            assert_eq!(ResetMode::from_raw(mode.raw()), Some(mode));
            assert!(!mode.label().is_empty());
            assert!(!mode.description().is_empty());
        }
    }

    #[test]
    fn reset_modal_title_resolves_for_dialog_a11y() {
        let title = tr("git-w25-reset-modal-title");
        assert!(!title.trim().is_empty());
        assert!(!title.contains("[[MISSING:"));
    }
}
