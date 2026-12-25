// @author kongweiguang

//! Overlay emitters for the 4 filter dropdowns, commit context menu, reset guard, and conflict banner.

use kode_core::i18n::ArgValue;
use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, Point, Px, Rect, Route, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, spacer};
use super::super::super::overlays::context_menu::solve_anchor_point;
use super::log_models::{
    CommitContextMenuState, CommitMenuAction, DestructiveResetGuard, GitLogFilterDropdown,
    RepoOpBannerModel,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Optional route hooks supplied by Integration Owner once shared `messages.rs` adds Wave 9 variants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GitLogW9Routes {
    pub(crate) toggle_dropdown: Option<Route<u64>>,
    pub(crate) select_branch_filter: Option<Route<u64>>,
    pub(crate) select_author_filter: Option<Route<u64>>,
    pub(crate) select_date_preset: Option<Route<u64>>,
    pub(crate) select_path_filter: Option<Route<u64>>,
    pub(crate) clear_filter_dimension: Option<Route<u64>>,
    pub(crate) open_commit_menu: Option<Route<u64>>,
    pub(crate) commit_menu_action: Option<Route<u64>>,
    pub(crate) confirm_reset_hard: Option<Route<u64>>,
    pub(crate) cancel_reset_hard: Option<Route<u64>>,
    pub(crate) repo_op_continue: Option<Route<u64>>,
    pub(crate) repo_op_abort: Option<Route<u64>>,
}

/// Emits the active `RepoOpState` conflict banner with Continue and Abort actions.
pub(super) fn emit_repo_op_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    banner: &RepoOpBannerModel,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.fit_row,
            |writer| {
                let title_style = if banner.conflict_paths.is_empty() {
                    context.styles.text.accent
                } else {
                    context.styles.text.warn
                };
                writer.text_styled(node.child(1).child(1), title_style, &banner.title);
                spacer(writer, context, node.child(1).child(2));
                if banner.can_continue {
                    let cont = node.child(1).child(3);
                    writer.begin_container(cont, styles.log_chip_active);
                    if let Some(route) = routes.repo_op_continue {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        cont.child(1),
                        context.styles.text.accent,
                        &banner.continue_label,
                    );
                    writer.end();
                }
                if banner.can_abort {
                    let abort = node.child(1).child(4);
                    writer.begin_container(abort, styles.log_chip);
                    if let Some(route) = routes.repo_op_abort {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        abort.child(1),
                        context.styles.text.error,
                        &banner.abort_label,
                    );
                    writer.end();
                }
            },
        );
        if !banner.conflict_paths.is_empty() {
            let preview = banner
                .conflict_paths
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            writer.text_styled(node.child(2), context.styles.text.dim, &preview);
        }
    });
}

/// Emits the active filter dropdown menu as a floating anchored popup with dismiss scrim.
pub(super) fn emit_filter_dropdown_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    dropdown: GitLogFilterDropdown,
    routes: GitLogW9Routes,
) {
    if !dropdown.is_open() {
        return;
    }
    let controls = &context.styles.shell.controls;
    let origin = context.shell.w6.last_pointer_pos.unwrap_or_else(|| {
        Point::new(
            Px((context.viewport.width.0 * 0.45).max(160.0)),
            Px((context.viewport.height.0 - 260.0).max(80.0)),
        )
    });
    let trigger_h = Px(18.0); // TOKEN-ALLOW: filter dropdown trigger height
    let popup_w = Px(220.0); // TOKEN-ALLOW: git log popup width bound
    let clamped = solve_anchor_point(
        Rect {
            origin,
            size: Size::new(Px(1.0), trigger_h),
        },
        Size::new(popup_w, Px(260.0)), // TOKEN-ALLOW: git log popup height bound
        context.viewport,
        context.shell.scale_factor,
    );
    writer.begin_container(node, controls.popup_scrim);
    if let Some(route) = routes.toggle_dropdown {
        writer.on_click(route.bind(GitLogFilterDropdown::None.raw()));
    }
    let menu = node.child(1);
    writer.begin_container(menu, controls.menu);
    apply_overlay_offset(writer, clamped);
    writer.on_click(command_action(context, Command::Noop));
    let label = dropdown.label();
    let heading = tr_args("git-filter-heading", &[("label", ArgValue::Str(&label))]);
    writer.text_styled(menu.child(1), context.styles.text.dim, &heading);
    let clear_item = menu.child(2);
    writer.begin_container(clear_item, controls.menu_item);
    if let Some(route) = routes.clear_filter_dimension {
        writer.on_click(route.bind(dropdown.raw()));
    }
    let clear_label = tr("git-filter-clear-dim");
    writer.text_styled(clear_item.child(1), context.styles.text.muted, &clear_label);
    writer.end();
    emit_filter_dropdown_items(writer, context, menu, dropdown, routes);
    writer.end();
    writer.end();
}

