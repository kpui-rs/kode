// @author kongweiguang

//! Single-row `28px` Git Log filter bar matching the reference layout:
//! `[Search Text or hash  .*  Cc]  [Branch v] [User v] [Date v] [Paths v] [sort] ... [Refresh] [Cherry-Pick] [Options]`.

use kpui::kit::{FilterChip, FilterChipBar, FilterChipBarConfig, FilterChipBarStyles};
use kpui::prelude::{NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, g3_action, spacer};
use super::super::log_models::{DatePreset, GitLogFilterDropdown, format_filter_chip_label};
use super::super::popups::GitLogW9Routes;
use super::super::repo_visuals::{CompactGlyph, emit_compact_glyph};
use super::super::graph_icons::{apply_fixed_h, apply_fixed_size, apply_fixed_w};
use super::super::graph_palette;
use super::super::{LOG_HEADER_HEIGHT_PX, LOG_RAIL_WIDTH_PX};
use super::layout_math::RENDERED_MIN_REFS_W_PX;
use crate::icons::KodeIcon;
use crate::theme::metrics::{PANEL_GAP, SPLITTER_HIT_PX, STRIPE_W};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};
use crate::workbench_app::shell_state::{STATUSBAR_HEIGHT_PX, split_bottom_height};

const SEARCH_MIN_PX: f32 = 120.0;
const SEARCH_HARD_MIN_PX: f32 = 80.0;
const SEARCH_MAX_PX: f32 = 220.0;
const FILTER_BAR_PAD_X_PX: f32 = 14.0;
const FILTER_BAR_PAD_LEFT_PX: f32 = 10.0;
const FILTER_BAR_GAP_PX: f32 = 6.0;
const CHIP_PAD_X_PX: f32 = 16.0;
const CHIP_HEIGHT_PX: f32 = 22.0;
const GIT_HEADER_HEIGHT_PX: f32 = 30.0;
const AVG_CHAR_PX: f32 = 6.2;

/// Resolved responsive sizing for the `28px` Git Log filter bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FilterBarLayout {
    pub(super) search_w: f32,
    pub(super) compact: bool,
    pub(super) repo_max_chars: usize,
    pub(super) show_count: bool,
    pub(super) estimated_total_w: f32,
}

fn approx_text_w(text: &str) -> f32 {
    text.chars().count() as f32 * AVG_CHAR_PX
}

pub(super) fn compute_filter_bar_layout(
    list_header_w: f32,
    _repo_label: Option<&str>,
    has_clear: bool,
    count_text: &str,
) -> FilterBarLayout {
    let desired_search = search_width_px(list_header_w);
    let compact = list_header_w < 720.0;
    let labels = ["Branch \u{25be}", "User \u{25be}", "Date \u{25be}", "Paths \u{25be}"];
    let mut fixed = FILTER_BAR_PAD_X_PX + 80.0;
    for label in labels {
        fixed += approx_text_w(label) + CHIP_PAD_X_PX + FILTER_BAR_GAP_PX;
    }
    if has_clear {
        fixed += approx_text_w("Clear") + CHIP_PAD_X_PX + FILTER_BAR_GAP_PX;
    }
    let show_count = !compact && !count_text.is_empty();
    if show_count {
        fixed += approx_text_w(count_text) + 12.0;
    }
    let avail = (list_header_w - fixed).max(SEARCH_HARD_MIN_PX);
    let search_w = desired_search.min(avail).max(SEARCH_HARD_MIN_PX);
    FilterBarLayout {
        search_w,
        compact,
        repo_max_chars: 10,
        show_count,
        estimated_total_w: (fixed + search_w).min(list_header_w.max(SEARCH_HARD_MIN_PX)),
    }
}

pub(super) fn search_width_px(list_header_w: f32) -> f32 {
    let t = ((list_header_w - 500.0) / 260.0).clamp(0.0, 1.0);
    (SEARCH_MIN_PX + (SEARCH_MAX_PX - SEARCH_MIN_PX) * t).round()
}

