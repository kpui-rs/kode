// @author kongweiguang
#![deny(unsafe_code)]

//! Collapsible `Stashes`, `Worktrees`, and `Recent History` drawers, Discard confirmation, and `120ms` hover card.

use kode_core::i18n::ArgValue;
use kode_git::StashEntry;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::menus::CommitMenuKind;
use super::tree::nav::CommitTreeNav;
use super::widgets::{
    FIXED_ICON_PX, emit_compact_icon_action, emit_fixed_icon, emit_rollback_button,
};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};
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

fn emit_stash_drawer_body(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let drawers = &context.shell.commit_drawers;
    let save_lbl = tr("git-stash-save");
    let pop_lbl = tr("git-stash-pop");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(1), context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(node.child(2), context.styles.text.dim, &save_lbl);
            spacer(writer, context, node.child(3));
            emit_compact_icon_action(
                writer,
                context,
                node.child(4),
                KodeIcon::Plus,
                context.styles.text.muted,
                e2.bind(CommitE2Msg::StashSave.encode()),
                &save_lbl,
            );
            emit_compact_icon_action(
                writer,
                context,
                node.child(5),
                KodeIcon::Refresh,
                context.styles.text.muted,
                e2.bind(CommitE2Msg::StashPop.encode()),
                &pop_lbl,
            );
        });
        if drawers.stash_items.is_empty() {
            for (idx, line) in drawers.stash_entries.iter().take(12).enumerate() {
                let fallback_sel = format!("stash@{{{idx}}}");
                let selector = line.split(" · ").next().unwrap_or(&fallback_sel);
                emit_stash_row(writer, context, node.child(10 + idx as u64 * 2), node.child(11 + idx as u64 * 2), idx, selector, line);
            }
        } else {
            for (idx, item) in drawers.stash_items.iter().take(12).enumerate() {
                let msg = if item.message.is_empty() {
                    item.branch.as_str()
                } else {
                    item.message.as_str()
                };
                let label = format!("{} · {msg} ({}f)", item.selector, item.file_count);
                emit_stash_row(writer, context, node.child(10 + idx as u64 * 2), node.child(11 + idx as u64 * 2), idx, &item.selector, &label);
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

/// Builds a selector-scoped accessible label so UIA callers can invoke Pop/Apply/Drop directly.
pub(super) fn stash_action_a11y(action_label: &str, selector: &str) -> String {
    let verb = action_label.strip_suffix(" Stash").unwrap_or(action_label);
    format!("{verb} {selector}")
}

/// Elides long stash summaries on Unicode scalar boundaries to prevent sidebar edge clipping.
fn elide_stash_label(label: &str, max_chars: usize) -> String {
    if label.chars().count() <= max_chars {
        return label.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = label.chars().take(keep).collect();
    out.push('…');
    out
}

/// Emits each stash entry across two unclipped rows so vector actions never clip at 240px width.
fn emit_stash_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    actions_row: NodeKey,
    idx: usize,
    selector: &str,
    label: &str,
) {
    let e2 = &context.routes.commit_e2;
    let idx_u64 = idx as u64;
    let display_label = elide_stash_label(label, 28);
    // Keep the summary text and vector actions on separate sibling rows inside the 240px dock
    // so `commit_footer` clipping never slices the trailing `DiffSideBySide` glyph into a sliver.
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(e2.bind(CommitE2Msg::StashDiff(idx_u64).encode()));
    writer.on_secondary_click(e2.bind(CommitE2Msg::OpenStashContextMenu(idx_u64).encode()));
    writer.a11y(SemanticRole::ListItem, label);
    emit_fixed_icon(
        writer,
        context,
        row.child(1),
        KodeIcon::GitCommit.source(),
        context.styles.text.muted,
        FIXED_ICON_PX,
    );
    writer.text_styled(row.child(2), context.styles.text.body, &display_label);
    writer.end();
    emit_stash_actions_row(writer, context, actions_row, idx, selector);
}

/// Emits the compact right-aligned vector action strip (`Diff`, `Apply`, `Pop`, `Drop`) for one stash.
fn emit_stash_actions_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    actions_row: NodeKey,
    idx: usize,
    selector: &str,
) {
    let e2 = &context.routes.commit_e2;
    let pending_drop = context.shell.commit_drawers.pending_drop_stash == Some(idx);
    let idx_u64 = idx as u64;
    let apply_lbl = stash_action_a11y(&tr("git-stash-apply"), selector);
    let pop_lbl = stash_action_a11y(&tr("git-stash-pop"), selector);
    let diff_lbl = stash_action_a11y(&tr("git-stash-diff"), selector);
    let drop_lbl = stash_action_a11y(&tr("git-stash-drop"), selector);
    writer.begin_container(actions_row, context.styles.shell.dock.tree_row);
    writer.on_secondary_click(e2.bind(CommitE2Msg::OpenStashContextMenu(idx_u64).encode()));
    spacer(writer, context, actions_row.child(1));
    emit_compact_icon_action(
        writer, context, actions_row.child(2), KodeIcon::DiffSideBySide,
        context.styles.text.muted, e2.bind(CommitE2Msg::StashDiff(idx_u64).encode()), &diff_lbl,
    );
    emit_compact_icon_action(
        writer, context, actions_row.child(3), KodeIcon::Check,
        context.styles.text.muted, e2.bind(CommitE2Msg::StashApply(idx_u64).encode()), &apply_lbl,
    );
    emit_compact_icon_action(
        writer, context, actions_row.child(4), KodeIcon::Refresh,
        context.styles.text.muted, e2.bind(CommitE2Msg::StashPopAt(idx_u64).encode()), &pop_lbl,
    );
    if pending_drop {
        let confirm_lbl = tr("common-confirm");
        let cancel_lbl = tr("common-cancel");
        emit_compact_icon_action(
            writer, context, actions_row.child(5), KodeIcon::Check,
            context.styles.text.error, e2.bind(CommitE2Msg::StashDropConfirm(idx_u64).encode()), &confirm_lbl,
        );
        emit_compact_icon_action(
            writer, context, actions_row.child(6), KodeIcon::Close,
            context.styles.text.muted, e2.bind(CommitE2Msg::StashDropCancel.encode()), &cancel_lbl,
        );
    } else {
        emit_compact_icon_action(
            writer, context, actions_row.child(5), KodeIcon::Trash,
            context.styles.text.error, e2.bind(CommitE2Msg::StashDropPrompt(idx_u64).encode()), &drop_lbl,
        );
    }
    writer.end();
}

fn emit_history_drawer_body(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let hist_lbl = tr("git-file-history-btn");
    let cp_lbl = tr("git-cherry-pick-btn");
    let rev_lbl = tr("git-revert-commit-btn");
    let cmp_lbl = tr("git-compare-branches-btn");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(1), context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(node.child(2), context.styles.text.dim, &hist_lbl);
            spacer(writer, context, node.child(3));
            emit_compact_icon_action(
                writer,
                context,
                node.child(4),
                KodeIcon::Refresh,
                context.styles.text.muted,
                e2.bind(CommitE2Msg::FileHistory.encode()),
                &hist_lbl,
            );
            emit_compact_icon_action(
                writer,
                context,
                node.child(5),
                KodeIcon::DiffSideBySide,
                context.styles.text.muted,
                e2.bind(CommitE2Msg::CompareBranches.encode()),
                &cmp_lbl,
            );
            emit_compact_icon_action(
                writer,
                context,
                node.child(6),
                KodeIcon::GitCommit,
                context.styles.text.muted,
                e2.bind(CommitE2Msg::CherryPickLatest.encode()),
                &cp_lbl,
            );
            emit_rollback_button(
                writer,
                context,
                node.child(7),
                !context.shell.commit_drawers.file_history_oids.is_empty(),
                e2.bind(CommitE2Msg::RevertLatest.encode()),
                &rev_lbl,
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
    let chevron = if open {
        KodeIcon::ChevronDown
    } else {
        KodeIcon::ChevronRight
    };
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, label);
    emit_fixed_icon(
        writer,
        context,
        row.child(1),
        chevron.source(),
        context.styles.text.muted,
        FIXED_ICON_PX,
    );
    writer.text_styled(row.child(2), context.styles.text.dim, label);
    writer.end();
}
