// @author kongweiguang
#![deny(unsafe_code)]

//! Inline forms for Checkout Tag/Revision, New Worktree, and Rename Branch inside the popup.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_CANCEL_INLINE_FORM, ACTION_SUBMIT_INLINE_FORM, ACTION_WT_FOCUS_BRANCH,
    ACTION_WT_FOCUS_PATH, ACTION_WT_TOGGLE_CREATE, encode_branch_action,
};
use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::i18n::tr;

/// Emits the active Wave 22 inline form (`CheckoutTag`, `NewWorktree`, or `RenameBranch`).
pub(super) fn emit_inline_form(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let Some(form) = context.shell.branch_flow.inline_form.as_ref() else {
        return;
    };
    match form {
        BranchInlineForm::CheckoutTag { input, error } => {
            emit_checkout_tag_form(writer, context, node.child(1), input, error.as_deref());
        }
        BranchInlineForm::NewWorktree { .. } => {
            emit_new_worktree_form(writer, context, node.child(2), form);
        }
        BranchInlineForm::RenameBranch {
            old_name,
            new_name,
            error,
            ..
        } => {
            emit_rename_branch_form(
                writer,
                context,
                node.child(3),
                old_name,
                new_name,
                error.as_deref(),
            );
        }
    }
}

/// Emits the inline `git checkout <ref>` form with submit and cancel buttons.
fn emit_checkout_tag_form(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    form: NodeKey,
    input: &str,
    error: Option<&str>,
) {
    let title = tr("git-branch-checkout-tag");
    let placeholder = tr("git-w22-ref-placeholder");
    let submit_lbl = tr("git-branch-checkout");
    let cancel_lbl = tr("git-commit-cancel");
    let submit = context
        .routes
        .extra_w9
        .branch_toggle_menu
        .bind(encode_branch_action(ACTION_SUBMIT_INLINE_FORM, 0));
    let cancel = context
        .routes
        .extra_w9
        .branch_toggle_menu
        .bind(encode_branch_action(ACTION_CANCEL_INLINE_FORM, 0));
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(form.child(1), context.styles.text.title, &title);
        writer.begin_container(form.child(2), context.styles.shell.dock.input);
        writer.a11y(SemanticRole::TextBox, &title);
        if input.is_empty() {
            writer.text_styled(form.child(3), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(form.child(3), context.styles.text.body, input);
        }
        writer.end();
        if let Some(err) = error {
            writer.text_styled(form.child(4), context.styles.text.error, err);
        }
        writer.container(form.child(5), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                form.child(6),
                context.styles.shell.controls.button_for(&submit_lbl, true),
                &submit_lbl,
                context.styles.text.white,
                submit,
            );
            text_button(
                writer,
                form.child(7),
                context.styles.shell.controls.button_for(&cancel_lbl, false),
                &cancel_lbl,
                context.styles.text.body,
                cancel,
            );
        });
    });
}

/// Emits one clickable text field box inside the inline New Worktree form.
fn emit_worktree_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    value: &str,
    placeholder: &str,
    focused: bool,
    on_focus: kpui::prelude::BoundAction,
) {
    let style = if focused {
        context.styles.shell.dock.input
    } else {
        context.styles.shell.controls.menu_item
    };
    writer.begin_container(node, style);
    writer.on_click(on_focus);
    writer.a11y(SemanticRole::TextBox, placeholder);
    if value.is_empty() {
        writer.text_styled(node.child(1), context.styles.text.dim, placeholder);
    } else {
        writer.text_styled(node.child(1), context.styles.text.body, value);
    }
    writer.end();
}