/// Resolves the active display value for each of the 4 filter chips.
pub(crate) fn chip_display_value(
    branch: Option<&str>,
    author: Option<&str>,
    date_preset: DatePreset,
    date_from: Option<&str>,
    path: Option<&str>,
    dropdown: GitLogFilterDropdown,
) -> Option<String> {
    match dropdown {
        GitLogFilterDropdown::Branch => branch.filter(|s| !s.trim().is_empty()).map(str::to_owned),
        GitLogFilterDropdown::Author => author.filter(|s| !s.trim().is_empty()).map(str::to_owned),
        GitLogFilterDropdown::Date => {
            if date_preset.is_active() {
                Some(date_preset.label())
            } else {
                date_from.filter(|s| !s.trim().is_empty()).map(str::to_owned)
            }
        }
        GitLogFilterDropdown::Path => path.filter(|s| !s.trim().is_empty()).map(str::to_owned),
        GitLogFilterDropdown::None => None,
    }
}

/// Computes the estimated screen rect of one filter chip so popovers anchor directly to it.
pub(crate) fn estimate_filter_chip_rect(
    context: &RenderContext<'_>,
    dropdown: GitLogFilterDropdown,
) -> Rect<Px> {
    let vw = context.viewport.width.0;
    let vh = context.viewport.height.0;
    let bottom_h = context
        .view
        .pane_heights
        .git_log_px
        .filter(|h| h.is_finite() && *h > 0.0)
        .map_or_else(
            || split_bottom_height(vh, context.diff_toolbar),
            |body_h| body_h + GIT_HEADER_HEIGHT_PX + 1.0,
        );
    let bar_y = (vh - STATUSBAR_HEIGHT_PX - bottom_h + GIT_HEADER_HEIGHT_PX + 1.0).max(0.0);
    let panes = crate::workbench_app::layout_prefs::GitPaneVisibility {
        refs_visible: !context.shell.git_tree_collapsed,
        details_visible: !context.shell.git_details_collapsed,
    };
    let refs_w = if panes.refs_visible {
        context
            .w10
            .map_or(super::super::LOG_BRANCHES_WIDTH_PX, |w| {
                w.layout_prefs.effective_git_refs_width(vw, panes)
            })
            .max(RENDERED_MIN_REFS_W_PX)
            + SPLITTER_HIT_PX
    } else {
        0.0
    };
    let list_w = super::estimate_list_width(context, context.view.git_log.commits.is_empty());
    let data = &context.view.git_log;
    let count_text = format_live_count_text(data);
    let bar = compute_filter_bar_layout(list_w, None, data.active_filter_count > 0, &count_text);
    let mut x = STRIPE_W + PANEL_GAP + LOG_RAIL_WIDTH_PX + 1.0 + refs_w + FILTER_BAR_PAD_LEFT_PX
        + bar.search_w + FILTER_BAR_GAP_PX;
    let chips = [
        (GitLogFilterDropdown::Branch, tr("git-filter-branch")),
        (GitLogFilterDropdown::Author, tr("git-filter-user")),
        (GitLogFilterDropdown::Date, tr("git-filter-date")),
        (GitLogFilterDropdown::Path, tr("git-w21-paths")),
    ];
    for (kind, name) in chips {
        let val = chip_display_value(
            data.filter.branch.as_deref(),
            data.filter.author.as_deref(),
            data.active_date_preset,
            data.filter.date_from.as_deref(),
            data.filter.path.as_deref(),
            kind,
        );
        let label = format_filter_chip_label(&name, val.as_deref(), bar.compact);
        let w = approx_text_w(&label) + CHIP_PAD_X_PX;
        if kind == dropdown {
            return Rect {
                origin: Point::new(Px(x), Px(bar_y + (LOG_HEADER_HEIGHT_PX - CHIP_HEIGHT_PX) * 0.5)),
                size: Size::new(Px(w), Px(CHIP_HEIGHT_PX)),
            };
        }
        x += w + FILTER_BAR_GAP_PX;
    }
    Rect {
        origin: Point::new(Px(x), Px(bar_y + 3.0)),
        size: Size::new(Px(64.0), Px(CHIP_HEIGHT_PX)),
    }
}

fn format_live_count_text(data: &crate::workbench_app::controller::GitLogViewData) -> String {
    if data.commits.is_empty() {
        if data.available && !data.loading && data.active_filter_count > 0 {
            graph_palette::format_commit_count(0, false)
        } else {
            String::new()
        }
    } else {
        graph_palette::format_commit_count(data.commits.len(), data.has_more)
    }
}

