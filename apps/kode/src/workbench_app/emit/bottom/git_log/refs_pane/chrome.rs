// @author kongweiguang
#![deny(unsafe_code)]

//! Refs pane header/search bar, scrollbar, options popover, and favorite-ref matching helpers.

use std::collections::BTreeSet;

use kode_git::GitRefEntry;
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::super::common::{RenderContext, g3_action, spacer};
use super::super::LOG_MINI_TOOLBAR_HEIGHT_PX;
use super::super::graph_icons::apply_fixed_h;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::G3Command;
use crate::workbench_app::shell_state::ListViewport;

pub(super) fn emit_refs_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    viewport: ListViewport,
    track_px: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let Some((top_px, thumb_px)) = viewport.scrollbar_thumb(track_px) else {
        return;
    };
    let travel = (track_px - thumb_px).max(1.0);
    let progress = (top_px / travel).clamp(0.0, 1.0);
    let track = if progress < 0.33 {
        styles.scroll_track_top
    } else if progress > 0.66 {
        styles.scroll_track_bot
    } else {
        styles.scroll_track_mid
    };
    writer.container(node, track, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
    });
}

pub(super) fn emit_refs_search(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_MINI_TOOLBAR_HEIGHT_PX);
    let input = node.child(1);
    writer.begin_container(input, context.styles.shell.dock.input);
    writer.on_click(
        context
            .routes
            .git_log_select_branch
            .bind(GitLogController::ref_focus_refs_filter_payload()),
    );
    writer.icon_source(
        input.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    let trimmed = query.trim();
    let placeholder = tr("git-log-refs-search-placeholder");
    let clipped: String = trimmed.chars().take(80).collect();
    let (label, label_style) = if trimmed.is_empty() {
        (placeholder.as_str(), styles.log_filter_placeholder)
    } else {
        (clipped.as_str(), styles.log_filter_text)
    };
    writer.text_styled(input.child(2), label_style, label);
    writer.end();
    writer.end();
}

pub(super) fn emit_options_popover(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let tree_mode = context.view.git_log.tree_mode;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.fit_row, |writer| {
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.title,
                &tr("git-log-options-title"),
            );
            spacer(writer, context, node.child(1).child(2));
            let close = node.child(1).child(3);
            writer.begin_container(close, styles.log_chip);
            writer.on_click(g3_action(context, G3Command::GitLogToggleOptions));
            writer.text_styled(close.child(1), context.styles.text.muted, &tr("git-commit-close"));
            writer.end();
        });
        let group = node.child(3);
        let label = if tree_mode {
            tr("git-log-options-tree-on")
        } else {
            tr("git-log-options-tree-flat")
        };
        writer.begin_container(
            group,
            if tree_mode {
                styles.log_chip_active
            } else {
                styles.log_chip
            },
        );
        writer.on_click(g3_action(context, G3Command::GitLogToggleTreeFlat));
        writer.text_styled(
            group.child(1),
            if tree_mode {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            },
            &label,
        );
        writer.end();
    });
}

pub(super) fn map_ref_index(index_map: Option<&[usize]>, local_idx: usize) -> usize {
    index_map
        .and_then(|m| m.get(local_idx).copied())
        .unwrap_or(local_idx)
}

pub(super) fn ref_is_favorite(entry: &GitRefEntry, favs: &BTreeSet<String>) -> bool {
    favs.contains(&entry.full_ref)
        || favs.contains(&entry.name)
        || favs.contains(&format!("refs/heads/{}", entry.name))
        || favs.contains(&format!("refs/remotes/{}", entry.name))
        || favs.contains(&format!("refs/tags/{}", entry.name))
}
