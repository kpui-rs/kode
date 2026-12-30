// @author kongweiguang

//! Overlay emitters for the 4 filter dropdowns, commit context menu, reset guard, and conflict banner.

mod w22_overlays;

pub(super) use super::super::super::overlays::git_log_menu::emit_commit_context_menu;
pub(super) use self::w22_overlays::{
    emit_branch_context_menu, emit_branch_delete_confirm_dialog, emit_tag_prompt_dialog,
};

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, Route, SlotWriter};

use super::super::super::common::{RenderContext, command_action, spacer};
use super::log_models::{DestructiveResetGuard, RepoOpBannerModel};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Optional route hooks supplied by Integration Owner once shared `messages.rs` adds Wave 9 variants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GitLogW9Routes {
    pub(crate) toggle_dropdown: Option<Route<u64>>,
    pub(crate) select_branch_filter: Option<Route<u64>>,
    pub(crate) select_author_filter: Option<Route<u64>>,
    pub(crate) select_date_preset: Option<Route<u64>>,
    pub(crate) select_path_filter: Option<Route<u64>>,
    pub(crate) clear_filter_dimension: Option<Route<u64>>,
    pub(crate) open_commit_menu: Option<Route<u64>>,
    pub(crate) commit_menu_action: Option<Route<u64>>,
    pub(crate) confirm_reset_hard: Option<Route<u64>>,
    pub(crate) cancel_reset_hard: Option<Route<u64>>,
    pub(crate) repo_op_continue: Option<Route<u64>>,
    pub(crate) repo_op_abort: Option<Route<u64>>,
}

/// Emits the active `RepoOpState` conflict banner with Continue and Abort actions.
pub(super) fn emit_repo_op_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    banner: &RepoOpBannerModel,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.fit_row,
            |writer| {
                let title_style = if banner.conflict_paths.is_empty() {
                    context.styles.text.accent
                } else {
                    context.styles.text.warn
                };
                writer.text_styled(node.child(1).child(1), title_style, &banner.title);
                spacer(writer, context, node.child(1).child(2));
                if banner.can_continue {
                    let cont = node.child(1).child(3);
                    writer.begin_container(cont, styles.log_chip_active);
                    if let Some(route) = routes.repo_op_continue {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        cont.child(1),
                        context.styles.text.accent,
                        &banner.continue_label,
                    );
                    writer.end();
                }
                if banner.can_abort {
                    let abort = node.child(1).child(4);
                    writer.begin_container(abort, styles.log_chip);
                    if let Some(route) = routes.repo_op_abort {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        abort.child(1),
                        context.styles.text.error,
                        &banner.abort_label,
                    );
                    writer.end();
                }
            },
        );
        if !banner.conflict_paths.is_empty() {
            let preview = banner
                .conflict_paths
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            writer.text_styled(node.child(2), context.styles.text.dim, &preview);
        }
    });
}

/// Emits the preflight destructive `Reset --hard` confirmation dialog as a modal scrim overlay.
pub(super) fn emit_destructive_reset_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    guard: &DestructiveResetGuard,
    routes: GitLogW9Routes,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, controls.scrim);
    if let Some(route) = routes.cancel_reset_hard {
        writer.on_click(route.bind(0));
    }
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr_args(
        "git-reset-confirm-title",
        &[("short", ArgValue::Str(&guard.short_oid))],
    );
    writer.text_styled(dialog.child(1), context.styles.text.error, &title);
    writer.text_styled(
        dialog.child(2),
        context.styles.text.muted,
        &guard.backup_note,
    );
    if !guard.affected_paths.is_empty() {
        let list = guard
            .affected_paths
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        writer.text_styled(dialog.child(3), context.styles.text.body, &list);
    }
    if !guard.untracked_paths.is_empty() {
        let list = guard
            .untracked_paths
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let note = tr_args(
            "git-reset-keep-untracked",
            &[
                ("count", ArgValue::Int(guard.untracked_paths.len() as i64)),
                ("list", ArgValue::Str(&list)),
            ],
        );
        writer.text_styled(dialog.child(4), context.styles.text.dim, &note);
    }
    writer.container(
        dialog.child(5),
        context.styles.shell.frame.fit_row,
        |writer| {
            spacer(writer, context, dialog.child(5).child(1));
            let cancel = dialog.child(5).child(2);
            writer.begin_container(cancel, styles.log_chip);
            if let Some(route) = routes.cancel_reset_hard {
                writer.on_click(route.bind(0));
            }
            let cancel_label = tr("common-cancel");
            writer.text_styled(cancel.child(1), context.styles.text.body, &cancel_label);
            writer.end();
            let confirm = dialog.child(5).child(3);
            writer.begin_container(confirm, styles.log_chip_active);
            if let Some(route) = routes.confirm_reset_hard {
                writer.on_click(route.bind(0));
            }
            let confirm_label = tr("git-reset-confirm-btn");
            writer.text_styled(
                confirm.child(1),
                context.styles.text.error,
                &confirm_label,
            );
            writer.end();
        },
    );
    writer.end();
    writer.end();
}
