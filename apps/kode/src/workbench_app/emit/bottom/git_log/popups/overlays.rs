// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 Git Log overlay emitters: inline `New Tag…` prompt, Branch/Tag context menu,
//! and guarded branch/tag delete confirmation dialog.

use kode_core::i18n::ArgValue;
use kpui::kit::{Anchored, DEFAULT_POPOVER_MARGIN_PX};
use kpui::prelude::{NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, spacer, text_button};
use super::super::super::super::overlays::context_menu::{
    clamp_menu_placement, estimate_menu_height, status_bar_safe_viewport,
};
use super::super::log_models::{
    BranchDeleteConfirmState, BranchMenuAction, BranchMenuState, TagPromptState,
};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Emits the centered `New Tag…` modal dialog matching the Wave 36 Stash modal polish.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_tag_prompt_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    prompt: &TagPromptState,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let title = tr_args(
        "git-w22-tag-prompt-title",
        &[("short", ArgValue::Str(&prompt.short_oid))],
    );
    let repo_name = prompt
        .repo_root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    writer.begin_container(node, controls.scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    writer.on_click(sel(GitLogController::ref_cancel_tag_prompt_payload()));
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.a11y(SemanticRole::Dialog, &title);
    writer.on_click(command_action(context, Command::Noop));
    let header = dialog.child(1);
    writer.container(header, context.styles.shell.frame.fit_row, |writer| {
        writer.icon_source(header.child(1), KodeIcon::Tag.source(), context.styles.text.accent);
        writer.text_styled(header.child(2), context.styles.text.title, &title);
        spacer(writer, context, header.child(3));
        if !repo_name.is_empty() {
            writer.text_styled(header.child(4), context.styles.text.dim, repo_name);
        }
    });
    let input = dialog.child(2);
    writer.begin_container(input, context.styles.shell.dock.input);
    writer.a11y(SemanticRole::TextBox, &title);
    let placeholder = tr("git-w22-tag-prompt-placeholder");
    let (shown, style) = if prompt.input.is_empty() {
        (placeholder.as_str(), styles.log_filter_placeholder)
    } else {
        (prompt.input.as_str(), styles.log_filter_text)
    };
    writer.text_styled(input.child(1), style, shown);
    writer.end();
    if let Some(err) = prompt.error.as_deref() {
        writer.text_styled(dialog.child(3), context.styles.text.error, err);
    }
    let footer = dialog.child(4);
    writer.container(footer, context.styles.shell.frame.fit_row, |writer| {
        spacer(writer, context, footer.child(1));
        let cancel_lbl = tr("common-cancel");
        text_button(
            writer,
            footer.child(2),
            controls.button,
            &cancel_lbl,
            context.styles.text.body,
            sel(GitLogController::ref_cancel_tag_prompt_payload()),
        );
        let create_lbl = tr("git-w22-tag-prompt-create");
        text_button(
            writer,
            footer.child(3),
            controls.button_for(&create_lbl, true),
            &create_lbl,
            context.styles.text.white,
            sel(GitLogController::ref_confirm_tag_prompt_payload()),
        );
    });
    writer.end();
    writer.end();
}

