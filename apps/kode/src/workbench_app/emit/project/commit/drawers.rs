// @author kongweiguang
#![deny(unsafe_code)]

//! Commit drawer state (kept for actions/menus/history state), hover-card timing, and
//! inline Discard confirmation banner for the 1:1 Commit panel.

use kode_core::i18n::ArgValue;
use kode_git::StashEntry;
use kpui::prelude::{NodeKey, SlotWriter};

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

/// Emits conditional Stash drop confirmation and Stash diff preview banners when active.
pub(crate) fn emit_stash_banners_if_pending(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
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
