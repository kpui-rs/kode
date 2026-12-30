// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored interactive popovers for the 4 Git Log filter chips (`Branch`, `User`, `Date`, `Paths`).

use kode_core::i18n::ArgValue;
use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
use kpui::prelude::{BoundAction, NodeKey, Point, Px, Rect, Route, SemanticRole, Size, SlotWriter};

use super::super::bottom::git_log::log_models::{DatePreset, GitLogFilterDropdown};
use super::super::bottom::git_log::{GitLogW9Routes, estimate_filter_chip_rect};
use super::super::common::{RenderContext, command_action, key, spacer};
use super::context_menu::{
    AnchorSlot, clamp_menu_placement, emit_anchored_popup, estimate_menu_height,
    status_bar_safe_viewport,
};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

const POPOVER_MAX_ITEMS: usize = 12;
const POPOVER_MIN_W_PX: f32 = 240.0;

/// Computes the clamped logical popup origin directly above or below the clicked filter chip.
#[must_use]
pub(crate) fn compute_filter_popover_origin(
    trigger: Rect<Px>,
    estimated_rows: usize,
    viewport: Size<Px>,
    _scale_factor: f64,
) -> Point<Px> {
    let popup_w = tokens::GIT_LOG_POPUP_W.0.max(POPOVER_MIN_W_PX);
    let popup_h = estimate_menu_height(estimated_rows.clamp(2, 10) + 1, 0)
        .min(tokens::GIT_LOG_POPUP_H.0);
    clamp_menu_placement(
        trigger,
        Size::new(Px(popup_w), Px(popup_h)),
        status_bar_safe_viewport(viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|placement| placement.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)))
}

/// Emits the active Git Log filter dropdown popover directly anchored to its chip.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let data = &context.view.git_log;
    let dropdown = data.active_dropdown;
    if !dropdown.is_open() {
        return;
    }
    let routes = context.routes.git_log_w9;
    let trigger = estimate_filter_chip_rect(context, dropdown);
    let estimated_rows = estimate_visible_rows(dropdown, &data.filter_candidates);
    let origin = compute_filter_popover_origin(
        trigger,
        estimated_rows,
        context.viewport,
        context.shell.scale_factor,
    );
    let dismiss = routes.toggle_dropdown.map_or_else(
        || command_action(context, Command::CloseOverlays),
        |route| route.bind(GitLogFilterDropdown::None.raw()),
    );
    let scrim = key("kode/git_log/dropdown_overlay");
    let card = scrim.child(1);
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset: origin,
    };
    emit_anchored_popup(writer, context, scrim, card, slot, dismiss, |writer| {
        let label = dropdown.label();
        let a11y_label = tr_args("git-filter-popover-a11y", &[("label", ArgValue::Str(&label))]);
        writer.a11y(SemanticRole::Menu, &a11y_label);
        let is_dim_active = is_dimension_active(context, dropdown);
        emit_popover_header(writer, context, card.child(1), dropdown, is_dim_active, routes);
        match dropdown {
            GitLogFilterDropdown::Branch => emit_branch_body(writer, context, card, routes),
            GitLogFilterDropdown::Author => emit_user_body(writer, context, card, routes),
            GitLogFilterDropdown::Date => emit_date_body(writer, context, card, routes),
            GitLogFilterDropdown::Path => emit_paths_body(writer, context, card, routes),
            GitLogFilterDropdown::None => {}
        }
    });
}

fn estimate_visible_rows(
    dropdown: GitLogFilterDropdown,
    candidates: &super::super::bottom::git_log::log_models::FilterCandidates,
) -> usize {
    match dropdown {
        GitLogFilterDropdown::Branch => 2 + candidates.branches.len().min(POPOVER_MAX_ITEMS),
        GitLogFilterDropdown::Author => 2 + candidates.authors.len().min(POPOVER_MAX_ITEMS),
        GitLogFilterDropdown::Date => DatePreset::ALL.len(),
        GitLogFilterDropdown::Path => {
            2 + candidates.repo_paths.len().min(6) + candidates.paths.len().min(6)
        }
        GitLogFilterDropdown::None => 0,
    }
}

