// @author kongweiguang
#![deny(unsafe_code)]

//! Per-region emit dispatch reading exclusively the D5 view belonging to the dirty `ScopeId`.

use std::cell::RefCell;

use kpui::prelude::{Px, RegionId, Size, SlotWriter};

struct EditorProjectionCache {
    key: (u64, u64, u64),
    fanout: super::lsp::DiagnosticsFanoutSnapshot,
    problems: Vec<super::lsp::ProblemItemView>,
    missing_views: Vec<u64>,
}

thread_local! {
    static EDITOR_PROJ_CACHE: RefCell<Option<EditorProjectionCache>> = const { RefCell::new(None) };
}

fn with_cached_editor_projections<R>(
    controller: &KodeWorkbench,
    f: impl FnOnce(
        &super::lsp::DiagnosticsFanoutSnapshot,
        &[super::lsp::ProblemItemView],
        &[u64],
    ) -> R,
) -> R {
    let key = (
        controller.diagnostics_gen(),
        controller.active_view_id().map_or(0, kode_core::services::ViewId::raw),
        controller.missing_on_disk_signature(),
    );
    EDITOR_PROJ_CACHE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let build = || EditorProjectionCache {
            key,
            fanout: controller.diagnostics_fanout(),
            problems: controller.problems_projection(false),
            missing_views: controller.missing_on_disk_view_ids(),
        };
        let entry = borrow.get_or_insert_with(build);
        if entry.key != key {
            *entry = build();
        }
        f(&entry.fanout, &entry.problems, &entry.missing_views)
    })
}

use super::chrome::ThemeStyleSets;
use super::controller::KodeWorkbench;
use super::emit::{self, RenderContext};
use super::messages::{WorkbenchRoutes, WorkbenchState};
use super::model::WorkbenchView;
use super::region_frame::region_frame_params;
use super::regions::{
    REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT, REGION_ROOT,
    REGION_STATUS, REGION_TOPBAR, RegionScopes,
};
use super::shell_state::{DrawerMode, PanelId, SideDockVisibility, effective_side_docks};

/// Immutable inputs shared across per-region emitters without cloning unrelated subsystems.
pub(super) struct EmitInputs<'a> {
    pub(super) controller: &'a KodeWorkbench,
    pub(super) state: &'a WorkbenchState,
    pub(super) routes: &'a WorkbenchRoutes,
    pub(super) style_sets: &'a ThemeStyleSets,
    pub(super) viewport: Size<Px>,
    pub(super) backend_notice: Option<&'a str>,
    pub(super) scopes: Option<RegionScopes>,
}

