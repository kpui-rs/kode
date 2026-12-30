// @author kongweiguang

//! Single-row `28px` Git Log filter bar matching the reference layout:
//! `[Search Text or hash  .*  Cc]  [Branch v] [User v] [Date v] [Paths v] [sort] ... [Refresh] [Cherry-Pick] [Options]`.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, g3_action, spacer};
use super::super::LOG_HEADER_HEIGHT_PX;
use super::super::graph_lanes_ui::truncate_width;
use super::super::log_models::GitLogFilterDropdown;
use super::super::popups::GitLogW9Routes;
use super::super::repo_visuals::{CompactGlyph, emit_compact_glyph};
use super::super::winc_icons::{apply_fixed_h, apply_fixed_size, apply_fixed_w};
use super::super::winc_palette;
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};

const SEARCH_MIN_PX: f32 = 120.0;
const SEARCH_HARD_MIN_PX: f32 = 80.0;
const SEARCH_MAX_PX: f32 = 220.0;
const FILTER_BAR_PAD_X_PX: f32 = 14.0;
const FILTER_BAR_GAP_PX: f32 = 5.0;
const CHIP_PAD_X_PX: f32 = 12.0;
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
    let mut fixed = FILTER_BAR_PAD_X_PX + 80.0; // right icons + inline .* / Cc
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

/// Emits the single `28px` filter bar matching `ref-2` and `ref-3`.
pub(super) fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    list_header_w: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let count_text = if data.commits.is_empty() {
        String::new()
    } else {
        winc_palette::format_commit_count(data.commits.len(), data.has_more)
    };
    let bar = compute_filter_bar_layout(
        list_header_w,
        None,
        data.active_filter_count > 0,
        &count_text,
    );
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);

    emit_filter_search_box(writer, context, node.child(2), bar.search_w);
    emit_filter_dropdown_chips(writer, context, node, routes, bar.compact);

    // Sort direction icon button (`↓↑`).
    let sort_btn = node.child(11);
    let sort_oldest = data.sort_order.is_oldest_first();
    writer.begin_container(
        sort_btn,
        if sort_oldest {
            styles.diff_icon_btn_active
        } else {
            styles.diff_icon_btn
        },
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
        if sort_oldest {
            palette.text
        } else {
            palette.text_muted
        },
    );
    writer.end();

    if data.active_filter_count > 0 {
        let clear = node.child(9);
        writer.begin_container(clear, styles.log_chip);
        writer.on_click(g3_action(context, G3Command::GitLogClearFilters));
        writer.text_styled(clear.child(1), context.styles.text.accent, &tr("git-log-clear-short"));
        writer.end();
    }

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
    // Right-aligned muted total commit counter (localized via `git-log-commit-count`).
    if show_count {
        writer.text_styled(node.child(15), context.styles.text.dim, count_text);
        writer.a11y(SemanticRole::Region, count_text);
        let gap = node.child(16);
        writer.begin_container(gap, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, 6.0);
        writer.end();
    }

    // Right utility icons: Refresh, Cherry-Pick, View/Filter options.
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
    apply_fixed_h(writer, 18.0);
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
    let palette = winc_palette(context);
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

fn emit_filter_dropdown_chips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    compact: bool,
) {
    let data = &context.view.git_log;
    let filter = &data.filter;
    let items = [
        (5_u64, tr("git-filter-branch"), filter.branch.as_deref(), GitLogFilterDropdown::Branch),
        (6, tr("git-filter-user"), filter.author.as_deref(), GitLogFilterDropdown::Author),
        (7, tr("git-filter-date"), filter.date_from.as_deref(), GitLogFilterDropdown::Date),
        (8, tr("git-w21-paths"), filter.path.as_deref(), GitLogFilterDropdown::Path),
    ];
    for (child_id, name, value, dropdown) in items {
        let active = value.is_some() || data.active_dropdown == dropdown;
        dropdown_chip(
            writer,
            context,
            node.child(child_id),
            FilterChipProps {
                name: &name,
                value,
                active,
                dropdown,
                compact,
            },
            routes,
        );
    }
}

struct FilterChipProps<'a> {
    name: &'a str,
    value: Option<&'a str>,
    active: bool,
    dropdown: GitLogFilterDropdown,
    compact: bool,
}

fn dropdown_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: FilterChipProps<'_>,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let label = if let Some(val) = props.value {
        if props.compact {
            format!("{} \u{25be}", props.name)
        } else {
            format!("{} {} \u{25be}", props.name, truncate_width(val, 10))
        }
    } else {
        format!("{} \u{25be}", props.name)
    };
    writer.begin_container(node, if props.active { styles.log_chip_active } else { styles.log_chip });
    apply_fixed_h(writer, 22.0);
    if let Some(route) = routes.toggle_dropdown {
        writer.on_click(route.bind(props.dropdown.raw()));
    }
    let fg = if props.active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.text_styled(node.child(1), fg, &label);
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_bar_fits_1280px_viewport_cleanly() {
        let list_w = 623.0;
        for (repo, has_clear, count) in [
            (None, false, "1 commit"),
            (None, true, "100+ commits"),
            (Some("repo-alpha"), false, "1 commit"),
        ] {
            let layout = compute_filter_bar_layout(list_w, repo, has_clear, count);
            assert!(layout.estimated_total_w <= list_w + 0.5);
            assert!(layout.search_w >= SEARCH_HARD_MIN_PX);
        }
    }

    #[test]
    fn filter_bar_expands_on_wide_panes_and_stays_bounded_on_narrow_panes() {
        let wide = compute_filter_bar_layout(920.0, None, false, "12 commits");
        assert!(!wide.compact);
        assert!(wide.estimated_total_w <= 920.0 + 0.5);

        let narrow = compute_filter_bar_layout(380.0, Some("repo-alpha"), false, "1 commit");
        assert!(narrow.compact);
        assert_eq!(narrow.search_w, SEARCH_HARD_MIN_PX);
    }

    #[test]
    fn filter_and_refs_search_styles_clip_and_ellipsize_single_line() {
        use kpui::prelude::{HeadlessHost, Px, Size, Sizing, WindowId};
        use kpui::style::{Overflow, OverflowAxes, TextOverflow};
        use kpui::types::WhiteSpace;

        let dir = std::env::temp_dir().join(format!(
            "kode-w21-gitlog-filter-clip-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let table = session.runtime.style_table();
        let expected_grow_min_zero = Sizing::Grow {
            weight: 1.0,
            min: Some(Px(0.0)),
            max: None,
        };
        let clipped_input_count = (0..table.len())
            .filter_map(|i| table.get(kpui::prelude::StyleId(i as u32)).ok())
            .filter(|entry| {
                entry.cursor() == Some(kpui::prelude::CursorIcon::Text)
                    && entry.paint().border_widths().left == Px(1.0)
                    && entry.layout().height() == Sizing::Fixed(Px(26.0))
                    && entry.layout().overflow() == OverflowAxes::all(Overflow::Clip)
                    && entry.layout().width() == expected_grow_min_zero
            })
            .count();
        assert!(clipped_input_count >= 1);

        let ellipsis_nowrap_count = (0..table.len())
            .filter_map(|i| table.get(kpui::prelude::StyleId(i as u32)).ok())
            .filter(|entry| {
                entry.layout().overflow() == OverflowAxes::all(Overflow::Clip)
                    && entry.layout().text_overflow() == TextOverflow::Ellipsis
                    && entry.paint().white_space() == WhiteSpace::NoWrap
                    && entry.layout().width() == expected_grow_min_zero
            })
            .count();
        assert!(ellipsis_nowrap_count >= 2);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
