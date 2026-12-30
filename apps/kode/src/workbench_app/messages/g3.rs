// @author kongweiguang

//! WP-G3 Diff viewer and 3-pane Git Log command payloads strictly in raw IDs `140..=179`.

use super::WorkbenchMsg;

/// Raw command IDs allocated exclusively to WP-G3 (`140..=179`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum G3Command {
    DiffClose,
    DiffLayoutSideBySide,
    DiffLayoutTopBottom,
    DiffLayoutUnified,
    DiffToggleIgnoreWhitespace,
    DiffPrevHunk,
    DiffNextHunk,
    DiffPrevFile,
    DiffNextFile,
    DiffModeIndexVsWorktree,
    DiffModeHeadVsIndex,
    DiffModeHeadVsWorktree,
    DiffScrollUp,
    DiffScrollDown,
    DiffPageUp,
    DiffPageDown,
    DiffStageActiveHunk,
    DiffRevertActiveHunk,
    DiffToggleWordWrap,
    DiffJumpToSource,
    DiffToggleOptions,
    DiffToggleAllFolds,
    GitLogRefresh,
    GitLogFetch,
    GitLogLocateHead,
    GitLogLoadMore,
    GitLogToggleTreeCollapse,
    GitLogToggleDetails,
    GitLogExpandAll,
    GitLogCollapseAll,
    GitLogToggleRegex,
    GitLogToggleCase,
    GitLogToggleTreeFlat,
    GitLogToggleFilterBar,
    GitLogToggleOptions,
    GitLogClearFilters,
    GitLogClearConsole,
    GitLogGraphScrollUp,
    GitLogGraphScrollDown,
    GitLogGraphPageUp,
    GitLogGraphPageDown,
    GitLogDetailsScrollUp,
    GitLogDetailsScrollDown,
    GitLogDetailsTabDetails,
    GitLogDetailsTabFiles,
}

impl G3Command {
    /// Returns the assigned lossless raw ID inside `140..=179`.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::DiffClose => 140,
            Self::DiffLayoutSideBySide => 141,
            Self::DiffLayoutTopBottom => 142,
            Self::DiffLayoutUnified => 143,
            Self::DiffToggleIgnoreWhitespace => 144,
            Self::DiffPrevHunk => 145,
            Self::DiffNextHunk => 146,
            Self::DiffPrevFile => 147,
            Self::DiffNextFile => 148,
            Self::DiffModeIndexVsWorktree => 149,
            Self::DiffModeHeadVsIndex => 150,
            Self::DiffModeHeadVsWorktree => 151,
            Self::DiffScrollUp => 152,
            Self::DiffScrollDown => 153,
            Self::DiffPageUp => 154,
            Self::GitLogRefresh => 155,
            Self::GitLogFetch => 156,
            Self::GitLogLocateHead => 157,
            Self::GitLogLoadMore => 158,
            Self::GitLogToggleTreeCollapse => 159,
            Self::GitLogToggleDetails => 260,
            Self::GitLogExpandAll => 160,
            Self::GitLogCollapseAll => 161,
            Self::GitLogToggleRegex => 162,
            Self::GitLogToggleCase => 163,
            Self::GitLogToggleTreeFlat => 164,
            Self::GitLogToggleFilterBar => 165,
            Self::GitLogToggleOptions => 166,
            Self::GitLogClearFilters => 167,
            Self::GitLogClearConsole => 168,
            Self::DiffPageDown => 169,
            Self::DiffToggleWordWrap => 170,
            Self::DiffStageActiveHunk => 171,
            Self::DiffRevertActiveHunk => 172,
            Self::DiffJumpToSource => 179,
            Self::DiffToggleOptions => 263,
            Self::DiffToggleAllFolds => 264,
            Self::GitLogGraphScrollUp => 173,
            Self::GitLogGraphScrollDown => 174,
            Self::GitLogGraphPageUp => 175,
            Self::GitLogGraphPageDown => 176,
            Self::GitLogDetailsScrollUp => 177,
            Self::GitLogDetailsScrollDown => 178,
            Self::GitLogDetailsTabDetails => 261,
            Self::GitLogDetailsTabFiles => 262,
        }
    }

    /// Decodes a raw command ID inside `140..=179` into its typed `WorkbenchMsg`.
    pub(crate) const fn decode(raw: u64) -> Option<WorkbenchMsg> {
        let cmd = match raw {
            140 => Self::DiffClose,
            141 => Self::DiffLayoutSideBySide,
            142 => Self::DiffLayoutTopBottom,
            143 => Self::DiffLayoutUnified,
            144 => Self::DiffToggleIgnoreWhitespace,
            145 => Self::DiffPrevHunk,
            146 => Self::DiffNextHunk,
            147 => Self::DiffPrevFile,
            148 => Self::DiffNextFile,
            149 => Self::DiffModeIndexVsWorktree,
            150 => Self::DiffModeHeadVsIndex,
            151 => Self::DiffModeHeadVsWorktree,
            152 => Self::DiffScrollUp,
            153 => Self::DiffScrollDown,
            154 => Self::DiffPageUp,
            155 => Self::GitLogRefresh,
            156 => Self::GitLogFetch,
            157 => Self::GitLogLocateHead,
            158 => Self::GitLogLoadMore,
            159 => Self::GitLogToggleTreeCollapse,
            260 => Self::GitLogToggleDetails,
            160 => Self::GitLogExpandAll,
            161 => Self::GitLogCollapseAll,
            162 => Self::GitLogToggleRegex,
            163 => Self::GitLogToggleCase,
            164 => Self::GitLogToggleTreeFlat,
            165 => Self::GitLogToggleFilterBar,
            166 => Self::GitLogToggleOptions,
            167 => Self::GitLogClearFilters,
            168 => Self::GitLogClearConsole,
            169 => Self::DiffPageDown,
            170 => Self::DiffToggleWordWrap,
            171 => Self::DiffStageActiveHunk,
            172 => Self::DiffRevertActiveHunk,
            179 => Self::DiffJumpToSource,
            263 => Self::DiffToggleOptions,
            264 => Self::DiffToggleAllFolds,
            173 => Self::GitLogGraphScrollUp,
            174 => Self::GitLogGraphScrollDown,
            175 => Self::GitLogGraphPageUp,
            176 => Self::GitLogGraphPageDown,
            177 => Self::GitLogDetailsScrollUp,
            178 => Self::GitLogDetailsScrollDown,
            261 => Self::GitLogDetailsTabDetails,
            262 => Self::GitLogDetailsTabFiles,
            _ => return None,
        };
        Some(WorkbenchMsg::G3(cmd))
    }
}

