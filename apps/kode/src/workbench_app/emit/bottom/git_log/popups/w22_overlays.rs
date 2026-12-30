// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 Git Log overlay emitters: inline `New Tag…` prompt, Branch/Tag context menu,
//! and guarded branch/tag delete confirmation dialog.

use kode_core::i18n::ArgValue;
use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, Point, Px, Rect, Size, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, spacer};
use super::super::super::super::overlays::context_menu::solve_anchor_point;
use super::super::log_models::{
    BranchDeleteConfirmState, BranchMenuAction, BranchMenuState, TagPromptState,
};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Emits the modal inline `New Tag…` prompt dialog anchored to the target commit.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_tag_prompt_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &TagPromptState,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    writer.begin_container(node, controls.scrim);
    writer.on_click(sel(GitLogController::ref_cancel_tag_prompt_payload()));
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr_args(
        "git-w22-tag-prompt-title",
        &[("short", ArgValue::Str(&prompt.short_oid))],
    );
    writer.text_styled(dialog.child(1), context.styles.text.title, &title);
    let input = dialog.child(2);
    writer.container(input, context.styles.shell.dock.input, |writer| {
        let placeholder = tr("git-w22-tag-prompt-placeholder");
        let (shown, style) = if prompt.input.is_empty() {
            (placeholder.as_str(), styles.log_filter_placeholder)
        } else {
            (prompt.input.as_str(), styles.log_filter_text)
        };
        writer.text_styled(input.child(1), style, shown);
    });
    if let Some(err) = prompt.error.as_deref() {
        writer.text_styled(dialog.child(3), context.styles.text.error, err);
    }
    writer.container(dialog.child(4), context.styles.shell.frame.fit_row, |writer| {
        spacer(writer, context, dialog.child(4).child(1));
        let cancel = dialog.child(4).child(2);
        writer.begin_container(cancel, styles.log_chip);
        writer.on_click(sel(GitLogController::ref_cancel_tag_prompt_payload()));
        writer.text_styled(cancel.child(1), context.styles.text.body, &tr("common-cancel"));
        writer.end();
        let confirm = dialog.child(4).child(3);
        writer.begin_container(confirm, styles.log_chip_active);
        writer.on_click(sel(GitLogController::ref_confirm_tag_prompt_payload()));
        writer.text_styled(
            confirm.child(1),
            context.styles.text.accent,
            &tr("git-w22-tag-prompt-create"),
        );
        writer.end();
    });
    writer.end();
    writer.end();
}

/// Emits the anchored right-click context menu for one Branch/Tag tree row.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_branch_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    menu_state: &BranchMenuState,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let origin = context.shell.w6.last_pointer_pos.unwrap_or_else(|| {
        Point::new(
            Px(140.0),
            Px((context.viewport.height.0 - 220.0).max(80.0)),
        )
    });
    let clamped = solve_anchor_point(
        Rect {
            origin,
            size: Size::new(Px(1.0), Px(1.0)),
        },
        Size::new(tokens::GIT_LOG_POPUP_W, Px(140.0)),
        context.viewport,
        context.shell.scale_factor,
    );
    writer.begin_container(node, controls.popup_scrim);
    writer.on_click(sel(GitLogController::ref_close_branch_menu_payload()));
    let menu = node.child(1);
    writer.begin_container(menu, controls.menu);
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);
    writer.on_click(command_action(context, Command::Noop));
    writer.text_styled(menu.child(1), context.styles.text.dim, &menu_state.name);
    for (idx, action) in BranchMenuAction::ALL.into_iter().enumerate() {
        let disabled = action == BranchMenuAction::Delete && menu_state.is_current;
        let item = menu.child(10 + idx as u64);
        writer.begin_container(item, controls.menu_item);
        if !disabled {
            writer.on_click(sel(GitLogController::ref_branch_menu_action_payload(
                action.raw(),
            )));
        }
        let fg = if disabled {
            context.styles.text.dim
        } else if action == BranchMenuAction::Delete {
            context.styles.text.error
        } else {
            context.styles.text.body
        };
        writer.text_styled(item.child(1), fg, &action.label());
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Emits the modal confirmation dialog before deleting a branch or tag.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_branch_delete_confirm_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    confirm: &BranchDeleteConfirmState,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let kind_label = if confirm.is_tag {
        tr("git-w22-kind-tag")
    } else {
        tr("git-w22-kind-branch")
    };
    let repo_label = confirm
        .repo_root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("repo");
    writer.begin_container(node, controls.scrim);
    writer.on_click(sel(GitLogController::ref_cancel_branch_delete_payload()));
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr_args(
        "git-w22-branch-delete-title",
        &[
            ("kind", ArgValue::Str(&kind_label)),
            ("name", ArgValue::Str(&confirm.name)),
        ],
    );
    let note = tr_args(
        "git-w22-branch-delete-note",
        &[
            ("name", ArgValue::Str(&confirm.name)),
            ("repo", ArgValue::Str(repo_label)),
        ],
    );
    writer.text_styled(dialog.child(1), context.styles.text.error, &title);
    writer.text_styled(dialog.child(2), context.styles.text.muted, &note);
    writer.container(dialog.child(3), context.styles.shell.frame.fit_row, |writer| {
        spacer(writer, context, dialog.child(3).child(1));
        let cancel = dialog.child(3).child(2);
        writer.begin_container(cancel, styles.log_chip);
        writer.on_click(sel(GitLogController::ref_cancel_branch_delete_payload()));
        writer.text_styled(cancel.child(1), context.styles.text.body, &tr("common-cancel"));
        writer.end();
        let confirm_btn = dialog.child(3).child(3);
        writer.begin_container(confirm_btn, styles.log_chip_active);
        writer.on_click(sel(GitLogController::ref_confirm_branch_delete_payload()));
        writer.text_styled(
            confirm_btn.child(1),
            context.styles.text.error,
            &tr("git-w22-branch-delete-confirm"),
        );
        writer.end();
    });
    writer.end();
    writer.end();
}
