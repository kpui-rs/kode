// @author kongweiguang
#![deny(unsafe_code)]

//! Command Palette executors for Domain A atomic editing and inline Git blame toggles.

use kode_editor::editing_ops::SortLinesOptions;

use super::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenAction;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::PanelId;

/// Opens the Git Log bottom dock pre-filtered to `workspace_rel_path` in its owning repo.
pub(super) fn show_file_history_in_git_log(state: &mut WorkbenchState, workspace_rel_path: &str) {
    state.shell.menu_bar.close();
    state.shell.close_popup();
    state.shell.w6.editor_context_menu = None;
    state.shell.w6.explorer_menu_target = None;
    state.shell.w6.explorer_menu_anchor = None;
    state.shell.git_console = false;
    state.shell.git_filter_bar_open = true;
    state.shell.activate_panel(PanelId::Git);
    let outcome = state.controller.try_borrow_mut().ok().map(|mut c| {
        let ws_root = std::path::PathBuf::from(c.workspace_root_str());
        c.git_log_mut()
            .open_file_history_for_path(&ws_root, workspace_rel_path)
    });
    match outcome {
        Some(Ok(display)) => {
            let msg = crate::workbench_app::i18n::tr_args(
                "git-file-history-opened",
                &[("path", kode_core::i18n::ArgValue::Str(&display))],
            );
            state.shell.notifications.push_bridged_notice(
                ToastSeverity::Info,
                &msg,
                "Git",
                super::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(msg);
        }
        Some(Err(err)) => {
            state.shell.notifications.push_bridged_notice(
                ToastSeverity::Warning,
                &err,
                "Git",
                super::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(err);
        }
        None => {}
    }
}

/// Handles Explorer context menu `Show File History` without modifying drag-and-drop dispatch.
pub(super) fn try_handle_explorer_file_history(state: &mut WorkbenchState, action_raw: u64) -> bool {
    if action_raw != crate::explorer::ops::ExplorerMenuAction::ShowFileHistory as u64 {
        return false;
    }
    let Some(target) = state.shell.w6.explorer_menu_target.take() else {
        return true;
    };
    show_file_history_in_git_log(state, &target);
    true
}

/// Opens Git Log history for the active editor tab, or reports when no file tab is open.
pub(super) fn show_active_file_history(state: &mut WorkbenchState) {
    let active_path = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_display_path());
    match active_path {
        Some(path) if !path.trim().is_empty() => show_file_history_in_git_log(state, &path),
        _ => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr(
                "git-file-history-no-active-file",
            ));
        }
    }
}

