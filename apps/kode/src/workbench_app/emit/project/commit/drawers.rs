// @author kongweiguang
#![deny(unsafe_code)]

//! Commit drawer state (kept for actions/menus/history state), hover-card timing, and
//! inline Discard confirmation banner for the 1:1 Commit panel.

use kode_core::i18n::ArgValue;
use kode_git::StashEntry;
use kpui::kit::{
    ActionBanner, ActionBannerButton, ActionBannerConfig, ActionBannerStyles, ActionBannerTone,
};
use kpui::prelude::{IconId, NodeKey, Route, SlotWriter};

use super::actions::CommitE2Msg;
use super::menus::CommitMenuKind;
use super::tree::nav::CommitTreeNav;
use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::i18n::{tr, tr_args};

/// Hover card slide-in delay matching `git/02` section 4.3.
#[cfg_attr(not(test), allow(dead_code, reason = "Blueprint hover card timing constant."))]
pub(crate) const HOVER_CARD_OPEN_MS: u64 = 120;
/// Hover card dismissal delay after pointer leaves the recent-history row.
#[allow(dead_code, reason = "Blueprint hover card timing constant.")]
pub(crate) const HOVER_CARD_CLOSE_MS: u64 = 160;

/// Compact recent-commit entry displayed in the `Last commit` history picker popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentCommitMessage {
    pub(crate) short_oid: String,
    pub(crate) subject: String,
    pub(crate) full_message: String,
}

/// Expand/collapse state for Commit drawers, Discard confirmation, stash management, and tree nav.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommitDrawersState {
    pub(crate) stashes_open: bool,
    pub(crate) worktrees_open: bool,
    pub(crate) recent_open: bool,
    pub(crate) hover_commit_oid: Option<String>,
    pub(crate) hover_started_ms: Option<u64>,
    pub(crate) hover_card_visible: bool,
    pub(crate) stash_entries: Vec<String>,
    pub(crate) stash_items: Vec<StashEntry>,
    pub(crate) recent_commits: Vec<RecentCommitMessage>,
    pub(crate) pending_drop_stash: Option<usize>,
    pub(crate) stash_diff_preview: Option<(String, String)>,
    pub(crate) pending_discard_path: Option<String>,
    pub(crate) tree_nav: CommitTreeNav,
    pub(crate) file_history_entries: Vec<String>,
    pub(crate) file_history_oids: Vec<String>,
    pub(crate) active_menu: CommitMenuKind,
    pub(crate) changes_root_collapsed: bool,
    pub(crate) unversioned_root_collapsed: bool,
}

impl CommitDrawersState {
    /// Advances `120ms` open / `160ms` close timing for the `280px` recent-commit hover card.
    #[cfg_attr(not(test), allow(dead_code, reason = "Driven by host idle/timer ticks."))]
    pub(crate) fn tick_hover(&mut self, now_ms: u64) -> bool {
        let prev = self.hover_card_visible;
        if let (Some(_), Some(started)) = (&self.hover_commit_oid, self.hover_started_ms) {
            if now_ms.saturating_sub(started) >= HOVER_CARD_OPEN_MS {
                self.hover_card_visible = true;
            }
        } else if let Some(left_at) = self.hover_started_ms
            && now_ms.saturating_sub(left_at) >= HOVER_CARD_CLOSE_MS
        {
            self.hover_card_visible = false;
            self.hover_started_ms = None;
        }
        prev != self.hover_card_visible
    }
}

/// Emits only the Discard confirmation banner when active.
///
/// Collapsible `Stashes`, `Worktrees`, and `Recent History` accordions are removed from the
/// 1:1 Commit panel; stash save/pop stays reachable via the toolbar Shelve action and options menu.
pub(crate) fn emit_discard_confirm_if_pending(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    if let Some(pending_path) = &context.shell.commit_drawers.pending_discard_path {
        writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
            emit_discard_confirm_banner(writer, context, node.child(50), pending_path);
        });
    }
}

