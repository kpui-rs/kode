// @author kongweiguang
#![deny(unsafe_code)]

//! File-grouped collapsible search result tree with exact `TextHighlight` token overlays.

use crate::icons::KodeIcon;
use std::collections::BTreeMap;

use kode_core::search::{SearchHit, SearchViewMode};
use kode_core::search_groups::{
    GlobFilter, SearchGroupSummary, filter_hits_by_glob, group_search_hits, summarize_search_groups,
};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter, TextHighlight, TextHighlightKind};

pub(crate) use super::snippet::{SnippetBudgetLayout, compute_snippet_max_chars, format_hit_snippet};
use super::super::super::common::{RenderContext, spacer};
use super::SearchPanelActions;
use super::styles::SearchPanelStyles;
use crate::search_panel::view_state::{SearchTreeState, normalize_search_path};
use crate::workbench_app::shell_state::ListViewport;

const FILE_HEADER_KEY_BASE: u64 = 0x1000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
const HIT_ROW_KEY_BASE: u64 = 0x2000_0000; // TOKEN-ALLOW: LocalNodeKey namespace tag
use crate::workbench_app::chrome::tokens::SEARCH_ROW_HEIGHT_PX;

/// Resolves the live rendered width of the dock hosting the Search panel.
fn search_dock_width_px(context: &RenderContext<'_>) -> f32 {
    use crate::workbench_app::shell_state::{DockArea, PanelId};
    match context.shell.placement(PanelId::Search).zone.dock_area() {
        DockArea::Left => super::super::explorer::left_dock_width_px(context),
        DockArea::Right => context.w10.map_or(280.0, |w10| {
            let vis = crate::workbench_app::shell_state::SideDockVisibility {
                left: context.left_visible,
                right: context.right_visible,
            };
            w10.layout_prefs
                .effective_right_width(context.viewport.width.0, vis)
        }),
        DockArea::Bottom => context.viewport.width.0,
    }
}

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

/// Formats a right-aligned line number string so code snippets align vertically inside a group.
#[must_use]
pub(crate) fn format_line_number(line: u64) -> String {
    format!("{line:>4}")
}

/// Formats a crisp match count label for file group headers (e.g., `1 match`, `3 matches`).
#[must_use]
pub(crate) fn format_group_match_count(hit_count: usize) -> String {
    if hit_count == 1 {
        "1 match".to_owned()
    } else {
        format!("{hit_count} matches")
    }
}

/// Computes responsive `(basename_max_chars, parent_max_chars)` budgets for a file group header.
#[must_use]
pub(crate) fn compute_header_path_budgets(dock_width_px: f32, ui_font_size: u8) -> (usize, usize) {
    let width = if dock_width_px.is_finite() {
        dock_width_px.max(0.0)
    } else {
        0.0
    };
    let font_px = f32::from(
        crate::workbench_app::chrome::tokens::ui_scale_metrics(ui_font_size).ui_font_px,
    );
    let char_w = (font_px * 0.56).max(6.0);
    // Reserve chevron, file icon, count badge, dismiss button, and horizontal paddings.
    let available = (width - 148.0).max(0.0);
    let total = ((available / char_w).floor() as usize).clamp(18, 120);
    let basename_max = (total / 2).clamp(16, 48);
    let parent_max = total.saturating_sub(basename_max).clamp(8, 72);
    (basename_max, parent_max)
}

