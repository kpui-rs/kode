// @author kongweiguang
#![deny(unsafe_code)]

//! File-grouped collapsible search result tree with exact `TextHighlight` token overlays.

use crate::icons::KodeIcon;
use std::collections::BTreeMap;

use kode_core::search::{SearchHit, SearchViewMode};
use kode_core::search_groups::{
    GlobFilter, SearchGroupSummary, filter_hits_by_glob, group_search_hits, summarize_search_groups,
};
use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextHighlightKind};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::super::common::{RenderContext, spacer};
use super::SearchPanelActions;
use super::styles::SearchPanelStyles;
use crate::search_panel::view_state::{SearchTreeState, normalize_search_path};
use crate::workbench_app::shell_state::ListViewport;

const FILE_HEADER_KEY_BASE: u64 = 0x1000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const HIT_ROW_KEY_BASE: u64 = 0x2000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
use crate::workbench_app::chrome::tokens::SEARCH_ROW_HEIGHT_PX;
const DEFAULT_SNIPPET_MAX_CHARS: usize = 18;

/// Optional trimmed single-line code snippet and exact matched token byte offsets for one hit.
#[derive(Clone, Debug, PartialEq, Eq)]
/// Bounded single-line context payload for one rendered search hit.
pub(crate) struct SearchHitSnippet {
    pub(crate) line_text: String,
    pub(crate) match_start_byte: usize,
    pub(crate) match_end_byte: usize,
}

/// Flattened render row produced from grouped and collapse-filtered search hits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GroupedSearchRow<'a> {
    FileHeader {
        path: String,
        basename: String,
        parent_dir: String,
        hit_count: usize,
        collapsed: bool,
        key: u64,
    },
    Hit {
        hit: &'a SearchHit,
        key: u64,
    },
}

/// Aggregate counters returned after filtering and grouping search hits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GroupedSearchStats {
    pub(crate) visible_files: usize,
    pub(crate) visible_matches: usize,
    pub(crate) row_count: usize,
}

/// Splits a workspace-relative path into `(basename, parent_dir)` after `/` normalization.
#[must_use]
pub(crate) fn split_display_path(path: &str) -> (String, String) {
    let normalized = normalize_search_path(path);
    match normalized.rsplit_once('/') {
        Some((parent, name)) => (name.to_owned(), parent.to_owned()),
        None => (normalized, String::new()),
    }
}

/// Filters `hits` via `GlobFilter`, groups them by normalized file path, and flattens visible rows.
///
/// Reuses `kode_core::search_groups::{filter_hits_by_glob, group_search_hits, summarize_search_groups}`
/// directly so grouping order and glob semantics stay aligned across backend and UI.
#[must_use]
pub(crate) fn build_grouped_rows<'a>(
    hits: &'a [SearchHit],
    filter: &GlobFilter,
    tree_state: &SearchTreeState,
) -> (
    Vec<GroupedSearchRow<'a>>,
    Vec<SearchGroupSummary>,
    GroupedSearchStats,
) {
    let filtered_refs = filter_hits_by_glob(hits, filter);
    let owned_filtered: Vec<SearchHit> = filtered_refs.into_iter().cloned().collect();
    let summaries = summarize_search_groups(&owned_filtered);
    let groups = group_search_hits(&owned_filtered);
    // Index original hits once in O(N log N) so grouped row reconstruction stays linear.
    let mut hit_lookup: BTreeMap<(String, u64, u64, &str), &SearchHit> = BTreeMap::new();
    for hit in hits {
        hit_lookup.entry((normalize_search_path(&hit.path), hit.line, hit.column, hit.matched_text.as_str())).or_insert(hit);
    }

    let mut rows = Vec::with_capacity(groups.len().saturating_add(owned_filtered.len()));
    let mut visible_matches = 0_usize;
    let mut next_hit_idx = 0_u64;

    for (group_idx, group) in groups.iter().enumerate() {
        let path_str = group.path.as_ref();
        let (basename, parent_dir) = split_display_path(path_str);
        let collapsed = tree_state.is_collapsed(path_str);
        let hit_count = group.hit_count();
        visible_matches = visible_matches.saturating_add(hit_count);
        rows.push(GroupedSearchRow::FileHeader {
            path: path_str.to_owned(),
            basename,
            parent_dir,
            hit_count,
            collapsed,
            key: FILE_HEADER_KEY_BASE.saturating_add(group_idx as u64),
        });
        if collapsed {
            continue;
        }
        for hit_ref in &group.hits {
            if let Some(&original) = hit_lookup.get(&(path_str.to_owned(), hit_ref.line, hit_ref.column, hit_ref.matched_text.as_str())) {
                rows.push(GroupedSearchRow::Hit {
                    hit: original,
                    key: HIT_ROW_KEY_BASE.saturating_add(next_hit_idx),
                });
                next_hit_idx = next_hit_idx.saturating_add(1);
            }
        }
    }

    let stats = GroupedSearchStats {
        visible_files: summaries.len(),
        visible_matches,
        row_count: rows.len(),
    };
    (rows, summaries, stats)
}

