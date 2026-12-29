// @author kongweiguang
#![deny(unsafe_code)]

//! Pure read-only builders for bottom, right, overlay, and relocated dock regions.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::KodeWorkbench;
use super::regions::RegionFrameParams;
use super::tabs::build_tabs;
use crate::workbench_app::model::{
    BottomPanelView, CloseView, DiagnosticCounts, DockedToolView, OverlayView, RightPanelView,
    TabView,
};
use crate::workbench_app::shell_state::{DrawerMode, PanelId, PopupKind};

impl KodeWorkbench {
    /// Builds `BottomPanelView`, skipping all subsystems when the drawer is hidden.
    #[allow(clippy::too_many_lines, reason = "Flat active-panel projection for the bottom drawer")]
    pub(crate) fn build_bottom_panel_view(
        &self,
        params: &RegionFrameParams<'_>,
    ) -> BottomPanelView {
        let active_panel = params.shell.bottom.active;
        let version = self.bottom_panel_version(params.shell, params.drawer);
        let (errors, warnings) = self.lsp.diagnostic_counts();
        let (proj_errors, proj_warnings) = self.lsp.project_diagnostic_counts();
        let diagnostics = DiagnosticCounts { errors, warnings };
        let project_diagnostics = DiagnosticCounts {
            errors: proj_errors,
            warnings: proj_warnings,
        };
        if params.drawer == DrawerMode::Hidden {
            return BottomPanelView {
                drawer: DrawerMode::Hidden,
                active_panel,
                terminal: None,
                terminal_selection: None,
                git_log: None,
                diagnostics,
                project_diagnostics,
                problems_current: Arc::from(Vec::new()),
                problems_project: Arc::from(Vec::new()),
                search: None,
                commit_entries: Arc::from(Vec::new()),
                commit_folders: Arc::new(BTreeMap::new()),
                dock_tool: None,
                pane_heights: self.pane_heights,
                version,
            };
        }
        let mut terminal = None;
        let mut terminal_selection = None;
        let mut git_log = None;
        let mut problems_current = Arc::from(Vec::new());
        let mut problems_project = Arc::from(Vec::new());
        let mut search = None;
        let mut commit_entries = Arc::from(Vec::new());
        let mut commit_folders = Arc::new(BTreeMap::new());
        let mut dock_tool = None;
        match active_panel {
            PanelId::Terminal => {
                #[cfg(test)]
                self.region_build_counters.bump_terminal();
                terminal = Some(Arc::new(self.terminal.screen_view(params.term_rows)));
                terminal_selection = self.terminal.active_selection().cloned();
            }
            PanelId::Git | PanelId::Output => {
                #[cfg(test)]
                self.region_build_counters.bump_git_log();
                git_log = Some(Arc::new(self.git_log_view_data()));
            }
            PanelId::Problems => {
                #[cfg(test)]
                self.region_build_counters.bump_problems();
                problems_current = Arc::from(self.problems_projection(false));
                problems_project = Arc::from(self.problems_projection(true));
            }
            PanelId::Search => {
                #[cfg(test)]
                self.region_build_counters.bump_search();
                search = Some(self.search_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.search,
                ));
            }
            PanelId::Commit => {
                commit_entries = self.git.commit_entries_arc();
                commit_folders = self.git.folder_summaries_arc();
            }
            other => {
                dock_tool = self.build_docked_tool_view(other, params);
            }
        }
        BottomPanelView {
            drawer: params.drawer,
            active_panel,
            terminal,
            terminal_selection,
            git_log,
            diagnostics,
            project_diagnostics,
            problems_current,
            problems_project,
            search,
            commit_entries,
            commit_folders,
            dock_tool,
            pane_heights: self.pane_heights,
            version,
        }
    }

    /// Builds `RightPanelView`, skipping outline and relocated tools when hidden.
    pub(crate) fn build_right_panel_view(&self, params: &RegionFrameParams<'_>) -> RightPanelView {
        let visible = params.docks.right;
        let active_panel = params.shell.right.active;
        let version = self.right_panel_version(params.shell, visible);
        let has_commit_changes = !self.git.commit_entries().is_empty();
        if !visible {
            return RightPanelView {
                visible: false,
                active_panel,
                outline: Arc::from(Vec::new()),
                outline_total: 0,
                preview_label: "No Preview",
                preview_tab_label: None,
                preview_snapshot: None,
                has_commit_changes,
                dock_tool: None,
                version,
            };
        }
        let mut outline = Arc::from(Vec::new());
        let mut outline_total = 0;
        let mut dock_tool = None;
        match active_panel {
            PanelId::Outline => {
                #[cfg(test)]
                self.region_build_counters.bump_outline();
                let (rows, total) = self.outline_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.outline,
                );
                outline = Arc::from(rows);
                outline_total = total;
            }
            PanelId::Notifications => {}
            other => {
                dock_tool = self.build_docked_tool_view(other, params);
            }
        }
        RightPanelView {
            visible: true,
            active_panel,
            outline,
            outline_total,
            preview_label: self.preview.active_label(),
            preview_tab_label: self
                .preview
                .source_path()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .map(str::to_owned),
            preview_snapshot: self.preview_snapshot(),
            has_commit_changes,
            dock_tool,
            version,
        }
    }

    /// Builds `OverlayView`, populating expensive payloads only when an overlay needs them.
    pub(crate) fn build_overlay_view(
        &self,
        params: &RegionFrameParams<'_>,
        shared_tabs: Option<&Arc<[TabView]>>,
    ) -> OverlayView {
        let close = self
            .pending_close_report()
            .map(|report| CloseView::from_report(report, self.has_unsavable_dirty_for_close()));
        let search = params.shell.w6.find_in_files_open.then(|| {
            #[cfg(test)]
            self.region_build_counters.bump_search();
            self.search_projection(
                params.viewport.height.0,
                params.drawer,
                params.diff_toolbar,
                params.shell.w6.scroll.search,
            )
        });
        let git_log = self.git_log.has_active_popup().then(|| {
            #[cfg(test)]
            self.region_build_counters.bump_git_log();
            Arc::new(self.git_log_view_data())
        });
        let needs_tabs = params.shell.w6.tab_menu.is_open()
            || params.shell.w6.tabs_ui.mru_overlay_open
            || params.shell.open_popup == Some(PopupKind::TabOverflow);
        let tabs = if needs_tabs {
            shared_tabs.map_or_else(|| Arc::from(build_tabs(&self.registry)), Arc::clone)
        } else {
            Arc::from(Vec::new())
        };
        let folding = params
            .overlay_needs_folding
            .then(|| Arc::new(self.editor.folding().clone()));
        let active = self.active_tab();
        OverlayView {
            title: self.workspace_title(),
            branch: self.git.branch().to_string(),
            workspace_root: self.workspace_root_str(),
            branches: self.git.branches_arc(),
            repo_op_state: self.git.repo_op_state(),
            recent_workspaces: self.explorer_ops().recent().entries_arc(),
            close,
            search,
            git_log,
            tabs,
            commit_entries: self.git.commit_entries_arc(),
            editor_total_lines: active.map_or(0, |tab| tab.buffer().line_count()),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            folding,
            version: self.overlay_version(),
        }
    }

    /// Builds a relocated tool view only when it is the active panel in its destination dock.
    #[allow(clippy::too_many_lines, reason = "Exhaustive active-panel dispatch for relocated docks")]
    pub(super) fn build_docked_tool_view(
        &self,
        panel: PanelId,
        params: &RegionFrameParams<'_>,
    ) -> Option<DockedToolView> {
        match panel {
            PanelId::Project => {
                #[cfg(test)]
                self.region_build_counters.bump_explorer();
                let filter = params
                    .shell
                    .w6
                    .explorer_filter_open
                    .then_some(params.shell.w6.active_explorer_filter());
                let (rows, total_rows, scroll_offset, intra_row_offset_px) = self
                    .explorer_projection(
                        params.viewport.height.0,
                        params.drawer,
                        params.diff_toolbar,
                        params.shell.w6.scroll.explorer,
                        filter,
                        Some(&params.shell.w6.explorer_scroll_anchor),
                    );
                Some(DockedToolView::Explorer {
                    rows: Arc::from(rows),
                    total_rows,
                    scroll_offset,
                    intra_row_offset_px,
                })
            }
            PanelId::Commit => Some(DockedToolView::Commit {
                entries: self.git.commit_entries_arc(),
                folders: self.git.folder_summaries_arc(),
            }),
            PanelId::Search => {
                #[cfg(test)]
                self.region_build_counters.bump_search();
                Some(DockedToolView::Search(self.search_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.search,
                )))
            }
            PanelId::Outline => {
                #[cfg(test)]
                self.region_build_counters.bump_outline();
                let (rows, total) = self.outline_projection(
                    params.viewport.height.0,
                    params.drawer,
                    params.diff_toolbar,
                    params.shell.w6.scroll.outline,
                );
                Some(DockedToolView::Outline {
                    rows: Arc::from(rows),
                    total,
                })
            }
            PanelId::Terminal => {
                #[cfg(test)]
                self.region_build_counters.bump_terminal();
                Some(DockedToolView::Terminal {
                    screen: Arc::new(self.terminal.screen_view(params.term_rows)),
                    selection: self.terminal.active_selection().cloned(),
                })
            }
            PanelId::Git | PanelId::Output => {
                #[cfg(test)]
                self.region_build_counters.bump_git_log();
                Some(DockedToolView::GitLog(Arc::new(self.git_log_view_data())))
            }
            PanelId::Problems => {
                #[cfg(test)]
                self.region_build_counters.bump_problems();
                let (errors, warnings) = self.lsp.diagnostic_counts();
                let (proj_errors, proj_warnings) = self.lsp.project_diagnostic_counts();
                Some(DockedToolView::Problems {
                    diagnostics: DiagnosticCounts { errors, warnings },
                    project_diagnostics: DiagnosticCounts {
                        errors: proj_errors,
                        warnings: proj_warnings,
                    },
                    current: Arc::from(self.problems_projection(false)),
                    project: Arc::from(self.problems_projection(true)),
                })
            }
            PanelId::Plugins | PanelId::Notifications | PanelId::Preview => None,
        }
    }
}