/// Formats one chip label without the trailing Unicode chevron when `FilterChipBar` draws the icon.
pub(super) fn format_chip_text(name: &str, value: Option<&str>, compact: bool) -> String {
    let with_chevron = format_filter_chip_label(name, value, compact);
    with_chevron
        .strip_suffix(" \u{25be}")
        .unwrap_or(&with_chevron)
        .to_owned()
}

/// Emits the single `28px` filter bar matching the workbench layout.
pub(super) fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    list_header_w: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = graph_palette(context);
    let data = &context.view.git_log;
    let count_text = format_live_count_text(data);
    let bar = compute_filter_bar_layout(
        list_header_w,
        None,
        data.active_filter_count > 0,
        &count_text,
    );
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);

    emit_filter_search_box(writer, context, node.child(2), bar.search_w);
    emit_filter_chip_bar(writer, context, node.child(5), routes, bar.compact);

    let sort_btn = node.child(11);
    let sort_oldest = data.sort_order.is_oldest_first();
    writer.begin_container(
        sort_btn,
        if sort_oldest { styles.diff_icon_btn_active } else { styles.diff_icon_btn },
    );
    apply_fixed_size(writer, 22.0, 22.0);
    writer.a11y(SemanticRole::Button, &data.sort_order.label());
    writer.on_click(
        context.routes.git_log_select_branch.bind(
            crate::workbench_app::controller::GitLogController::ref_toggle_sort_order_payload(),
        ),
    );
    emit_compact_glyph(
        writer,
        sort_btn.child(1),
        context.styles.shell.frame.fit_row,
        CompactGlyph::SortArrows,
        if sort_oldest { palette.text } else { palette.text_muted },
    );
    writer.end();

    spacer(writer, context, node.child(10));
    emit_right_utility_controls(writer, context, node, routes, bar.show_count, &count_text);
    writer.end();
}

fn emit_right_utility_controls(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    show_count: bool,
    count_text: &str,
) {
    let data = &context.view.git_log;
    if show_count {
        writer.text_styled(node.child(15), context.styles.text.dim, count_text);
        writer.a11y(SemanticRole::Region, count_text);
        let gap = node.child(16);
        writer.begin_container(gap, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, 6.0);
        writer.end();
    }
    emit_right_icon(
        writer,
        context,
        node.child(12),
        CompactGlyph::Refresh,
        &tr("git-commit-refresh"),
        false,
        g3_action(context, G3Command::GitLogRefresh),
    );
    let can_cherry = data.selected_handle.is_some()
        && !data.virtual_row_selected
        && routes.open_commit_menu.is_some();
    let cherry_action = match (can_cherry, data.selected_handle, routes.open_commit_menu) {
        (true, Some(h), Some(route)) => route.bind(h.raw()),
        _ => command_action(context, Command::Noop),
    };
    emit_right_icon(
        writer,
        context,
        node.child(13),
        CompactGlyph::CherryPick,
        &tr("git-w21-cherry-pick"),
        false,
        cherry_action,
    );
    emit_right_icon(
        writer,
        context,
        node.child(14),
        CompactGlyph::Settings,
        &tr("git-w21-rail-settings"),
        context.shell.git_options_open,
        g3_action(context, G3Command::GitLogToggleOptions),
    );
}

fn emit_filter_search_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    query_node: NodeKey,
    search_w: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let filter = &context.view.git_log.filter;
    writer.begin_container(query_node, context.styles.shell.dock.input);
    apply_fixed_size(writer, search_w, 22.0);
    writer.on_click(command_action(context, Command::FocusGitLogFilter));
    writer.icon_source(
        query_node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    let live_query = if !context.shell.w6.git_log_query.is_empty() {
        context.shell.w6.git_log_query.as_str()
    } else {
        filter.query.as_str()
    };
    let clipped: String = live_query.chars().take(120).collect();
    let placeholder = tr("git-filter-query-hint");
    let (query_label, query_style) = if live_query.trim().is_empty() {
        (placeholder.as_str(), styles.log_filter_placeholder)
    } else {
        (clipped.as_str(), styles.log_filter_text)
    };
    writer.text_styled(query_node.child(2), query_style, query_label);
    emit_inline_toggle(writer, context, query_node.child(3), ".*", filter.regex, G3Command::GitLogToggleRegex);
    emit_inline_toggle(writer, context, query_node.child(4), "Cc", filter.case_sensitive, G3Command::GitLogToggleCase);
    writer.end();
}

