// @author kongweiguang

//! 1:1 Winc aligned `36px` Git Log filter bar: search box, 4 dropdown pills, clear, and commit count.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, g3_action, spacer};
use super::super::LOG_HEADER_HEIGHT_PX;
use super::super::graph_lanes_ui::truncate_width;
use super::super::log_models::GitLogFilterDropdown;
use super::super::popups::GitLogW9Routes;
use super::super::winc_icons::{apply_fixed_h, apply_fixed_w};
use super::super::winc_palette::format_commit_count;
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};

/// Winc search box responsive bounds matching `SEARCH_MIN..=SEARCH_MAX` in `parts.rs`.
const SEARCH_MIN_PX: f32 = 120.0;
const SEARCH_HARD_MIN_PX: f32 = 72.0;
const SEARCH_MAX_PX: f32 = 220.0;
const SEARCH_ROOMY_PX: f32 = 760.0;
const SEARCH_SPAN_PX: f32 = 240.0;
const FILTER_BAR_PAD_X_PX: f32 = 18.0;
const FILTER_BAR_GAP_PX: f32 = 6.0;
const CHIP_PAD_X_PX: f32 = 16.0;
const AVG_CHAR_PX: f32 = 6.2;

/// Resolved responsive sizing for the `36px` Git Log filter bar so its commit count never
/// collides with or clips into the adjacent Details header (`Commit <hash>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FilterBarLayout {
    pub(super) search_w: f32,
    pub(super) compact: bool,
    pub(super) repo_max_chars: usize,
    pub(super) show_count: bool,
    pub(super) estimated_total_w: f32,
}

/// Estimates the rendered width of one filter chip or label using conservative UI font metrics.
fn approx_text_w(text: &str) -> f32 {
    text.chars().count() as f32 * AVG_CHAR_PX
}

/// Inputs controlling the estimated width of all non-search filter bar items.
#[derive(Clone, Copy)]
struct FixedItemsSpec<'a> {
    compact: bool,
    repo_label: Option<&'a str>,
    repo_max_chars: usize,
    has_clear: bool,
    count_text: &'a str,
    show_count: bool,
}

/// Estimates total chip + padding + count width for the chosen compact/full mode.
fn fixed_items_width(spec: FixedItemsSpec<'_>) -> f32 {
    let labels = if spec.compact {
        ["Branch \u{25be}", "Author \u{25be}", "Date \u{25be}", "Path \u{25be}"]
    } else {
        ["Branch All \u{25be}", "Author All \u{25be}", "Date All \u{25be}", "Path All \u{25be}"]
    };
    let mut item_count = 1 + labels.len(); // search + 4 dropdown chips
    let mut width = FILTER_BAR_PAD_X_PX;
    for label in labels {
        width += approx_text_w(label) + CHIP_PAD_X_PX;
    }
    if let Some(repo) = spec.repo_label {
        let shown = truncate_width(repo, spec.repo_max_chars);
        width += approx_text_w(&shown) + CHIP_PAD_X_PX;
        item_count += 1;
    }
    if spec.has_clear {
        let clear_label = if spec.compact { "Clear" } else { "Clear filter" };
        width += approx_text_w(clear_label) + CHIP_PAD_X_PX;
        item_count += 1;
    }
    if spec.show_count && !spec.count_text.is_empty() {
        width += approx_text_w(spec.count_text) + 8.0;
        item_count += 1;
    }
    // Account for the trailing spacer + gaps between every adjacent child.
    width + item_count as f32 * FILTER_BAR_GAP_PX
}

/// Computes a non-overlapping filter bar layout for `list_header_w`.
pub(super) fn compute_filter_bar_layout(
    list_header_w: f32,
    repo_label: Option<&str>,
    has_clear: bool,
    count_text: &str,
) -> FilterBarLayout {
    let desired_search = search_width_px(list_header_w);
    let full_fixed = fixed_items_width(FixedItemsSpec {
        compact: false,
        repo_label,
        repo_max_chars: 14,
        has_clear,
        count_text,
        show_count: true,
    });
    let use_full = list_header_w >= 720.0 && full_fixed + SEARCH_MIN_PX <= list_header_w;
    let compact = !use_full;
    let mut repo_max_chars = if list_header_w < 580.0 { 8 } else { 12 };
    let mut show_count = true;
    let mut fixed = fixed_items_width(FixedItemsSpec {
        compact,
        repo_label,
        repo_max_chars,
        has_clear,
        count_text,
        show_count,
    });
    if fixed + SEARCH_MIN_PX > list_header_w && repo_label.is_some() {
        repo_max_chars = 8;
        fixed = fixed_items_width(FixedItemsSpec {
            compact,
            repo_label,
            repo_max_chars,
            has_clear,
            count_text,
            show_count,
        });
    }
    if list_header_w - fixed < SEARCH_HARD_MIN_PX && list_header_w < 420.0 {
        show_count = false;
        fixed = fixed_items_width(FixedItemsSpec {
            compact,
            repo_label,
            repo_max_chars,
            has_clear,
            count_text,
            show_count,
        });
    }
    let avail_search = (list_header_w - fixed).max(SEARCH_HARD_MIN_PX);
    let search_w = desired_search.min(avail_search).max(SEARCH_HARD_MIN_PX);
    FilterBarLayout {
        search_w,
        compact,
        repo_max_chars,
        show_count,
        estimated_total_w: fixed + search_w,
    }
}