/// Applies one WP-G3 Diff viewer or 3-pane Git Log message to workbench state.
pub(super) fn reduce_g3(
    state: &mut super::WorkbenchState,
    message: WorkbenchMsg,
) -> Result<(), String> {
    use kode_git::CommitHandle;

    match message {
        WorkbenchMsg::G3(cmd) => reduce_g3_command(state, cmd),
        WorkbenchMsg::DiffToggleFold(fold_id) => super::reduce::with_controller(state, |c| { c.git_log_mut().toggle_diff_fold(fold_id); Ok(()) }),
        WorkbenchMsg::DiffJumpToHunk(idx) => super::reduce::with_controller(state, |c| { c.git_log_mut().scroll_to_hunk(idx as usize); Ok(()) }),
        WorkbenchMsg::DiffRevertHunk(raw) => crate::workbench_app::controller::git_log::hunk_ops::reduce_diff_revert_hunk(state, kode_git::HunkId::new(raw)),
        WorkbenchMsg::DiffStageHunk(raw) => crate::workbench_app::controller::git_log::hunk_ops::reduce_diff_stage_hunk(state, kode_git::HunkId::new(raw)),
        WorkbenchMsg::GitLogSelectCommit(raw_handle) => {
            state.shell.panel_focus = Some(crate::workbench_app::shell_state::PanelId::Git);
            state.shell.w6.explorer_tree_focused = false;
            super::reduce::with_controller(state, |c| {
                c.git_log_mut()
                    .select_commit_async(CommitHandle::new(raw_handle), 0);
                Ok(())
            })
        }
        WorkbenchMsg::GitLogSelectBranch(index) => reduce_git_log_branch_payload(state, index),
        WorkbenchMsg::GitLogSelectParent(index) => super::reduce::with_controller(state, |c| {
            if let Some(handle) = c.git_log().selected_handle_for_ui() {
                c.git_log_mut().select_commit_async(handle, index as usize);
            }
            Ok(())
        }),
        WorkbenchMsg::GitLogOpenCommitFile(raw_payload) => {
            super::reduce::with_controller(state, |c| {
                let expected_gen = raw_payload >> 32;
                if expected_gen != 0 || c.git_log().is_virtual_row_selected() {
                    let file_index = (raw_payload & 0xFFFF_FFFF) as usize; // TOKEN-ALLOW: 32-bit payload mask
                    let current_low_gen = c.git_log().repo_gen() & 0xFFFF_FFFF; // TOKEN-ALLOW: 32-bit gen mask
                    if expected_gen == 0 || expected_gen != current_low_gen {
                        return Err(crate::workbench_app::i18n::tr("git-uncommitted-stale-short"));
                    }
                    let req = c
                        .git_log()
                        .virtual_row_diff_request(file_index, c.git_log().repo_gen())?;
                    c.git_log_mut()
                        .open_diff_path(&req.path, req.compare_mode)?;
                } else {
                    c.git_log_mut()
                        .open_commit_file_by_index(raw_payload as usize)?;
                }
                c.sync_diff_active();
                Ok(())
            })
        }
        WorkbenchMsg::GitLogToggleDir(path_id) => toggle_log_dir(state, path_id),
        _ => Ok(()),
    }
}