fn emit_filter_dropdown_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    dropdown: GitLogFilterDropdown,
    routes: GitLogW9Routes,
) {
    let data = &context.view.git_log;
    let controls = &context.styles.shell.controls;
    let candidates = &data.filter_candidates;
    match dropdown {
        GitLogFilterDropdown::Branch => emit_string_candidates(
            writer,
            context,
            menu,
            &candidates.branches,
            data.filter.branch.as_deref(),
            routes.select_branch_filter,
        ),
        GitLogFilterDropdown::Author => emit_string_candidates(
            writer,
            context,
            menu,
            &candidates.authors,
            data.filter.author.as_deref(),
            routes.select_author_filter,
        ),
        GitLogFilterDropdown::Date => {
            for (idx, (preset, date_from)) in candidates.date_presets.iter().enumerate() {
                let item = menu.child(10 + idx as u64);
                let active = data.filter.date_from.as_deref() == date_from.as_deref();
                writer.begin_container(item, controls.menu_item);
                if let Some(route) = routes.select_date_preset {
                    writer.on_click(route.bind(preset.raw()));
                }
                let fg = if active {
                    context.styles.text.accent
                } else {
                    context.styles.text.body
                };
                let label = preset.label();
                writer.text_styled(item.child(1), fg, &label);
                writer.end();
            }
        }
        GitLogFilterDropdown::Path => emit_string_candidates(
            writer,
            context,
            menu,
            &candidates.paths,
            data.filter.path.as_deref(),
            routes.select_path_filter,
        ),
        GitLogFilterDropdown::None => {}
    }
}

/// Applies a checked offset override to the currently open floating overlay container.
fn apply_overlay_offset(writer: &mut SlotWriter, point: Point<Px>) {
    Anchored::apply_offset(writer, point.x.0, point.y.0);
}

fn emit_string_candidates(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    items: &[String],
    selected: Option<&str>,
    route: Option<Route<u64>>,
) {
    if items.is_empty() {
        let empty = tr("git-filter-no-options");
        writer.text_styled(node.child(9), context.styles.text.dim, &empty);
        return;
    }
    let controls = &context.styles.shell.controls;
    for (idx, value) in items.iter().take(12).enumerate() {
        let item = node.child(10 + idx as u64);
        let active = selected == Some(value.as_str());
        writer.begin_container(item, controls.menu_item);
        if let Some(bound_route) = route {
            let id = context.intern(value);
            writer.on_click(bound_route.bind(id));
        }
        let fg = if active {
            context.styles.text.accent
        } else {
            context.styles.text.body
        };
        writer.text_styled(item.child(1), fg, value);
        writer.end();
    }
}