/// Formats a single-line hit snippet and computes grapheme-safe highlight byte bounds.
///
/// Leading whitespace is trimmed and long lines are windowed around the matched token so the
/// highlighted match stays visible even on multibyte CJK lines.
#[must_use]
pub(crate) fn format_hit_snippet(
    raw_line: &str,
    match_start_byte: usize,
    match_end_byte: usize,
    max_chars: usize,
) -> (String, Option<(u32, u32)>) {
    let single_line = raw_line
        .trim_end_matches(['\r', '\n'])
        .lines()
        .next()
        .unwrap_or("");
    let lead_trimmed = single_line.len() - single_line.trim_start().len();
    let content = single_line[lead_trimmed..].trim_end();
    if content.is_empty() {
        return (String::new(), None);
    }

    let max_len = max_chars.max(8);
    let raw_start = match_start_byte
        .saturating_sub(lead_trimmed)
        .min(content.len());
    let raw_end = match_end_byte
        .saturating_sub(lead_trimmed)
        .min(content.len());
    let has_match = raw_start < raw_end;
    let (rendered, text_offset, win_byte_start, window_len) =
        window_snippet_around_match(content, raw_start, raw_end, max_len);
    if !has_match {
        return (rendered, None);
    }
    let range = snap_highlight_range(
        &rendered,
        text_offset,
        raw_start.saturating_sub(win_byte_start).min(window_len),
        raw_end.saturating_sub(win_byte_start).min(window_len),
    );
    (rendered, range)
}

/// Windows `content` around `[raw_start, raw_end)` on grapheme boundaries with optional ellipses.
fn window_snippet_around_match(
    content: &str,
    raw_start: usize,
    raw_end: usize,
    max_len: usize,
) -> (String, usize, usize, usize) {
    let bounds = compute_grapheme_boundaries(content);
    let total_clusters = bounds.len().saturating_sub(1);
    let has_match = raw_start < raw_end;
    let (window_text, prefix_ellipsis, suffix_ellipsis, win_byte_start) =
        if total_clusters <= max_len {
            (content, false, false, 0_usize)
        } else if has_match {
            let match_start_c = bounds
                .partition_point(|&b| b <= raw_start)
                .saturating_sub(1);
            let match_end_c = bounds.partition_point(|&b| b < raw_end).min(total_clusters);
            let match_len_c = match_end_c.saturating_sub(match_start_c);
            let context_before = max_len.saturating_sub(match_len_c) / 3;
            let start_c = match_start_c
                .saturating_sub(context_before)
                .min(total_clusters.saturating_sub(max_len));
            let end_c = start_c.saturating_add(max_len).min(total_clusters);
            let bs = bounds[start_c];
            let be = bounds[end_c];
            (&content[bs..be], start_c > 0, end_c < total_clusters, bs)
        } else {
            let be = bounds[max_len.min(total_clusters)];
            (&content[..be], false, true, 0_usize)
        };
    let mut rendered = String::with_capacity(window_text.len() + 6);
    if prefix_ellipsis {
        rendered.push('…');
    }
    let text_offset = rendered.len();
    rendered.push_str(window_text);
    if suffix_ellipsis {
        rendered.push('…');
    }
    (rendered, text_offset, win_byte_start, window_text.len())
}