fn reduce_g3_command(state: &mut super::WorkbenchState, cmd: G3Command) -> Result<(), String> {
    use kode_git::{DiffCompareMode, DiffViewLayout};

    match cmd {
        G3Command::DiffClose => {
            state.shell.diff_options_open = false;
            super::reduce::with_controller(state, |c| {
                c.git_log_mut().close_diff();
                c.sync_diff_active();
                Ok(())
            })
        }
        G3Command::DiffLayoutSideBySide => super::reduce::with_controller(state, |c| {
            c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
            Ok(())
        }),
        G3Command::DiffLayoutTopBottom => super::reduce::with_controller(state, |c| {
            c.git_log_mut().set_diff_layout(DiffViewLayout::TopBottom);
            Ok(())
        }),
        G3Command::DiffLayoutUnified => super::reduce::with_controller(state, |c| {
            c.git_log_mut().set_diff_layout(DiffViewLayout::Unified);
            Ok(())
        }),
        G3Command::DiffToggleIgnoreWhitespace => super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_ignore_whitespace();
            Ok(())
        }),
        G3Command::DiffPrevHunk => super::reduce::with_controller(state, |c| {
            c.git_log_mut().step_hunk(-1);
            Ok(())
        }),
        G3Command::DiffNextHunk => super::reduce::with_controller(state, |c| {
            c.git_log_mut().step_hunk(1);
            Ok(())
        }),
        G3Command::DiffPrevFile => super::reduce::with_controller(state, |c| c.git_log_mut().step_file(-1)),
        G3Command::DiffNextFile => super::reduce::with_controller(state, |c| c.git_log_mut().step_file(1)),
        G3Command::DiffModeIndexVsWorktree => super::reduce::with_controller(state, |c| {
            c.git_log_mut().switch_diff_mode(DiffCompareMode::IndexVsWorktree)
        }),
        G3Command::DiffModeHeadVsIndex => super::reduce::with_controller(state, |c| {
            c.git_log_mut().switch_diff_mode(DiffCompareMode::HeadVsIndex)
        }),
        G3Command::DiffModeHeadVsWorktree => super::reduce::with_controller(state, |c| {
            c.git_log_mut().switch_diff_mode(DiffCompareMode::HeadVsWorktree)
        }),
        G3Command::DiffScrollUp
        | G3Command::DiffScrollDown
        | G3Command::DiffPageUp
        | G3Command::DiffPageDown => reduce_diff_scroll_command(state, cmd),
        G3Command::DiffStageActiveHunk => {
            crate::workbench_app::controller::git_log::hunk_ops::reduce_diff_stage_active_hunk(state)
        }
        G3Command::DiffRevertActiveHunk => {
            crate::workbench_app::controller::git_log::hunk_ops::reduce_diff_revert_active_hunk(state)
        }
        G3Command::DiffToggleWordWrap => super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_word_wrap();
            Ok(())
        }),
        G3Command::DiffJumpToSource => super::git_log_lsp::jump_diff_to_source(state),
        G3Command::DiffToggleOptions => {
            let next = !state.shell.diff_options_open;
            if next { super::menu_bar::dismiss_competing_popups(state); }
            state.shell.diff_options_open = next;
            Ok(())
        }
        G3Command::DiffToggleAllFolds => toggle_all_diff_folds(state),
        other => reduce_git_log_command(state, other),
    }
}

