// @author kongweiguang
#![deny(unsafe_code)]

//! Collapsible `Stashes`, `Worktrees`, and `Recent History` drawers, Discard confirmation, and `120ms` hover card.

use kode_core::i18n::ArgValue;
use kode_git::StashEntry;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::tree::nav::CommitTreeNav;
use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::i18n::{tr, tr_args};

/// Hover card slide-in delay matching `git/02` §4.3.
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

/// Emits Discard confirmation banner (when active) plus Stashes, Worktrees, and Recent drawers.
pub(crate) fn emit_drawers(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let drawers = &context.shell.commit_drawers;
    let e2 = &context.routes.commit_e2;
    let stash_count = if drawers.stash_items.is_empty() {
        drawers.stash_entries.len()
    } else {
        drawers.stash_items.len()
    };
    let stash_label = tr_args(
        "git-drawer-stashes-count",
        &[("count", ArgValue::Int(stash_count as i64))],
    );
    let wt_label = tr("git-drawer-worktrees");
    let recent_label = tr("git-drawer-recent");
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        if let Some(pending_path) = &drawers.pending_discard_path {
            emit_discard_confirm_banner(writer, context, node.child(50), pending_path);
        }
        emit_drawer_header(
            writer,
            context,
            node.child(1),
            &stash_label,
            drawers.stashes_open,
            e2.bind(CommitE2Msg::ToggleStashesDrawer.encode()),
        );
        if drawers.stashes_open {
            emit_stash_drawer_body(writer, context, node.child(20));
        }
        emit_drawer_header(
            writer,
            context,
            node.child(2),
            &wt_label,
            drawers.worktrees_open,
            e2.bind(CommitE2Msg::ToggleWorktreesDrawer.encode()),
        );
        emit_drawer_header(
            writer,
            context,
            node.child(3),
            &recent_label,
            drawers.recent_open,
            e2.bind(CommitE2Msg::ToggleRecentDrawer.encode()),
        );
        if drawers.recent_open {
            emit_history_drawer_body(writer, context, node.child(40));
        }
        if drawers.recent_open
            && drawers.hover_card_visible
            && let Some(oid) = &drawers.hover_commit_oid
        {
            let short = oid.get(..7).unwrap_or(oid.as_str());
            writer.text_styled(node.child(10), context.styles.text.muted, short);
        }
    });
}

fn emit_discard_confirm_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let e2 = &context.routes.commit_e2;
    let path_id = context.intern(path);
    let warn = format!("Discard changes in '{path}'? A backup copy will be kept for recovery."); // I18N-ALLOW: pending Gate 4 shared FTL key
    let confirm_lbl = "Discard Changes"; // I18N-ALLOW: pending Gate 4 shared FTL key
    let cancel_lbl = tr("common-cancel");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.warn, &warn);
        writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(confirm_lbl, true),
                confirm_lbl,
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

fn emit_stash_drawer_body(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let drawers = &context.shell.commit_drawers;
    let save_lbl = tr("git-stash-save");
    let pop_lbl = tr("git-stash-pop");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                node.child(2),
                context.styles.shell.controls.button_for(&save_lbl, false),
                &save_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::StashSave.encode()),
            );
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(&pop_lbl, false),
                &pop_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::StashPop.encode()),
            );
        });
        if drawers.stash_items.is_empty() {
            for (idx, line) in drawers.stash_entries.iter().take(12).enumerate() {
                emit_stash_row(writer, context, node.child(10 + idx as u64), idx, line);
            }
        } else {
            for (idx, item) in drawers.stash_items.iter().take(12).enumerate() {
                let msg = if item.message.is_empty() {
                    item.branch.as_str()
                } else {
                    item.message.as_str()
                };
                let label = format!("{} · {msg} ({}f)", item.selector, item.file_count);
                emit_stash_row(writer, context, node.child(10 + idx as u64), idx, &label);
            }
        }
        if let Some((selector, diff)) = &drawers.stash_diff_preview {
            let preview_hdr = format!("Diff preview: {selector}"); // I18N-ALLOW: pending Gate 4 shared FTL key
            let preview = node.child(80);
            writer.container(preview, context.styles.shell.dock.body, |writer| {
                writer.text_styled(preview.child(1), context.styles.text.accent, &preview_hdr);
                for (line_idx, line) in diff.lines().take(8).enumerate() {
                    writer.text_styled(preview.child(10 + line_idx as u64), context.styles.text.dim, line);
                }
            });
        }
    });
}