fn is_dimension_active(context: &RenderContext<'_>, dropdown: GitLogFilterDropdown) -> bool {
    let data = &context.view.git_log;
    match dropdown {
        GitLogFilterDropdown::Branch => data.filter.branch.as_deref().is_some_and(|s| !s.is_empty()),
        GitLogFilterDropdown::Author => data.filter.author.as_deref().is_some_and(|s| !s.is_empty()),
        GitLogFilterDropdown::Date => {
            data.active_date_preset.is_active()
                || data.filter.date_from.as_deref().is_some_and(|s| !s.is_empty())
        }
        GitLogFilterDropdown::Path => data.filter.path.as_deref().is_some_and(|s| !s.is_empty()),
        GitLogFilterDropdown::None => false,
    }
}

fn emit_popover_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    dropdown: GitLogFilterDropdown,
    is_dim_active: bool,
    routes: GitLogW9Routes,
) {
    let label = dropdown.label();
    let heading = tr_args("git-filter-heading", &[("label", ArgValue::Str(&label))]);
    writer.container(row, context.styles.shell.frame.fit_row, |writer| {
        writer.text_styled(row.child(1), context.styles.text.dim, &heading);
        spacer(writer, context, row.child(2));
        if is_dim_active {
            let clear = row.child(3);
            let clear_label = tr("git-filter-clear-action");
            writer.begin_container(clear, context.styles.shell.git_diff.log_chip_active);
            writer.a11y(SemanticRole::Button, &clear_label);
            if let Some(route) = routes.clear_filter_dimension {
                writer.on_click(route.bind(dropdown.raw()));
            }
            writer.text_styled(clear.child(1), context.styles.text.accent, &clear_label);
            writer.end();
        }
    });
}

fn emit_branch_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let selected = data.filter.branch.as_deref();
    let clear_action = clear_action_for(context, routes, GitLogFilterDropdown::Branch);
    emit_option_row(
        writer,
        context,
        card.child(2),
        &tr("git-filter-all-branches"),
        selected.is_none(),
        Some(KodeIcon::GitBranch),
        clear_action,
    );
    let head_action = bind_interned(context, routes.select_branch_filter, "HEAD");
    emit_option_row(
        writer,
        context,
        card.child(3),
        &tr("git-filter-head-current"),
        selected == Some("HEAD"),
        Some(KodeIcon::GitBranch),
        head_action,
    );
    let c = &data.filter_candidates;
    if !c.local_branches.is_empty() {
        emit_section_divider(writer, context, card.child(10), &tr("git-filter-section-local"));
        for (idx, branch) in c.local_branches.iter().take(POPOVER_MAX_ITEMS).enumerate() {
            let action = bind_interned(context, routes.select_branch_filter, branch);
            emit_option_row(
                writer,
                context,
                card.child(20 + idx as u64),
                branch,
                selected == Some(branch.as_str()),
                Some(KodeIcon::GitBranch),
                action,
            );
        }
    }
    if !c.remote_branches.is_empty() {
        emit_section_divider(writer, context, card.child(50), &tr("git-filter-section-remote"));
        for (idx, branch) in c.remote_branches.iter().take(POPOVER_MAX_ITEMS).enumerate() {
            let action = bind_interned(context, routes.select_branch_filter, branch);
            emit_option_row(
                writer,
                context,
                card.child(60 + idx as u64),
                branch,
                selected == Some(branch.as_str()),
                Some(KodeIcon::GitBranch),
                action,
            );
        }
    }
}