/// Snaps one slice-local byte range onto grapheme cluster boundaries inside `rendered`.
fn snap_highlight_range(
    rendered: &str,
    text_offset: usize,
    local_s: usize,
    local_e: usize,
) -> Option<(u32, u32)> {
    if local_s >= local_e {
        return None;
    }
    let bounds = compute_grapheme_boundaries(rendered);
    let target_s = text_offset.saturating_add(local_s);
    let target_e = text_offset.saturating_add(local_e);
    let s_idx = bounds.partition_point(|&b| b <= target_s).saturating_sub(1);
    let e_idx = bounds.partition_point(|&b| b < target_e);
    let snapped_s = bounds[s_idx];
    let snapped_e = bounds.get(e_idx).copied().unwrap_or(rendered.len());
    let (Ok(start), Ok(end)) = (u32::try_from(snapped_s), u32::try_from(snapped_e)) else {
        return None;
    };
    (start < end).then_some((start, end))
}

/// Formats a right-aligned line number string so code snippets align vertically inside a group.
#[must_use]
pub(crate) fn format_line_number(line: u64) -> String {
    format!("{line:>4}")
}

/// Emits the viewport-bounded grouped collapsible search tree with match highlights.
#[allow(
    clippy::too_many_arguments,
    reason = "Avoids heap allocations while passing pre-flattened rows, snippets, and styles"
)]
pub(super) fn emit_grouped_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    panel_styles: &SearchPanelStyles,
    rows: &[GroupedSearchRow<'_>],
    snippets: &BTreeMap<(String, u64, u64), SearchHitSnippet>,
    actions: &SearchPanelActions,
    view_mode: SearchViewMode,
    header_overhead_px: f32,
) {
    let display_rows: Vec<&GroupedSearchRow<'_>> = match view_mode {
        SearchViewMode::Tree => rows.iter().collect(),
        SearchViewMode::Flat => rows
            .iter()
            .filter(|row| matches!(row, GroupedSearchRow::Hit { .. }))
            .collect(),
    };
    let visible_rows = context.view.pane_heights.side_panel_visible_rows(
        context.view.pane_heights.search_px,
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        header_overhead_px,
        SEARCH_ROW_HEIGHT_PX,
    );
    let vp = ListViewport::new(
        context.shell.w6.scroll.search,
        visible_rows,
        2,
        display_rows.len(),
    );
    let range = vp.visible_range();
    let has_scroll = vp
        .scrollbar_thumb(visible_rows as f32 * SEARCH_ROW_HEIGHT_PX)
        .is_some();

    for row in &display_rows[range] {
        match row {
            GroupedSearchRow::FileHeader {
                path,
                basename,
                parent_dir,
                hit_count,
                collapsed,
                key,
            } => emit_file_header(
                writer,
                context,
                node.child(*key),
                panel_styles,
                path,
                basename,
                parent_dir,
                *hit_count,
                *collapsed,
                actions,
            ),
            GroupedSearchRow::Hit { hit, key } => emit_hit_row(
                writer,
                context,
                node.child(*key),
                panel_styles,
                hit,
                snippets,
                actions,
                view_mode == SearchViewMode::Flat,
            ),
        }
    }
    if has_scroll {
        writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
        writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
        writer.end();
    }
}

