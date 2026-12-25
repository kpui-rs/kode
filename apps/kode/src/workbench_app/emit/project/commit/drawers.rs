// @author kongweiguang
#![deny(unsafe_code)]

//! Collapsible `Stashes`, `Worktrees`, and `Recent History` drawers plus `120ms` hover card.

use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;

/// Hover card slide-in delay matching `git/02` §4.3.
#[cfg_attr(not(test), allow(dead_code, reason = "Blueprint hover card timing constant."))]
pub(crate) const HOVER_CARD_OPEN_MS: u64 = 120;
/// Hover card dismissal delay after pointer leaves the recent-history row.
#[allow(dead_code, reason = "Blueprint hover card timing constant.")]
pub(crate) const HOVER_CARD_CLOSE_MS: u64 = 160;
/// Maximum expanded drawer height in logical pixels.
#[allow(dead_code, reason = "Blueprint drawer layout constant.")]
pub(crate) const DRAWER_MAX_HEIGHT_PX: f32 = 120.0;
/// Width of the floating recent-history hover card.
#[allow(dead_code, reason = "Blueprint hover card layout constant.")]
pub(crate) const HOVER_CARD_WIDTH_PX: f32 = 280.0;

/// Expand/collapse state for the three auxiliary bottom drawers inside the Commit panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommitDrawersState {
    pub(crate) stashes_open: bool,
    pub(crate) worktrees_open: bool,
    pub(crate) recent_open: bool,
    pub(crate) hover_commit_oid: Option<String>,
    pub(crate) hover_started_ms: Option<u64>,
    pub(crate) hover_card_visible: bool,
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

/// Emits collapsed-by-default Stashes, Worktrees, and Recent History drawers under the tree.
pub(crate) fn emit_drawers(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let drawers = &context.shell.commit_drawers;
    let stash_label = tr("git-drawer-stashes");
    let wt_label = tr("git-drawer-worktrees");
    let recent_label = tr("git-drawer-recent");
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        emit_drawer_header(writer, context, node.child(1), &stash_label, drawers.stashes_open);
        emit_drawer_header(writer, context, node.child(2), &wt_label, drawers.worktrees_open);
        emit_drawer_header(writer, context, node.child(3), &recent_label, drawers.recent_open);
        if drawers.recent_open && drawers.hover_card_visible
            && let Some(oid) = &drawers.hover_commit_oid
        {
            let short = oid.get(..7).unwrap_or(oid.as_str());
            writer.text_styled(node.child(10), context.styles.text.muted, short);
        }
    });
}

fn emit_drawer_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    open: bool,
) {
    let arrow = if open { "▾" } else { "▸" };
    let text = format!("{arrow} {label}");
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.text_styled(row.child(1), context.styles.text.dim, &text);
    });
}