fn emit_user_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let selected = data.filter.author.as_deref();
    let typed = data.filter_popover_query.trim();
    let needle = typed.to_lowercase();
    emit_query_input_box(
        writer,
        context,
        card.child(2),
        &data.filter_popover_query,
        &tr("git-filter-search-users"),
    );
    let clear_action = clear_action_for(context, routes, GitLogFilterDropdown::Author);
    emit_option_row(
        writer,
        context,
        card.child(3),
        &tr("git-filter-all-users"),
        selected.is_none(),
        None,
        clear_action,
    );
    if !typed.is_empty() {
        let label = tr_args("git-filter-apply-query", &[("query", ArgValue::Str(typed))]);
        let action = bind_interned(context, routes.select_author_filter, typed);
        emit_option_row(writer, context, card.child(4), &label, false, None, action);
    }
    emit_separator(writer, context, card.child(9));
    let authors: Vec<&String> = data
        .filter_candidates
        .authors
        .iter()
        .filter(|a| needle.is_empty() || a.to_lowercase().contains(&needle))
        .take(POPOVER_MAX_ITEMS)
        .collect();
    if authors.is_empty() {
        writer.text_styled(card.child(10), context.styles.text.dim, &tr("git-filter-no-options"));
        return;
    }
    for (idx, author) in authors.into_iter().enumerate() {
        let action = bind_interned(context, routes.select_author_filter, author);
        emit_option_row(
            writer,
            context,
            card.child(20 + idx as u64),
            author,
            selected == Some(author.as_str()),
            None,
            action,
        );
    }
}

fn emit_date_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    routes: GitLogW9Routes,
) {
    let active_preset = context.view.git_log.active_date_preset;
    for (idx, preset) in DatePreset::ALL.into_iter().enumerate() {
        let action = routes.select_date_preset.map_or_else(
            || command_action(context, Command::Noop),
            |route| route.bind(preset.raw()),
        );
        emit_option_row(
            writer,
            context,
            card.child(10 + idx as u64),
            &preset.label(),
            active_preset == preset,
            None,
            action,
        );
    }
}

fn emit_paths_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let selected = data.filter.path.as_deref();
    let typed = data.filter_popover_query.trim();
    let needle = typed.to_lowercase();
    emit_query_input_box(
        writer,
        context,
        card.child(2),
        &data.filter_popover_query,
        &tr("git-filter-path-hint"),
    );
    let clear_action = clear_action_for(context, routes, GitLogFilterDropdown::Path);
    emit_option_row(
        writer,
        context,
        card.child(3),
        &tr("git-filter-all-paths"),
        selected.is_none(),
        Some(KodeIcon::Folder),
        clear_action,
    );
    let apply_value = if !typed.is_empty() {
        Some(typed)
    } else {
        let q = context.shell.w6.git_log_query.trim();
        (q.contains('/') || q.contains('\\') || q.contains('.')).then_some(q)
    };
    if let Some(val) = apply_value {
        let label = tr_args("git-filter-apply-query", &[("query", ArgValue::Str(val))]);
        let action = bind_interned(context, routes.select_path_filter, val);
        emit_option_row(writer, context, card.child(4), &label, false, Some(KodeIcon::File), action);
    }
    let c = &data.filter_candidates;
    let repos: Vec<&String> = c
        .repo_paths
        .iter()
        .filter(|p| needle.is_empty() || p.to_lowercase().contains(&needle))
        .take(6)
        .collect();
    if !repos.is_empty() {
        emit_section_divider(writer, context, card.child(10), &tr("git-filter-section-repos"));
        for (idx, folder) in repos.iter().enumerate() {
            let action = bind_interned(context, routes.select_path_filter, folder);
            emit_option_row(
                writer,
                context,
                card.child(20 + idx as u64),
                folder,
                selected == Some(folder.as_str()),
                Some(KodeIcon::Folder),
                action,
            );
        }
    }
    let files: Vec<&String> = c
        .paths
        .iter()
        .filter(|p| needle.is_empty() || p.to_lowercase().contains(&needle))
        .take(6)
        .collect();
    if !files.is_empty() {
        emit_section_divider(writer, context, card.child(50), &tr("git-filter-section-files"));
        for (idx, path) in files.iter().enumerate() {
            let action = bind_interned(context, routes.select_path_filter, path);
            emit_option_row(
                writer,
                context,
                card.child(60 + idx as u64),
                path,
                selected == Some(path.as_str()),
                Some(KodeIcon::File),
                action,
            );
        }
    }
    if repos.is_empty() && files.is_empty() {
        writer.text_styled(card.child(80), context.styles.text.dim, &tr("git-filter-no-options"));
    }
}