/// Computes the status-bar-safe clamped origin for the Branch/Tag right-click context menu.
#[must_use]
pub(crate) fn compute_branch_menu_origin(origin: Point<Px>, viewport: Size<Px>) -> Point<Px> {
    let menu_h = estimate_menu_height(1 + BranchMenuAction::ALL.len(), 0);
    let safe_viewport = status_bar_safe_viewport(viewport);
    let margin = Px(DEFAULT_POPOVER_MARGIN_PX);
    clamp_menu_placement(
        Rect {
            origin,
            size: Size::new(Px(1.0), Px(1.0)),
        },
        Size::new(tokens::GIT_LOG_POPUP_W, Px(menu_h)),
        safe_viewport,
        margin,
    )
    .map(kpui::kit::PopoverPlacement::origin)
    .unwrap_or_else(|| {
        let max_x = (safe_viewport.width.0 - tokens::GIT_LOG_POPUP_W.0 - margin.0).max(margin.0);
        let max_y = (safe_viewport.height.0 - menu_h - margin.0).max(margin.0);
        Point::new(
            Px(origin.x.0.clamp(margin.0, max_x)),
            Px(origin.y.0.clamp(margin.0, max_y)),
        )
    })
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
    let clamped = compute_branch_menu_origin(origin, context.viewport);
    writer.begin_container(node, controls.popup_scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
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
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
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

#[cfg(test)]
mod scrim_a11y_unit_tests {
    use super::*;
    use crate::workbench_app::emit::bottom::git_log::popups::scrim_a11y_tests::assert_scrim_is_region;

    #[test]
    fn tag_prompt_scrim_exposes_region_role_not_button() {
        assert_scrim_is_region(
            NodeKey::from_str("kode/git_log/tag_prompt_overlay"),
            "tag-prompt",
            |writer, ctx| {
                let prompt = TagPromptState {
                    target_oid: "0123456789abcdef".to_owned(),
                    short_oid: "0123456".to_owned(),
                    repo_root: std::path::PathBuf::from("."),
                    repo_gen: 1,
                    input: String::new(),
                    error: None,
                };
                emit_tag_prompt_dialog(
                    writer,
                    ctx,
                    NodeKey::from_str("kode/git_log/tag_prompt_overlay"),
                    &prompt,
                );
            },
        );
    }

    #[test]
    fn branch_menu_scrim_exposes_region_role_not_button() {
        assert_scrim_is_region(
            NodeKey::from_str("kode/git_log/branch_menu_overlay"),
            "branch-menu",
            |writer, ctx| {
                let menu = BranchMenuState {
                    ref_index: 0,
                    name: "main".to_owned(),
                    full_ref: "refs/heads/main".to_owned(),
                    kind: kode_git::GitRefKind::Local,
                    is_current: true,
                    repo_root: std::path::PathBuf::from("."),
                };
                emit_branch_context_menu(
                    writer,
                    ctx,
                    NodeKey::from_str("kode/git_log/branch_menu_overlay"),
                    &menu,
                );
            },
        );
    }

    #[test]
    fn branch_delete_confirm_scrim_exposes_region_role_not_button() {
        assert_scrim_is_region(
            NodeKey::from_str("kode/git_log/branch_delete_overlay"),
            "branch-delete",
            |writer, ctx| {
                let confirm = BranchDeleteConfirmState {
                    name: "feature/demo".to_owned(),
                    full_ref: "refs/heads/feature/demo".to_owned(),
                    is_tag: false,
                    repo_root: std::path::PathBuf::from("."),
                };
                emit_branch_delete_confirm_dialog(
                    writer,
                    ctx,
                    NodeKey::from_str("kode/git_log/branch_delete_overlay"),
                    &confirm,
                );
            },
        );
    }

    #[test]
    fn branch_menu_origin_clamps_strictly_above_status_bar() {
        let viewport = Size::new(Px(1280.0), Px(720.0));
        let menu_h = estimate_menu_height(1 + BranchMenuAction::ALL.len(), 0);
        let safe_bottom = viewport.height.0 - tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
        let safe_right = viewport.width.0 - DEFAULT_POPOVER_MARGIN_PX;
        let origin = compute_branch_menu_origin(Point::new(Px(1270.0), Px(710.0)), viewport);
        assert!(origin.x.0 >= DEFAULT_POPOVER_MARGIN_PX);
        assert!(origin.y.0 >= DEFAULT_POPOVER_MARGIN_PX);
        assert!(
            origin.x.0 + tokens::GIT_LOG_POPUP_W.0 <= safe_right + 0.01,
            "branch menu overflowed right edge: x={}",
            origin.x.0
        );
        assert!(
            origin.y.0 + menu_h <= safe_bottom + 0.01,
            "branch menu overlapped status bar: y={} + h={menu_h} > safe_bottom={safe_bottom}",
            origin.y.0
        );
    }
}