fn reduce_diff_scroll_command(
    state: &mut super::WorkbenchState,
    cmd: G3Command,
) -> Result<(), String> {
    super::reduce::with_controller(state, |c| {
        let page = crate::workbench_app::controller::GitLogController::diff_page_size(
            c.git_log().diff_layout(),
        ) as isize;
        let delta = match cmd {
            G3Command::DiffScrollUp => -10,
            G3Command::DiffScrollDown => 10,
            G3Command::DiffPageUp => -page,
            G3Command::DiffPageDown => page,
            _ => return Ok(()),
        };
        c.git_log_mut().scroll_diff(delta);
        Ok(())
    })
}

fn reduce_git_log_command(state: &mut super::WorkbenchState, cmd: G3Command) -> Result<(), String> {
    match cmd {
        G3Command::GitLogRefresh => super::reduce::with_controller(state, |c| {
            c.git_log_mut().refresh_async();
            Ok(())
        }),
        G3Command::GitLogFetch => {
            super::reduce::with_controller(state, |c| c.git_log_mut().fetch())
        }
        G3Command::GitLogLocateHead => {
            super::reduce::with_controller(state, |c| c.git_log_mut().locate_head())
        }
        G3Command::GitLogLoadMore => {
            super::reduce::with_controller(state, |c| c.git_log_mut().load_more())
        }
        G3Command::GitLogToggleOptions => {
            let next = !state.shell.git_options_open;
            if next { super::menu_bar::dismiss_competing_popups(state); }
            state.shell.git_options_open = next;
            Ok(())
        }
        G3Command::GitLogToggleTreeCollapse | G3Command::GitLogToggleDetails | G3Command::GitLogToggleFilterBar => {
            toggle_git_log_shell_flag(&mut state.shell, cmd);
            Ok(())
        }
        G3Command::GitLogExpandAll => super::reduce::with_controller(state, |c| {
            c.git_log_mut().expand_all_dirs();
            Ok(())
        }),
        G3Command::GitLogCollapseAll => super::reduce::with_controller(state, |c| {
            c.git_log_mut().collapse_all_dirs();
            Ok(())
        }),
        G3Command::GitLogToggleRegex => super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_regex_async();
            Ok(())
        }),
        G3Command::GitLogToggleCase => super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_case_async();
            Ok(())
        }),
        G3Command::GitLogToggleTreeFlat => super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_tree_flat();
            Ok(())
        }),
        G3Command::GitLogClearFilters => super::reduce::with_controller(state, |c| {
            c.git_log_mut().clear_filters_async();
            Ok(())
        }),
        G3Command::GitLogClearConsole => super::reduce::with_controller(state, |c| {
            c.git_log_mut().clear_console();
            Ok(())
        }),
        G3Command::GitLogGraphScrollUp | G3Command::GitLogGraphScrollDown
        | G3Command::GitLogGraphPageUp | G3Command::GitLogGraphPageDown
        | G3Command::GitLogDetailsScrollUp | G3Command::GitLogDetailsScrollDown
        | G3Command::GitLogDetailsTabDetails | G3Command::GitLogDetailsTabFiles => reduce_git_log_view_command(state, cmd),
        _ => Ok(()),
    }
}

fn reduce_git_log_view_command(
    state: &mut super::WorkbenchState,
    cmd: G3Command,
) -> Result<(), String> {
    use crate::workbench_app::controller::{GitDetailsTab, GitLogController};
    super::reduce::with_controller(state, |c| {
        match cmd {
            G3Command::GitLogGraphScrollUp => c.git_log_mut().scroll_graph(-5),
            G3Command::GitLogGraphScrollDown => c.git_log_mut().scroll_graph(5),
            G3Command::GitLogGraphPageUp => {
                c.git_log_mut().scroll_graph(-(GitLogController::default_page_rows() as isize));
            }
            G3Command::GitLogGraphPageDown => {
                c.git_log_mut().scroll_graph(GitLogController::default_page_rows() as isize);
            }
            G3Command::GitLogDetailsScrollUp => c.git_log_mut().scroll_details(-10),
            G3Command::GitLogDetailsScrollDown => c.git_log_mut().scroll_details(10),
            G3Command::GitLogDetailsTabDetails => c.git_log_mut().set_details_tab(GitDetailsTab::Details),
            G3Command::GitLogDetailsTabFiles => c.git_log_mut().set_details_tab(GitDetailsTab::Files),
            _ => {}
        }
        Ok(())
    })
}