fn emit_query_input_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
    placeholder: &str,
) {
    let styles = &context.styles.shell.git_diff;
    let (shown, text_style) = if query.is_empty() {
        (placeholder, styles.log_filter_placeholder)
    } else {
        (query, styles.log_filter_text)
    };
    writer.container(node, context.styles.shell.dock.input, |writer| {
        writer.a11y(SemanticRole::TextBox, placeholder);
        writer.a11y_value(query);
        writer.icon_source(node.child(1), KodeIcon::Search.source(), context.styles.text.dim);
        writer.text_styled(node.child(2), text_style, shown);
    });
}

fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
}

fn emit_section_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
) {
    emit_separator(writer, context, node.child(1));
    writer.text_styled(node.child(2), context.styles.text.dim, title);
}

fn emit_option_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    selected: bool,
    icon: Option<KodeIcon>,
    action: BoundAction,
) {
    let controls = &context.styles.shell.controls;
    let row_style = if selected { controls.menu_item_active } else { controls.menu_item };
    let fg = if selected { context.styles.text.white } else { context.styles.text.body };
    let icon_fg = if selected { context.styles.text.white } else { context.styles.text.muted };
    writer.begin_container(row, row_style);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, label);
    writer.a11y_value(if selected { "selected" } else { "unselected" });
    if let Some(kode_icon) = icon {
        writer.icon_source(row.child(1), kode_icon.source(), icon_fg);
    }
    writer.text_styled(row.child(2), fg, label);
    if selected {
        spacer(writer, context, row.child(3));
        writer.icon_source(row.child(4), KodeIcon::Check.source(), context.styles.text.white);
    }
    writer.end();
}

fn clear_action_for(
    context: &RenderContext<'_>,
    routes: GitLogW9Routes,
    dim: GitLogFilterDropdown,
) -> BoundAction {
    routes.clear_filter_dimension.map_or_else(
        || command_action(context, Command::Noop),
        |route| route.bind(dim.raw()),
    )
}

fn bind_interned(
    context: &RenderContext<'_>,
    route: Option<Route<u64>>,
    value: &str,
) -> BoundAction {
    route.map_or_else(
        || command_action(context, Command::Noop),
        |r| r.bind(context.intern(value)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_popover_flips_above_bottom_chip_and_stays_in_viewport() {
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let trigger = Rect {
            origin: Point::new(Px(520.0), Px(770.0)),
            size: Size::new(Px(72.0), Px(22.0)),
        };
        let origin = compute_filter_popover_origin(trigger, 6, viewport, 1.0);
        let popup_h = estimate_menu_height(7, 0).min(tokens::GIT_LOG_POPUP_H.0);
        let max_bottom = viewport.height.0 - tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
        assert!(origin.x.0 >= 0.0 && origin.x.0 + POPOVER_MIN_W_PX <= viewport.width.0 + 0.5);
        assert!(origin.y.0 >= 0.0 && origin.y.0 < trigger.origin.y.0);
        assert!(origin.y.0 + popup_h <= max_bottom + 0.01);
    }

    #[test]
    fn filter_popover_clamps_right_edge_on_narrow_viewport() {
        let viewport = Size::new(Px(420.0), Px(640.0));
        let trigger = Rect {
            origin: Point::new(Px(380.0), Px(100.0)),
            size: Size::new(Px(60.0), Px(22.0)),
        };
        let origin = compute_filter_popover_origin(trigger, 4, viewport, 1.0);
        assert!(origin.x.0 >= 0.0);
        assert!(origin.x.0 + POPOVER_MIN_W_PX <= viewport.width.0 + 0.5);
    }
}