/// Emits the typed 8-item commit right-click context menu as a floating anchored menu.
pub(super) fn emit_commit_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    menu_state: &CommitContextMenuState,
    routes: GitLogW9Routes,
) {
    let controls = &context.styles.shell.controls;
    let origin = context.shell.w6.last_pointer_pos.unwrap_or_else(|| {
        Point::new(
            Px((context.viewport.width.0 * 0.45).max(160.0)),
            Px((context.viewport.height.0 - 240.0).max(80.0)),
        )
    });
    let popup_w = Px(220.0); // TOKEN-ALLOW: git log menu width bound
    let clamped = solve_anchor_point(
        Rect {
            origin,
            size: Size::new(Px(1.0), Px(1.0)),
        },
        Size::new(popup_w, Px(260.0)), // TOKEN-ALLOW: git log menu height bound
        context.viewport,
        context.shell.scale_factor,
    );
    writer.begin_container(node, controls.popup_scrim);
    writer.on_click(command_action(context, Command::CloseOverlays));
    let menu = node.child(1);
    writer.begin_container(menu, controls.menu);
    apply_overlay_offset(writer, clamped);
    writer.on_click(command_action(context, Command::Noop));
    let header = tr_args(
        "git-commit-gen-header",
        &[
            ("short", ArgValue::Str(&menu_state.short_oid)),
            ("gen", ArgValue::Int(menu_state.repo_gen as i64)),
        ],
    );
    writer.text_styled(menu.child(1), context.styles.text.dim, &header);
    for (idx, action) in CommitMenuAction::ALL.into_iter().enumerate() {
        let item = menu.child(10 + idx as u64);
        writer.begin_container(item, controls.menu_item);
        if let Some(route) = routes.commit_menu_action {
            writer.on_click(route.bind(action.raw()));
        }
        let fg = if action.is_destructive() {
            context.styles.text.error
        } else {
            context.styles.text.body
        };
        let label = action.label();
        writer.text_styled(item.child(1), fg, &label);
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Emits the preflight destructive `Reset --hard` confirmation dialog as a modal scrim overlay.
pub(super) fn emit_destructive_reset_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    guard: &DestructiveResetGuard,
    routes: GitLogW9Routes,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, controls.scrim);
    if let Some(route) = routes.cancel_reset_hard {
        writer.on_click(route.bind(0));
    }
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr_args(
        "git-reset-confirm-title",
        &[("short", ArgValue::Str(&guard.short_oid))],
    );
    writer.text_styled(dialog.child(1), context.styles.text.error, &title);
    writer.text_styled(
        dialog.child(2),
        context.styles.text.muted,
        &guard.backup_note,
    );
    if !guard.affected_paths.is_empty() {
        let list = guard
            .affected_paths
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        writer.text_styled(dialog.child(3), context.styles.text.body, &list);
    }
    if !guard.untracked_paths.is_empty() {
        let list = guard
            .untracked_paths
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let note = tr_args(
            "git-reset-keep-untracked",
            &[
                ("count", ArgValue::Int(guard.untracked_paths.len() as i64)),
                ("list", ArgValue::Str(&list)),
            ],
        );
        writer.text_styled(dialog.child(4), context.styles.text.dim, &note);
    }
    writer.container(
        dialog.child(5),
        context.styles.shell.frame.fit_row,
        |writer| {
            spacer(writer, context, dialog.child(5).child(1));
            let cancel = dialog.child(5).child(2);
            writer.begin_container(cancel, styles.log_chip);
            if let Some(route) = routes.cancel_reset_hard {
                writer.on_click(route.bind(0));
            }
            let cancel_label = tr("common-cancel");
            writer.text_styled(cancel.child(1), context.styles.text.body, &cancel_label);
            writer.end();
            let confirm = dialog.child(5).child(3);
            writer.begin_container(confirm, styles.log_chip_active);
            if let Some(route) = routes.confirm_reset_hard {
                writer.on_click(route.bind(0));
            }
            let confirm_label = tr("git-reset-confirm-btn");
            writer.text_styled(
                confirm.child(1),
                context.styles.text.error,
                &confirm_label,
            );
            writer.end();
        },
    );
    writer.end();
    writer.end();
}