/// Emits conditional Stash drop confirmation, Stash diff preview, and active Git op banners.
pub(crate) fn emit_stash_banners_if_pending(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    emit_active_op_banner_if_active(writer, context, node.child(40));
    let e2 = &context.routes.commit_e2;
    if let Some(index) = context.shell.commit_drawers.pending_drop_stash {
        let selector = format!("stash@{{{index}}}");
        let warn = tr_args(
            "git-commit-stash-drop-confirm",
            &[("selector", ArgValue::Str(&selector))],
        );
        let confirm_lbl = tr("git-commit-stash-drop-btn");
        let cancel_lbl = tr("common-cancel");
        writer.container(
            node.child(1),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.text_styled(node.child(2), context.styles.text.warn, &warn);
                writer.container(node.child(3), context.styles.shell.frame.fit_row, |writer| {
                    text_button(
                        writer,
                        node.child(4),
                        context.styles.shell.controls.button_for(&confirm_lbl, true),
                        &confirm_lbl,
                        context.styles.text.white,
                        e2.bind(CommitE2Msg::StashDropConfirm(index as u64).encode()),
                    );
                    text_button(
                        writer,
                        node.child(5),
                        context.styles.shell.controls.button_for(&cancel_lbl, false),
                        &cancel_lbl,
                        context.styles.text.body,
                        e2.bind(CommitE2Msg::StashDropCancel.encode()),
                    );
                });
            },
        );
    }
    if let Some((selector, diff)) = &context.shell.commit_drawers.stash_diff_preview {
        let title = tr_args(
            "git-commit-stash-diff-title",
            &[("selector", ArgValue::Str(selector))],
        );
        let close_lbl = tr("git-commit-close");
        writer.container(
            node.child(10),
            context.styles.shell.dock.commit_footer,
            |writer| {
                writer.container(node.child(11), context.styles.shell.frame.fit_row, |writer| {
                    writer.text_styled(node.child(12), context.styles.text.body, &title);
                    text_button(
                        writer,
                        node.child(13),
                        context.styles.shell.controls.button_for(&close_lbl, false),
                        &close_lbl,
                        context.styles.text.body,
                        e2.bind(CommitE2Msg::CloseStashDiffPreview.encode()),
                    );
                });
                for (idx, line) in diff.lines().take(8).enumerate() {
                    writer.text_styled(
                        node.child(20 + idx as u64),
                        context.styles.text.dim_ellipsis,
                        line,
                    );
                }
            },
        );
    }
}

fn emit_discard_confirm_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let e2 = &context.routes.commit_e2;
    let path_id = context.intern(path);
    let warn = tr_args("git-discard-confirm-title", &[("path", ArgValue::Str(path))]);
    let confirm_lbl = tr("git-discard-confirm-btn");
    let cancel_lbl = tr("common-cancel");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.warn, &warn);
        writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(&confirm_lbl, true),
                &confirm_lbl,
                context.styles.text.white,
                e2.bind(CommitE2Msg::DiscardConfirm(path_id).encode()),
            );
            text_button(
                writer,
                node.child(4),
                context.styles.shell.controls.button_for(&cancel_lbl, false),
                &cancel_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::DiscardCancel.encode()),
            );
        });
    });
}

/// Emits a calm conditional banner only when a merge, rebase, cherry-pick, revert, bisect, or
/// mailbox operation is active, rendering its header and `Continue` / `Skip` / `Abort` controls
/// via `kpui::kit::ActionBanner` while keeping per-file `Mark as Resolved` rows directly below.
fn emit_active_op_banner_if_active(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
        ACTION_W23_MARK_RESOLVED, encode_w23_action,
    };
    use kode_git::RepoOpState;

    let op = &context.shell.branch_flow.w23.active_op;
    if op.is_normal() {
        return;
    }
    let title_key = match op.kind {
        RepoOpState::Merge => "git-w23-op-merge",
        RepoOpState::Rebase => "git-w23-op-rebase",
        RepoOpState::CherryPick => "git-w23-op-cherry-pick",
        RepoOpState::Revert => "git-w23-op-revert",
        RepoOpState::Bisect => "git-w23-op-bisect",
        RepoOpState::ApplyMailbox => "git-w23-op-am",
        _ => return,
    };
    let title = tr(title_key);
    let has_conflicts = !op.unmerged_paths.is_empty();
    let route = context.routes.extra_w9.branch_toggle_menu;
    let continue_lbl = tr("git-w23-op-continue");
    let skip_lbl = tr("git-w23-op-skip");
    let abort_lbl = tr("git-w23-op-abort");
    let banner_config = build_active_op_banner_config(
        &title,
        op,
        route,
        (&continue_lbl, &skip_lbl, &abort_lbl),
    );
    let controls = &context.styles.shell.controls;
    let banner_styles = ActionBannerStyles::uniform(context.styles.shell.dock.banner_bar)
        .with_container(context.styles.shell.dock.banner_bar)
        .with_leading_icon(if has_conflicts {
            context.styles.text.error
        } else {
            context.styles.text.warn
        })
        .with_message(if has_conflicts {
            context.styles.text.error
        } else {
            context.styles.text.warn
        })
        .with_actions_row(context.styles.shell.frame.fit_row)
        .with_primary_button(controls.button_for(&continue_lbl, true))
        .with_primary_label(context.styles.text.white)
        .with_secondary_button(controls.button_for(&skip_lbl, false))
        .with_secondary_label(context.styles.text.body)
        .with_dismiss_button(controls.button_for(&abort_lbl, false))
        .with_dismiss_label(context.styles.text.error);

    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        ActionBanner::new(banner_config).emit(writer, node.child(1), banner_styles);
        if has_conflicts {
            let count_lbl = tr_args(
                "git-w23-op-conflicts-count",
                &[("count", ArgValue::Int(op.unmerged_paths.len() as i64))],
            );
            writer.text_styled(node.child(2), context.styles.text.error, &count_lbl);
            let resolve_lbl = tr("git-w23-mark-resolved");
            for (idx, rel_path) in op.unmerged_paths.iter().take(6).enumerate() {
                let row = node.child(10 + idx as u64);
                let path_id = context.intern(rel_path);
                writer.container(row, context.styles.shell.frame.fit_row, |writer| {
                    writer.text_styled(row.child(1), context.styles.text.dim_ellipsis, rel_path);
                    text_button(
                        writer,
                        row.child(2),
                        controls.button_for(&resolve_lbl, false),
                        &resolve_lbl,
                        context.styles.text.accent,
                        route.bind(encode_w23_action(ACTION_W23_MARK_RESOLVED, path_id)),
                    );
                });
            }
        }
    });
}