fn toggle_git_log_shell_flag(shell: &mut super::ShellState, cmd: G3Command) {
    match cmd {
        G3Command::GitLogToggleTreeCollapse => shell.git_tree_collapsed = !shell.git_tree_collapsed,
        G3Command::GitLogToggleDetails => shell.git_details_collapsed = !shell.git_details_collapsed,
        G3Command::GitLogToggleFilterBar => shell.git_filter_bar_open = !shell.git_filter_bar_open,
        _ => {}
    }
}

fn toggle_all_diff_folds(state: &super::WorkbenchState) -> Result<(), String> {
    super::reduce::with_controller(state, |c| {
        let Some(diff) = c.git_log().diff_projection() else {
            return Ok(());
        };
        let folds: Vec<(u64, bool)> = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                kode_git::DiffViewRow::UnchangedFold {
                    fold_id, expanded, ..
                } => Some((*fold_id, *expanded)),
                kode_git::DiffViewRow::Content { .. } => None,
            })
            .collect();
        let expand_collapsed = folds.iter().any(|(_, expanded)| !expanded);
        for (fold_id, expanded) in folds {
            if expanded != expand_collapsed {
                c.git_log_mut().toggle_diff_fold(fold_id);
            }
        }
        Ok(())
    })
}

fn toggle_log_dir(state: &super::WorkbenchState, path_id: u64) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .map_err(|_| "path interner is already borrowed".to_owned())?
        .get(path_id)
        .map(str::to_owned);
    if let Some(dir) = path {
        super::reduce::with_controller(state, |c| {
            c.git_log_mut().toggle_dir(&dir);
            Ok(())
        })
    } else {
        Ok(())
    }
}

/// Intercepts shell-mutating Git Log sentinels (refs-filter focus, console tab close/open,
/// and branch right-click `New Branch from Here`) before delegating to `GitLogController`.
fn reduce_git_log_branch_payload(
    state: &mut super::WorkbenchState,
    index: u64,
) -> Result<(), String> {
    use crate::workbench_app::controller::GitLogController;
    use crate::workbench_app::emit::bottom::git_log::log_models::BranchMenuAction;
    if index == GitLogController::ref_focus_refs_filter_payload() {
        state.shell.w6.git_log_refs_filter_focused = true;
        return Ok(());
    }
    if index == GitLogController::ref_hide_console_tab_payload() {
        state.shell.git_console = false;
        return super::reduce::with_controller(state, |c| {
            c.git_log_mut().hide_console_tab();
            Ok(())
        });
    }
    if index == GitLogController::ref_show_console_tab_payload() {
        state.shell.git_console = true;
        return super::reduce::with_controller(state, |c| {
            c.git_log_mut().show_console_tab();
            Ok(())
        });
    }
    if index == GitLogController::ref_branch_menu_action_payload(BranchMenuAction::NewBranchFromHere.raw()) {
        let mut requested = None;
        super::reduce::with_controller(state, |c| {
            requested = c
                .git_log_mut()
                .execute_branch_menu_action(BranchMenuAction::NewBranchFromHere)?;
            Ok(())
        })?;
        if let Some((target_oid, short_oid, repo_root)) = requested {
            super::menu_bar::dismiss_competing_popups(state);
            state.shell.open_popup = Some(crate::workbench_app::shell_state::PopupKind::Branch);
            state.shell.new_branch_name.clear(); state.shell.new_branch_open = true; state.shell.new_branch_error = None;
            state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::NewBranch;
            state.shell.w6.pending_branch_base = Some((target_oid, short_oid));
            state.shell.w6.pending_branch_base_repo = (!repo_root.as_os_str().is_empty()).then_some(repo_root);
        }
        return Ok(());
    }
    super::reduce::with_controller(state, |c| {
        c.git_log_mut().select_ref_index_async(index as usize);
        Ok(())
    })
}