fn emit_stash_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    idx: usize,
    label: &str,
) {
    let e2 = &context.routes.commit_e2;
    let pending_drop = context.shell.commit_drawers.pending_drop_stash == Some(idx);
    let idx_u64 = idx as u64;
    writer.container(row, context.styles.shell.dock.body, |writer| {
        writer.text_styled(row.child(1), context.styles.text.body, label);
        writer.container(row.child(2), context.styles.shell.frame.fit_row, |writer| {
            let apply_lbl = "Apply"; // I18N-ALLOW: pending Gate 4 shared FTL key
            let pop_lbl = "Pop"; // I18N-ALLOW: pending Gate 4 shared FTL key
            let diff_lbl = "Diff"; // I18N-ALLOW: pending Gate 4 shared FTL key
            let drop_lbl = "Drop"; // I18N-ALLOW: pending Gate 4 shared FTL key
            text_button(
                writer,
                row.child(3),
                context.styles.shell.controls.button_for(apply_lbl, false),
                apply_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::StashApply(idx_u64).encode()),
            );
            text_button(
                writer,
                row.child(4),
                context.styles.shell.controls.button_for(pop_lbl, false),
                pop_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::StashPopAt(idx_u64).encode()),
            );
            text_button(
                writer,
                row.child(5),
                context.styles.shell.controls.button_for(diff_lbl, false),
                diff_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::StashDiff(idx_u64).encode()),
            );
            if pending_drop {
                let confirm_lbl = tr("common-confirm");
                let cancel_lbl = tr("common-cancel");
                text_button(
                    writer,
                    row.child(6),
                    context.styles.shell.controls.button_for(&confirm_lbl, true),
                    &confirm_lbl,
                    context.styles.text.white,
                    e2.bind(CommitE2Msg::StashDropConfirm(idx_u64).encode()),
                );
                text_button(
                    writer,
                    row.child(7),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    e2.bind(CommitE2Msg::StashDropCancel.encode()),
                );
            } else {
                text_button(
                    writer,
                    row.child(6),
                    context.styles.shell.controls.button_for(drop_lbl, false),
                    drop_lbl,
                    context.styles.text.error,
                    e2.bind(CommitE2Msg::StashDropPrompt(idx_u64).encode()),
                );
            }
        });
    });
}

fn emit_history_drawer_body(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let hist_lbl = tr("git-file-history-btn");
    let cp_lbl = tr("git-cherry-pick-btn");
    let rev_lbl = tr("git-revert-commit-btn");
    let cmp_lbl = tr("git-compare-branches-btn");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                node.child(2),
                context.styles.shell.controls.button_for(&hist_lbl, false),
                &hist_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::FileHistory.encode()),
            );
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(&cmp_lbl, false),
                &cmp_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::CompareBranches.encode()),
            );
        });
        writer.container(node.child(6), context.styles.shell.frame.fit_row, |writer| {
            text_button(
                writer,
                node.child(4),
                context.styles.shell.controls.button_for(&cp_lbl, false),
                &cp_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::CherryPickLatest.encode()),
            );
            text_button(
                writer,
                node.child(5),
                context.styles.shell.controls.button_for(&rev_lbl, false),
                &rev_lbl,
                context.styles.text.body,
                e2.bind(CommitE2Msg::RevertLatest.encode()),
            );
        });
        for (idx, line) in context
            .shell
            .commit_drawers
            .file_history_entries
            .iter()
            .take(6)
            .enumerate()
        {
            writer.text_styled(node.child(10 + idx as u64), context.styles.text.dim, line);
        }
    });
}

fn emit_drawer_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    open: bool,
    action: BoundAction,
) {
    let arrow = if open { "▾" } else { "▸" };
    let text = format!("{arrow} {label}");
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, label);
    writer.text_styled(row.child(1), context.styles.text.dim, &text);
    writer.end();
}