/// Controls visibility and interactivity of per-file replace controls on group headers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FileHeaderReplaceMode {
    pub(super) expanded: bool,
    pub(super) allowed: bool,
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
    replace_mode: FileHeaderReplaceMode,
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
                replace_mode,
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
    replace_mode: FileHeaderReplaceMode,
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
    let header_a11y = format!(
        "{} ({})",
        normalize_search_path(path),
        format_group_match_count(hit_count)
    );
    writer.a11y(SemanticRole::TreeItem, &header_a11y);
    writer.a11y_expand_state(if collapsed {
        kpui::prelude::SemanticExpandState::Collapsed
    } else {
        kpui::prelude::SemanticExpandState::Expanded
    });
    writer.icon_source(row_node.child(1), chevron.source(), context.styles.text.muted);
    let (file_icon_src, file_icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        basename,
        crate::icons::file_icons::EntryKind::File,
    );
    writer.icon_source(row_node.child(2), file_icon_src, file_icon_style);
    let (basename_max, parent_max) = compute_header_path_budgets(
        search_dock_width_px(context),
        context.shell.settings.v5.ui_font_size,
    );
    let shown_name = truncate_chars(basename, basename_max);
    writer.text_styled(row_node.child(3), context.styles.text.body, &shown_name);
    if !parent_dir.is_empty() {
        let unused_name = basename_max.saturating_sub(shown_name.chars().count());
        let parent_budget = parent_max.saturating_add(unused_name);
        if parent_budget >= 4 {
            let dimmed = truncate_left_chars(parent_dir, parent_budget);
            writer.text_styled(row_node.child(4), context.styles.text.dim, &dimmed);
        }
    }
    spacer(writer, context, row_node.child(5));
    let badge = format_group_match_count(hit_count);
    writer.begin_container(row_node.child(6), panel_styles.count_badge);
    // Use theme-adaptive body ink so the badge stays high-contrast on both Dark and Light palettes.
    writer.text_styled(row_node.child(7), context.styles.text.body, &badge);
    writer.end();
    if replace_mode.expanded && let Some(replace_file) = actions.replace_file_route {
        let (a11y_label, enabled) = (super::replace_in_file_a11y(), replace_mode.allowed && hit_count > 0);
        writer.begin_container(row_node.child(10), context.styles.shell.controls.header_icon_button);
        if enabled {
            writer.on_click(replace_file.bind(context.intern(path)));
        } else {
            writer.set_disabled(true);
        }
        writer.a11y(SemanticRole::Button, &a11y_label);
        writer.icon_source(row_node.child(11), KodeIcon::Refresh.source(), if enabled { context.styles.text.accent } else { context.styles.text.dim });
        writer.end();
    }
    if let Some(dismiss_file) = actions.dismiss_file_route {
        writer.begin_container(
            row_node.child(8),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(dismiss_file.bind(context.intern(path)));
        writer.a11y(SemanticRole::Button, "Exclude file");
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
    let snippet_max_chars = compute_snippet_max_chars(
        search_dock_width_px(context),
        context.shell.settings.v5.ui_font_size,
        SnippetBudgetLayout {
            flat,
            has_replace: actions.replace_current_route.is_some(),
            has_dismiss: actions.dismiss_hit_route.is_some(),
        },
    );
    let (snippet, highlight_range) = match snippets.get(&lookup_key) {
        Some(custom) => format_hit_snippet(
            &custom.line_text,
            custom.match_start_byte,
            custom.match_end_byte,
            snippet_max_chars,
        ),
        None => format_hit_snippet(
            &hit.matched_text,
            0,
            hit.matched_text.len(),
            snippet_max_chars,
        ),
    };
    let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
    writer.begin_container(row_node, context.styles.shell.dock.tree_row);
    writer.on_click(context.routes.open_location.bind(loc_id));
    if flat {
        let prefix = format!("{}:{} ", truncate_left_chars(&hit.path, 16), hit.line);
        writer.text_styled(row_node.child(1), context.styles.text.dim, &prefix);
    } else {
        let line_label = format_line_number(hit.line);
        writer.text_styled(row_node.child(2), panel_styles.line_number_col, &line_label);
    }
    writer.text_styled(row_node.child(3), context.styles.text.body, &snippet);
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
        let replace_a11y = crate::workbench_app::i18n::tr("search-replace-hit-a11y");
        writer.begin_container(
            row_node.child(5),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(replace_route.bind(loc_id));
        writer.a11y(SemanticRole::Button, &replace_a11y);
        writer.icon_source(
            row_node.child(6),
            KodeIcon::Refresh.source(),
            context.styles.text.accent,
        );
        writer.end();
    }
    if let Some(dismiss_route) = actions.dismiss_hit_route {
        writer.begin_container(
            row_node.child(7),
            context.styles.shell.controls.header_icon_button,
        );
        writer.on_click(dismiss_route.bind(loc_id));
        writer.a11y(SemanticRole::Button, "Exclude match");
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