/// Emits a collapsible file header with chevron, file icon, basename, dimmed parent, count badge, and dismiss control.
#[allow(
    clippy::too_many_arguments,
    reason = "Passes borrowed path parts and badge style directly during emission"
)]
fn emit_file_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    panel_styles: &SearchPanelStyles,
    path: &str,
    basename: &str,
    parent_dir: &str,
    hit_count: usize,
    collapsed: bool,
    actions: &SearchPanelActions,
) {
    let chevron = if collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    writer.begin_container(row_node, context.styles.shell.dock.tree_row);
    if let Some(toggle_route) = actions.toggle_file_route {
        writer.on_click(toggle_route.bind(context.intern(path)));
    }
    writer.icon_source(row_node.child(1), chevron.source(), context.styles.text.muted);
    writer.icon_source(row_node.child(2), KodeIcon::File.source(), context.styles.text.muted);
    let shown_name = truncate_chars(basename, 16);
    writer.text_styled(row_node.child(3), context.styles.text.body, &shown_name);
    if !parent_dir.is_empty() {
        let parent_budget = 22_usize.saturating_sub(shown_name.chars().count()).min(12);
        if parent_budget >= 4 {
            let dimmed = truncate_left_chars(parent_dir, parent_budget);
            writer.text_styled(row_node.child(4), context.styles.text.dim, &dimmed);
        }
    }
    spacer(writer, context, row_node.child(5));
    let badge = hit_count.to_string();
    writer.begin_container(row_node.child(6), panel_styles.count_badge);
    writer.text_styled(row_node.child(7), context.styles.text.white, &badge);
    writer.end();
    if let Some(dismiss_file) = actions.dismiss_file_route {
        writer.begin_container(
            row_node.child(8),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(dismiss_file.bind(context.intern(path)));
        writer.icon_source(row_node.child(9), KodeIcon::Close.source(), context.styles.text.dim);
        writer.end();
    }
    writer.end();
}

/// Emits one hit row with line number (or `path:line` in flat mode), highlighted snippet, and real actions.
#[allow(
    clippy::too_many_arguments,
    reason = "Passes pre-interned hit coordinates and action routes directly without allocation"
)]
fn emit_hit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    panel_styles: &SearchPanelStyles,
    hit: &SearchHit,
    snippets: &BTreeMap<(String, u64, u64), SearchHitSnippet>,
    actions: &SearchPanelActions,
    flat: bool,
) {
    let lookup_key = (normalize_search_path(&hit.path), hit.line, hit.column);
    let (snippet, highlight_range) = match snippets.get(&lookup_key) {
        Some(custom) => format_hit_snippet(
            &custom.line_text,
            custom.match_start_byte,
            custom.match_end_byte,
            DEFAULT_SNIPPET_MAX_CHARS,
        ),
        None => format_hit_snippet(
            &hit.matched_text,
            0,
            hit.matched_text.len(),
            DEFAULT_SNIPPET_MAX_CHARS,
        ),
    };
    let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
    writer.begin_container(row_node, context.styles.shell.dock.tree_row);
    writer.on_click(context.routes.open_location.bind(loc_id));
    if flat {
        let prefix = format!("{}:{} ", truncate_left_chars(&hit.path, 16), hit.line);
        writer.text_styled(row_node.child(1), context.styles.text.dim, &prefix);
    } else {
        writer.text_static(row_node.child(1), context.styles.text.dim, "  ");
        let line_label = format_line_number(hit.line);
        writer.text_styled(row_node.child(2), panel_styles.line_number_col, &line_label);
    }
    writer.text_styled(row_node.child(3), context.styles.text.muted, &snippet);
    if let Some((start, end)) = highlight_range
        && let Ok(hl) = TextHighlight::new_checked(
            start,
            end,
            panel_styles.match_highlight_bg,
            TextHighlightKind::Background,
        )
    {
        writer.text_highlights(&[hl]);
    }
    spacer(writer, context, row_node.child(4));
    if let Some(replace_route) = actions.replace_current_route {
        writer.begin_container(
            row_node.child(5),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(replace_route.bind(loc_id));
        writer.text_static(row_node.child(6), context.styles.text.accent, "↺");
        writer.end();
    }
    if let Some(dismiss_route) = actions.dismiss_hit_route {
        writer.begin_container(
            row_node.child(7),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(dismiss_route.bind(loc_id));
        writer.icon_source(row_node.child(8), KodeIcon::Close.source(), context.styles.text.dim);
        writer.end();
    }
    writer.end();
}

/// Truncates a parent directory label safely at a Unicode character boundary.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

/// Truncates a directory path from the left so the nearest folder stays visible inside narrow docks.
fn truncate_left_chars(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let tail: String = text.chars().skip(total - keep).collect();
    format!("…{tail}")
}