/// Dispatches Domain A editing and Git blame Command Palette entries atomically.
pub(super) fn apply_edit_palette_action(
    state: &mut WorkbenchState,
    action: QuickOpenAction,
) -> Result<(), String> {
    match action {
        QuickOpenAction::SortLinesAsc => super::reduce::with_controller(state, |c| {
            c.sort_lines_active(SortLinesOptions::default())
        }),
        QuickOpenAction::SortLinesDesc => super::reduce::with_controller(state, |c| {
            c.sort_lines_active(SortLinesOptions {
                descending: true,
                ..SortLinesOptions::default()
            })
        }),
        QuickOpenAction::TrimTrailingWhitespace => super::reduce::with_controller(state, |c| {
            c.trim_trailing_whitespace_active()
        }),
        QuickOpenAction::EnsureFinalNewline => super::reduce::with_controller(state, |c| {
            c.ensure_final_newline_active()
        }),
        QuickOpenAction::SurroundParens => super::reduce::with_controller(state, |c| {
            let _ = c.surround_selection_active('(')?;
            Ok(())
        }),
        QuickOpenAction::SurroundQuotes => super::reduce::with_controller(state, |c| {
            let _ = c.surround_selection_active('"')?;
            Ok(())
        }),
        QuickOpenAction::SurroundBackticks => super::reduce::with_controller(state, |c| {
            let _ = c.surround_selection_active('`')?;
            Ok(())
        }),
        QuickOpenAction::JoinLines => {
            super::reduce::with_controller(state, |c| c.join_lines_active())
        }
        QuickOpenAction::DuplicateLine => super::reduce::with_controller(state, |c| {
            let _ = c.duplicate_active_line()?;
            Ok(())
        }),
        QuickOpenAction::MoveLineUp => super::reduce::with_controller(state, |c| {
            let _ = c.move_active_lines_up()?;
            Ok(())
        }),
        QuickOpenAction::MoveLineDown => super::reduce::with_controller(state, |c| {
            let _ = c.move_active_lines_down()?;
            Ok(())
        }),
        QuickOpenAction::ToggleLineComment => super::reduce::with_controller(state, |c| {
            let _ = c.toggle_line_comment_active()?;
            Ok(())
        }),
        QuickOpenAction::ToggleBlockComment => {
            super::reduce::with_controller(state, |c| c.toggle_block_comment_active())
        }
        QuickOpenAction::FoldAll => super::reduce::with_controller(state, |c| {
            let _ = c.apply_fold_command(
                crate::workbench_app::controller::fold_layout::FoldCommand::FoldAll,
            );
            Ok(())
        }),
        QuickOpenAction::UnfoldAll => super::reduce::with_controller(state, |c| {
            let _ = c.apply_fold_command(
                crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldAll,
            );
            Ok(())
        }),
        QuickOpenAction::FoldLevel2 => super::reduce::with_controller(state, |c| {
            let _ = c.apply_fold_command(
                crate::workbench_app::controller::fold_layout::FoldCommand::FoldLevel(2),
            );
            Ok(())
        }),
        QuickOpenAction::ToggleGitBlame => {
            let next = !state.shell.w6.blame_visible;
            crate::workbench_app::emit::editor::gutter_diff::set_blame_visible(state, next);
            Ok(())
        }
        QuickOpenAction::GitShowFileHistory => {
            show_active_file_history(state);
            Ok(())
        }
        other if try_apply_selection_palette_action(state, other) => Ok(()),
        other => apply_secondary_palette_action(state, other),
    }
}

fn try_apply_selection_palette_action(state: &mut WorkbenchState, action: QuickOpenAction) -> bool {
    match action {
        QuickOpenAction::ExtendSelection => {
            let _ = crate::workbench_app::input::editor::word_select::extend_selection_smart(state);
            true
        }
        QuickOpenAction::ShrinkSelection => {
            let _ = crate::workbench_app::input::editor::word_select::shrink_selection_smart(state);
            true
        }
        _ => false,
    }
}