/// Computes responsive Winc search box width (`120..=220px`) for `list_header_w`.
pub(super) fn search_width_px(list_header_w: f32) -> f32 {
    let t = ((list_header_w - (SEARCH_ROOMY_PX - SEARCH_SPAN_PX)) / SEARCH_SPAN_PX).clamp(0.0, 1.0);
    (SEARCH_MIN_PX + (SEARCH_MAX_PX - SEARCH_MIN_PX) * t).round()
}

/// Emits Winc's `36px` list header bar: `[Search] [Branch ▾] [Author ▾] [Date ▾] [Path ▾] [Clear] ... [N commits]`.
pub(super) fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    routes: GitLogW9Routes,
    list_header_w: f32,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let filter = &data.filter;
    let count_text = if data.loading && data.commits.is_empty() {
        tr("git-log-loading-short")
    } else {
        format_commit_count(data.commits.len(), data.has_more)
    };
    let active_repo_name = if context.shell.w6.git_multi.is_multi_repo() {
        let multi = &context.shell.w6.git_multi;
        let idx = multi.log_filter_repo_index.or(multi.active_index).unwrap_or(0);
        multi.repos.get(idx).map(|r| r.name.as_str())
    } else {
        None
    };
    let bar = compute_filter_bar_layout(
        list_header_w,
        active_repo_name,
        data.active_filter_count > 0,
        &count_text,
    );
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);

    let query_node = node.child(2);
    writer.begin_container(query_node, context.styles.shell.dock.input);
    apply_fixed_w(writer, bar.search_w);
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
    writer.end();

    if let Some(repo_name) = active_repo_name {
        let repo_label = truncate_width(repo_name, bar.repo_max_chars);
        let chip = node.child(4);
        writer.begin_container(chip, styles.log_chip_active);
        writer.text_styled(chip.child(1), context.styles.text.accent, &repo_label);
        writer.end();
    }
    emit_filter_dropdown_chips(writer, context, node, routes, bar.compact);

    if data.active_filter_count > 0 {
        let clear = node.child(9);
        let clear_label = if bar.compact {
            tr("git-log-clear-short")
        } else {
            tr("git-log-clear-filter")
        };
        writer.begin_container(clear, styles.log_chip);
        writer.on_click(g3_action(context, G3Command::GitLogClearFilters));
        writer.text_styled(clear.child(1), context.styles.text.accent, &clear_label);
        writer.end();
    }

    spacer(writer, context, node.child(10));

    if bar.show_count {
        writer.text_styled(node.child(12), context.styles.text.dim, &count_text);
    }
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
        (6, tr("git-filter-author"), filter.author.as_deref(), GitLogFilterDropdown::Author),
        (7, tr("git-filter-date"), filter.date_from.as_deref(), GitLogFilterDropdown::Date),
        (8, tr("git-filter-path"), filter.path.as_deref(), GitLogFilterDropdown::Path),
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
    let label = if props.compact {
        format!("{} \u{25be}", props.name)
    } else if let Some(val) = props.value {
        format!("{} {} \u{25be}", props.name, truncate_width(val, 12))
    } else {
        format!("{} {} \u{25be}", props.name, tr("git-date-all"))
    };
    writer.begin_container(
        node,
        if props.active {
            styles.log_chip_active
        } else {
            styles.log_chip
        },
    );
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
    fn filter_bar_fits_1280px_viewport_without_clipping_commit_count() {
        // Default 1280px viewport leaves ~623px for the center Git Log pane.
        let list_w = 623.0;
        for (repo, has_clear, count) in [
            (None, false, "1 commit"),
            (None, false, "42 commits"),
            (None, true, "100+ commits"),
            (Some("repo-alpha"), false, "1 commit"),
            (Some("very-long-repository-name"), true, "128+ commits"),
        ] {
            let layout = compute_filter_bar_layout(list_w, repo, has_clear, count);
            assert!(
                layout.show_count,
                "commit count must stay visible at 1280px for repo={repo:?} clear={has_clear}"
            );
            assert!(
                layout.estimated_total_w <= list_w + 0.5,
                "filter bar overflowed {list_w}px for repo={repo:?} clear={has_clear} count={count}: {layout:?}"
            );
            assert!(layout.search_w >= SEARCH_HARD_MIN_PX);
        }
    }

    #[test]
    fn filter_bar_expands_on_wide_panes_and_stays_bounded_on_narrow_panes() {
        let wide = compute_filter_bar_layout(920.0, None, false, "12 commits");
        assert!(!wide.compact);
        assert!(wide.show_count);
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
            "kode-w17-gitlog-filter-clip-{}",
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
        assert!(
            clipped_input_count >= 1,
            "expected dock.input style with Overflow::Clip and grow_min_zero"
        );

        let ellipsis_nowrap_count = (0..table.len())
            .filter_map(|i| table.get(kpui::prelude::StyleId(i as u32)).ok())
            .filter(|entry| {
                entry.layout().overflow() == OverflowAxes::all(Overflow::Clip)
                    && entry.layout().text_overflow() == TextOverflow::Ellipsis
                    && entry.paint().white_space() == WhiteSpace::NoWrap
                    && entry.layout().width() == expected_grow_min_zero
            })
            .count();
        assert!(
            ellipsis_nowrap_count >= 2,
            "expected clipped NoWrap ellipsis styles for Git Log filter text & placeholder"
        );
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