/// Emits strictly the subtree owned by `region`, keeping inactive docks at zero slots.
#[allow(clippy::too_many_lines, reason = "Flat 8-region dispatch matching stable RegionId constants")]
pub(super) fn emit_region(writer: &mut SlotWriter, region: RegionId, inputs: &EmitInputs<'_>) {
    let shell = &inputs.state.shell;
    let docks = effective_side_docks(
        inputs.viewport.width.0,
        SideDockVisibility {
            left: shell.left.open,
            right: shell.right.open,
        },
    );
    let params = region_frame_params(
        inputs.controller,
        shell,
        inputs.viewport,
        docks,
        &inputs.state.lsp_bridge,
    );
    let plugin_entry = inputs
        .controller
        .plugin_snapshot()
        .find_plugin_theme(&shell.settings.v5.selected_theme_id);
    let active_preset =
        crate::theme::KodeThemeId::from_id(&shell.settings.v5.selected_theme_id)
            .or_else(|| {
                plugin_entry.map(|entry| {
                    if super::services::plugin_service::is_plugin_theme_dark(entry) {
                        crate::theme::KodeThemeId::KodeDark
                    } else {
                        crate::theme::KodeThemeId::KodeLight
                    }
                })
            })
            .unwrap_or_else(|| shell.theme.preset());
    let styles = if plugin_entry.is_some() {
        inputs
            .style_sets
            .get_plugin_theme_styles(active_preset, shell.settings.v5.ui_font_size)
    } else {
        inputs
            .style_sets
            .get_preset_with_ui_font(active_preset, shell.settings.v5.ui_font_size)
    };
    let editor_font_tier = if plugin_entry.is_some() {
        inputs
            .style_sets
            .plugin_editor_font_tier(shell.settings.font_size)
    } else {
        inputs
            .style_sets
            .editor_font_tier_preset(active_preset, shell.settings.font_size)
    };
    let empty_workspaces: &[kode_core::RecentWorkspaceEntry] = &[];
    let base_notice = inputs.backend_notice.or(shell.notice.as_deref());
    let base_ctx = RenderContext {
        styles: &styles,
        editor_font_tier,
        routes: inputs.routes,
        view: &WorkbenchView::empty_adapter(),
        shell,
        paths: inputs.state.paths.as_ref(),
        viewport: inputs.viewport,
        drawer: params.drawer,
        diff_toolbar: params.diff_toolbar,
        left_visible: docks.left,
        right_visible: docks.right,
        has_commit_changes: false,
        notice: base_notice,
        tab_spaces: shell.settings.tab_size,
        editor_selection: None,
        editor_bracket_pair: None,
        editor_find_matches: &[],
        editor_active_find: None,
        terminal_selection: None,
        recent_workspaces: empty_workspaces,
        workspace_root: "",
        split_secondary: None,
        lsp_bridge: Some(&inputs.state.lsp_bridge),
        w10: Some(&inputs.state.w10),
        ime_composition: inputs.state.ime_composition.as_ref(),
        diagnostics_fanout: None,
        lsp_manager_snapshot: None,
        formatter_snapshot: None,
        plugin_snapshot: Some(inputs.controller.plugin_snapshot()),
        missing_on_disk_views: &[],
    };
    let with_view = |view, has_commit_changes, notice| RenderContext {
        view,
        has_commit_changes,
        notice,
        ..base_ctx
    };

    match region {
        REGION_ROOT => {
            let Some(scopes) = inputs.scopes else {
                return;
            };
            let has_commit_changes = !inputs.controller.git_commit_entries().is_empty();
            let view = WorkbenchView::for_topbar(
                &inputs.controller.build_topbar_view(),
                inputs.controller.active_tab().is_some(),
            );
            let ctx = with_view(&view, has_commit_changes, base_notice);
            emit::emit_root_shell(writer, ctx, scopes);
        }
        REGION_TOPBAR => {
            let topbar = inputs.controller.build_topbar_view();
            let view = WorkbenchView::for_topbar(&topbar, inputs.controller.active_tab().is_some());
            let ctx = with_view(&view, false, base_notice);
            emit::emit_topbar_region(writer, &ctx);
        }
        REGION_LEFT => {
            if !docks.left {
                return;
            }
            let left = inputs.controller.build_left_panel_view(&params);
            let (branches, repo_op) = if shell.left.active == PanelId::Commit {
                (
                    Some(inputs.controller.git_branches_arc()),
                    inputs.controller.git_repo_op_state(),
                )
            } else {
                (None, kode_git::RepoOpState::Normal)
            };
            let (cursor_line, active_path) = if shell.left.active == PanelId::Outline {
                (
                    inputs.controller.cursor_line_1based() as u64,
                    inputs.controller.active_relative_path(),
                )
            } else {
                (0, String::new())
            };
            let view = WorkbenchView::for_left(
                &left,
                inputs.controller.pane_heights(),
                branches,
                repo_op,
                cursor_line,
                active_path,
            );
            let ctx = with_view(&view, left.has_commit_changes, base_notice);
            emit::project::emit_left_region(writer, &ctx);
        }
        REGION_EDITOR => {
            let editor = inputs.controller.build_editor_area_view(&params);
            with_cached_editor_projections(
                inputs.controller,
                |fanout, problems_current, missing_views| {
                    let view = WorkbenchView::for_editor(&editor, problems_current.to_vec());
                    let mut ctx = RenderContext {
                        view: &view,
                        has_commit_changes: false,
                        notice: base_notice,
                        ..base_ctx
                    };
                    ctx.editor_selection = editor.editor_selection;
                    ctx.editor_bracket_pair = editor.editor_bracket_pair;
                    ctx.editor_find_matches = &editor.editor_find_matches;
                    ctx.editor_active_find = editor.editor_active_find;
                    ctx.recent_workspaces = &editor.recent_workspaces;
                    ctx.workspace_root = &editor.workspace_root;
                    ctx.split_secondary = editor.split_secondary.as_ref();
                    ctx.diagnostics_fanout = Some(fanout);
                    ctx.missing_on_disk_views = missing_views;
                    emit::editor::emit(writer, &ctx);
                },
            );
        }
        REGION_BOTTOM => {
            if params.drawer == DrawerMode::Hidden {
                return;
            }
            let bottom = inputs.controller.build_bottom_panel_view(&params);
            let view = WorkbenchView::for_bottom(&bottom);
            let mut ctx = with_view(&view, false, base_notice);
            ctx.terminal_selection = bottom.terminal_selection.as_ref();
            emit::bottom::emit(writer, &ctx);
        }
        REGION_RIGHT => {
            if !docks.right {
                return;
            }
            let right = inputs.controller.build_right_panel_view(&params);
            let (cursor_line, active_path) = if shell.right.active == PanelId::Outline {
                (
                    inputs.controller.cursor_line_1based() as u64,
                    inputs.controller.active_relative_path(),
                )
            } else {
                (0, String::new())
            };
            let view = WorkbenchView::for_right(
                &right,
                inputs.controller.pane_heights(),
                cursor_line,
                active_path,
            );
            let ctx = with_view(&view, right.has_commit_changes, base_notice);
            emit::project::emit_right_region(writer, &ctx);
        }
        REGION_STATUS => {
            let status = inputs.controller.build_status_view();
            let view = WorkbenchView::for_status(&status);
            let notice = base_notice.or(status.service_error.as_deref());
            let ctx = with_view(&view, false, notice);
            emit::emit_status_region(writer, &ctx);
        }
        REGION_OVERLAY => {
            let overlay = inputs.controller.build_overlay_view(&params, None);
            let terminal_menu_open = inputs.controller.terminal_slot().is_menu_open();
            let picker_doc_meta = (shell.statusbar_picker
                != emit::statusbar::pickers::StatusbarPickerState::default())
            .then(|| {
                let status = inputs.controller.build_status_view();
                (status.eol, status.encoding, status.language)
            });
            let mut view =
                WorkbenchView::for_overlay(&overlay, terminal_menu_open, picker_doc_meta);
            let slot = inputs.controller.terminal_slot();
            if slot.is_menu_open() {
                view.terminal.has_selection = slot.has_any_selection();
                view.terminal.menu_anchor = slot.menu_anchor();
                view.pane_heights = inputs.controller.pane_heights();
            }
            view.terminal.pending_close = slot.pending_close().cloned();
            view.terminal.pending_paste = slot.pending_paste();
            if slot.is_profile_menu_open() {
                let term = slot.screen_view(0);
                view.terminal.profile_menu_open = true;
                view.terminal.available_profiles = term.available_profiles;
                view.terminal.active_profile_idx = term.active_profile_idx;
                view.terminal.sessions = term.sessions;
                view.pane_heights = inputs.controller.pane_heights();
            }
            let mut ctx = with_view(&view, false, base_notice);
            ctx.recent_workspaces = &overlay.recent_workspaces;
            ctx.workspace_root = &overlay.workspace_root;
            if shell.settings_open {
                ctx.lsp_manager_snapshot = Some(inputs.controller.lsp_manager_snapshot());
                ctx.formatter_snapshot = Some(inputs.controller.formatter_snapshot());
            }
            emit::overlays::emit(writer, &ctx);
        }
        _ => {}
    }
}