/// Emits the inline `git worktree add` form with branch and path inputs.
fn emit_new_worktree_form(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    form: NodeKey,
    data: &BranchInlineForm,
) {
    let BranchInlineForm::NewWorktree {
        branch,
        path,
        focus_path,
        create_branch,
        error,
        ..
    } = data
    else {
        return;
    };
    let title = tr("git-branch-action-new-worktree");
    let branch_ph = tr("git-w22-worktree-branch-placeholder");
    let path_ph = tr("git-w22-worktree-path-placeholder");
    let create_opt = tr("git-w22-worktree-create-branch");
    let tab_hint = tr("git-w22-worktree-tab-hint");
    let submit_lbl = tr("git-w22-worktree-create-btn");
    let cancel_lbl = tr("git-commit-cancel");
    let route = &context.routes.extra_w9.branch_toggle_menu;
    let submit = route.bind(encode_branch_action(ACTION_SUBMIT_INLINE_FORM, 0));
    let cancel = route.bind(encode_branch_action(ACTION_CANCEL_INLINE_FORM, 0));

    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(form.child(1), context.styles.text.title, &title);
        emit_worktree_input(
            writer,
            context,
            form.child(2),
            branch,
            &branch_ph,
            !*focus_path,
            route.bind(encode_branch_action(ACTION_WT_FOCUS_BRANCH, 0)),
        );
        emit_worktree_input(
            writer,
            context,
            form.child(4),
            path,
            &path_ph,
            *focus_path,
            route.bind(encode_branch_action(ACTION_WT_FOCUS_PATH, 0)),
        );
        writer.begin_container(form.child(6), context.styles.shell.frame.topbar_group);
        writer.on_click(route.bind(encode_branch_action(ACTION_WT_TOGGLE_CREATE, 0)));
        writer.a11y(SemanticRole::CheckBox, &create_opt);
        writer.text_static(form.child(7), context.styles.text.accent, if *create_branch { "☑" } else { "☐" });
        writer.text_styled(form.child(8), context.styles.text.body, &create_opt);
        writer.end();
        writer.text_styled(form.child(9), context.styles.text.dim, &tab_hint);
        if let Some(err) = error.as_deref() {
            writer.text_styled(form.child(10), context.styles.text.error, err);
        }
        writer.container(form.child(11), context.styles.shell.frame.fit_row, |writer| {
            text_button(writer, form.child(12), context.styles.shell.controls.button_for(&submit_lbl, true), &submit_lbl, context.styles.text.white, submit);
            text_button(writer, form.child(13), context.styles.shell.controls.button_for(&cancel_lbl, false), &cancel_lbl, context.styles.text.body, cancel);
        });
    });
}

/// Emits the inline `git branch -m <old> <new>` form.
fn emit_rename_branch_form(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    form: NodeKey,
    old_name: &str,
    new_name: &str,
    error: Option<&str>,
) {
    let title = format!("{} {old_name}", tr("git-branch-rename"));
    let placeholder = tr("git-w22-rename-placeholder");
    let submit_lbl = tr("git-w22-rename-btn");
    let cancel_lbl = tr("git-commit-cancel");
    let submit = context
        .routes
        .extra_w9
        .branch_toggle_menu
        .bind(encode_branch_action(ACTION_SUBMIT_INLINE_FORM, 0));
    let cancel = context
        .routes
        .extra_w9
        .branch_toggle_menu
        .bind(encode_branch_action(ACTION_CANCEL_INLINE_FORM, 0));
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(form.child(1), context.styles.text.title, &title);
        writer.begin_container(form.child(2), context.styles.shell.dock.input);
        writer.a11y(SemanticRole::TextBox, &placeholder);
        if new_name.is_empty() {
            writer.text_styled(form.child(3), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(form.child(3), context.styles.text.body, new_name);
        }
        writer.end();
        if let Some(err) = error {
            writer.text_styled(form.child(4), context.styles.text.error, err);
        }
        writer.container(form.child(5), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                form.child(6),
                context.styles.shell.controls.button_for(&submit_lbl, true),
                &submit_lbl,
                context.styles.text.white,
                submit,
            );
            text_button(
                writer,
                form.child(7),
                context.styles.shell.controls.button_for(&cancel_lbl, false),
                &cancel_lbl,
                context.styles.text.body,
                cancel,
            );
        });
    });
}