fn emit_inline_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    text: &str,
    active: bool,
    cmd: G3Command,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, if active { styles.log_chip_active } else { styles.log_chip });
    apply_fixed_h(writer, crate::workbench_app::chrome::tokens::GIT_LOG_FILTER_TRIGGER_H.0);
    writer.a11y(SemanticRole::Button, text);
    writer.on_click(g3_action(context, cmd));
    writer.text_styled(
        node.child(1),
        if active { context.styles.text.accent } else { context.styles.text.dim },
        text,
    );
    writer.end();
}

fn emit_right_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    glyph: CompactGlyph,
    tooltip: &str,
    active: bool,
    action: kpui::prelude::BoundAction,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = graph_palette(context);
    writer.begin_container(node, if active { styles.diff_icon_btn_active } else { styles.diff_icon_btn });
    apply_fixed_size(writer, 22.0, 22.0);
    writer.a11y(SemanticRole::Button, tooltip);
    writer.on_click(action);
    emit_compact_glyph(
        writer,
        node.child(1),
        context.styles.shell.frame.fit_row,
        glyph,
        if active { palette.text } else { palette.text_muted },
    );
    writer.end();
}

/// Emits the 4 dropdown filter chips and optional `Clear` action via `kpui_kit::FilterChipBar`.
fn emit_filter_chip_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    compact: bool,
) {
    let data = &context.view.git_log;
    let filter = &data.filter;
    let items = [
        (tr("git-filter-branch"), GitLogFilterDropdown::Branch),
        (tr("git-filter-user"), GitLogFilterDropdown::Author),
        (tr("git-filter-date"), GitLogFilterDropdown::Date),
        (tr("git-w21-paths"), GitLogFilterDropdown::Path),
    ];
    let chips: Vec<FilterChip> = items
        .into_iter()
        .map(|(name, dropdown)| {
            let value = chip_display_value(
                filter.branch.as_deref(),
                filter.author.as_deref(),
                data.active_date_preset,
                filter.date_from.as_deref(),
                filter.path.as_deref(),
                dropdown,
            );
            let active = value.is_some() || data.active_dropdown == dropdown;
            let text = format_chip_text(&name, value.as_deref(), compact);
            let a11y = format_filter_chip_label(&name, value.as_deref(), false);
            let mut chip = FilterChip::new(text)
                .with_active(active)
                .with_dropdown(true)
                .with_a11y_label(a11y);
            if let Some(route) = routes.toggle_dropdown {
                chip = chip.with_action(route.bind(dropdown.raw()));
            }
            chip
        })
        .collect();
    let mut config = FilterChipBarConfig::new(chips).with_a11y_label(tr("git-filter-query-hint"));
    if data.active_filter_count > 0 {
        config = config
            .with_clear_action(
                tr("git-log-clear-short"),
                g3_action(context, G3Command::GitLogClearFilters),
            )
            .with_clear_a11y_label(tr("git-log-clear-short"));
    }
    let styles = &context.styles.shell.git_diff;
    let chip_styles = FilterChipBarStyles::uniform(context.styles.shell.frame.fit_row)
        .with_chip(styles.log_chip)
        .with_active_chip(styles.log_chip_active)
        .with_disabled_chip(styles.log_chip)
        .with_label(context.styles.text.muted)
        .with_active_label(context.styles.text.accent)
        .with_count(context.styles.text.dim)
        .with_active_count(context.styles.text.accent)
        .with_icon(context.styles.text.muted)
        .with_active_icon(context.styles.text.accent)
        .with_clear_button(styles.log_chip)
        .with_clear_label(context.styles.text.accent);
    FilterChipBar::new(config).emit(writer, node, chip_styles);
}

#[cfg(test)]
#[path = "filter_bar_tests.rs"]
mod tests;