fn apply_secondary_palette_action(state: &mut WorkbenchState, action: QuickOpenAction) -> Result<(), String> {
    match action {
        QuickOpenAction::ToggleCase => {
            return super::reduce::with_controller(state, |c| c.toggle_case_active());
        }
        QuickOpenAction::TerminalPrevPrompt => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.terminal_slot_mut().jump_prev_command();
            }
        }
        QuickOpenAction::TerminalNextPrompt => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.terminal_slot_mut().jump_next_command();
            }
        }
        QuickOpenAction::LspCompletion => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_ctrl_space(state);
        }
        QuickOpenAction::LspHover => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_show_hover(state);
        }
        QuickOpenAction::LspReferences => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_find_references(state);
        }
        QuickOpenAction::LspRenamePreview => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_rename_preview(state);
        }
        QuickOpenAction::LspFormatDocument => {
            let _ = crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state);
        }
        QuickOpenAction::LspCodeActions => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_code_actions(state);
        }
        QuickOpenAction::LspWorkspaceSymbols => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_workspace_symbols(state);
        }
        QuickOpenAction::LspSignatureHelp => {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_signature_help(state);
        }
        QuickOpenAction::NextDiagnostic => { let _ = crate::workbench_app::input::editor::p7_keys::jump_diagnostic(state, true); }
        QuickOpenAction::PrevDiagnostic => { let _ = crate::workbench_app::input::editor::p7_keys::jump_diagnostic(state, false); }
        QuickOpenAction::JumpToMatchingBracket => { let _ = crate::workbench_app::input::workbench_shortcuts::jump_to_matching_bracket(state, 'm'); }
        QuickOpenAction::GitCompareWithBranch => {
            crate::workbench_app::emit::overlays::compare_branch::open_for_active_file(state);
        }
        QuickOpenAction::GitStashChanges => if let Ok(mut c) = state.controller.try_borrow_mut() {
            let root = c.active_git_repo_root();
            c.git_log_mut().open_stash_push_modal(root);
        },
        QuickOpenAction::GitPopLatestStash => {
            let notice = state
                .controller
                .try_borrow_mut()
                .ok()
                .map(|mut c| {
                    let root = c.active_git_repo_root();
                    c.git_log_mut().pop_latest_stash_async(root)
                });
            if let Some(Ok(msg) | Err(msg)) = notice
                && !msg.is_empty()
            {
                state.shell.notice = Some(msg);
            }
        }
        QuickOpenAction::GitUnstashChanges => {
            let res = state
                .controller
                .try_borrow_mut()
                .ok()
                .map(|mut c| {
                    let root = c.active_git_repo_root();
                    c.git_log_mut().open_unstash_modal(root)
                });
            if let Some(Err(err)) = res {
                state.shell.notice = Some(err);
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::controller::KodeWorkbench;
    use kpui::prelude::WindowId;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn fold_all_and_unfold_all_palette_actions_drive_single_folding_map() {
        let dir = std::env::temp_dir().join(format!("kode_p76a_fold_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let src = "pub fn first() {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    let _ = c;\n}\n\npub fn second() {\n    let d = 4;\n    let _ = d;\n}\n";
        std::fs::write(dir.join("a/mod.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("a/mod.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);

        apply_edit_palette_action(&mut state, QuickOpenAction::FoldAll)
            .unwrap_or_else(|e| panic!("fold all: {e}"));
        {
            let controller = state.controller.borrow();
            let folding = controller.active_folding();
            assert!(folding.display_row(1).is_none(), "body of fn first (line 1) must be hidden");
            assert!(folding.display_row(8).is_none(), "body of fn second (line 8) must be hidden");
        }

        apply_edit_palette_action(&mut state, QuickOpenAction::UnfoldAll)
            .unwrap_or_else(|e| panic!("unfold all: {e}"));
        {
            let controller = state.controller.borrow();
            let folding = controller.active_folding();
            assert!(folding.display_row(1).is_some());
            assert!(folding.display_row(8).is_some());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_prompt_jump_commands_are_registered_in_palette_and_ftl() {
        let cmds = crate::workbench_app::quick_open::commands_catalog::resolved_commands();
        let prev = cmds.iter().find(|c| c.id == "terminal.prev_prompt");
        let next = cmds.iter().find(|c| c.id == "terminal.next_prompt");
        assert_eq!(prev.map(|c| c.action), Some(QuickOpenAction::TerminalPrevPrompt));
        assert_eq!(next.map(|c| c.action), Some(QuickOpenAction::TerminalNextPrompt));

        let en = include_str!("../../../../../crates/kode_core/locales/en-US/commands.ftl");
        let zh = include_str!("../../../../../crates/kode_core/locales/zh-CN/commands.ftl");
        assert!(en.contains("cmd-terminal-prev-prompt = Terminal: Previous Prompt"));
        assert!(en.contains("cmd-terminal-next-prompt = Terminal: Next Prompt"));
        assert!(zh.contains("cmd-terminal-prev-prompt ="));
        assert!(zh.contains("cmd-terminal-next-prompt ="));
    }
}