/// Builds the declarative `ActionBannerConfig` for an active Git repository operation.
fn build_active_op_banner_config(
    title: &str,
    op: &kode_git::commit_flow::safety::ActiveGitOp,
    route: Route<u64>,
    labels: (&str, &str, &str),
) -> ActionBannerConfig {
    use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
        ACTION_W23_OP_ABORT, ACTION_W23_OP_CONTINUE, ACTION_W23_OP_SKIP, encode_w23_action,
    };
    let (continue_lbl, skip_lbl, abort_lbl) = labels;
    let tone = if op.unmerged_paths.is_empty() {
        ActionBannerTone::Warning
    } else {
        ActionBannerTone::Danger
    };
    let mut config = ActionBannerConfig::new(title)
        .with_tone(tone)
        .with_a11y_label(title)
        .with_leading_icon(IconId::WarningTriangle);
    if op.can_skip {
        config = config.with_secondary(ActionBannerButton::new(
            skip_lbl,
            route.bind(encode_w23_action(ACTION_W23_OP_SKIP, 0)),
        ));
    }
    if op.can_continue {
        config = config.with_primary(ActionBannerButton::new(
            continue_lbl,
            route.bind(encode_w23_action(ACTION_W23_OP_CONTINUE, 0)),
        ));
    }
    if op.can_abort {
        config = config.with_dismiss(ActionBannerButton::new(
            abort_lbl,
            route.bind(encode_w23_action(ACTION_W23_OP_ABORT, 0)),
        ));
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
        ACTION_W23_OP_ABORT, ACTION_W23_OP_CONTINUE, ACTION_W23_OP_SKIP, encode_w23_action,
    };
    use kode_git::RepoOpState;
    use kode_git::commit_flow::safety::ActiveGitOp;

    fn noop(_: &mut kpui::kernel::ValueState<u64>, _: u64, _: &mut kpui::kernel::Tx) -> Result<(), kpui::kernel::ReduceError> {
        Ok(())
    }

    #[test]
    fn active_op_banner_config_maps_tone_and_actions() {
        let mut registry = kpui::kernel::Registry::new();
        let domain = registry
            .domain(
                kpui::kernel::ValueState(0_u64),
                noop as kpui::kernel::Reducer<kpui::kernel::ValueState<u64>, u64>,
            )
            .unwrap_or_else(|e| panic!("domain: {e:?}"));
        let route = registry
            .route(domain.mailbox(), |v: u64| v)
            .unwrap_or_else(|e| panic!("route: {e:?}"));
        let op = ActiveGitOp {
            kind: RepoOpState::Rebase,
            unmerged_paths: vec!["src/lib.rs".to_owned()],
            can_continue: true,
            can_skip: true,
            can_abort: true,
        };
        let cfg = build_active_op_banner_config(
            "Rebase in progress",
            &op,
            route,
            ("Continue", "Skip", "Abort"),
        );
        assert_eq!(cfg.tone(), ActionBannerTone::Danger);
        assert_eq!(cfg.leading_icon(), Some(IconId::WarningTriangle));
        assert_eq!(cfg.effective_a11y_label(), "Rebase in progress");
        assert_eq!(
            cfg.primary().map(|b| (b.label(), b.action())),
            Some(("Continue", route.bind(encode_w23_action(ACTION_W23_OP_CONTINUE, 0))))
        );
        assert_eq!(
            cfg.secondary().map(|b| (b.label(), b.action())),
            Some(("Skip", route.bind(encode_w23_action(ACTION_W23_OP_SKIP, 0))))
        );
        assert_eq!(
            cfg.dismiss().map(|b| (b.label(), b.action())),
            Some(("Abort", route.bind(encode_w23_action(ACTION_W23_OP_ABORT, 0))))
        );

        let clean_merge = ActiveGitOp {
            kind: RepoOpState::Merge,
            can_continue: true,
            can_abort: true,
            ..ActiveGitOp::default()
        };
        let clean_cfg = build_active_op_banner_config(
            "Merge in progress",
            &clean_merge,
            route,
            ("Continue", "Skip", "Abort"),
        );
        assert_eq!(clean_cfg.tone(), ActionBannerTone::Warning);
        assert!(clean_cfg.secondary().is_none());
    }
}
