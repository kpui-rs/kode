// @author kongweiguang
#![deny(unsafe_code)]

//! Command Palette executors for Domain A atomic editing and inline Git blame toggles.

use kode_editor::idea_ops::SortLinesOptions;

use super::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenAction;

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
        QuickOpenAction::ToggleLineComment => super::reduce::with_controller(state, |c| {
            let _ = c.toggle_line_comment_active()?;
            Ok(())
        }),
        QuickOpenAction::ToggleBlockComment => {
            super::reduce::with_controller(state, |c| c.toggle_block_comment_active())
        }
        QuickOpenAction::FoldAll => {
            let res = super::reduce::with_controller(state, |c| {
                let _ = c.fold_all_active();
                Ok(())
            });
            sync_editor_folds_from_controller(state);
            res
        }
        QuickOpenAction::UnfoldAll => {
            let res = super::reduce::with_controller(state, |c| {
                let _ = c.unfold_all_active();
                Ok(())
            });
            sync_editor_folds_from_controller(state);
            res
        }
        QuickOpenAction::FoldLevel2 => {
            let res = super::reduce::with_controller(state, |c| {
                let _ = c.fold_level_active(2);
                Ok(())
            });
            sync_editor_folds_from_controller(state);
            res
        }
        QuickOpenAction::ToggleGitBlame => {
            state.shell.w6.blame_visible = !state.shell.w6.blame_visible;
            if state.shell.w6.blame_visible {
                crate::workbench_app::emit::editor::gutter_diff::request_blame_async(state, None);
            }
            Ok(())
        }
        other => apply_secondary_palette_action(state, other),
    }
}

/// Mirrors `controller.editor.folding()` regions and collapsed anchors into `W10State::editor_folds`.
///
/// Unifies Command Palette / keyboard fold commands (`FoldAll`, `UnfoldAll`, `FoldLevel`) with
/// the live editor renderer, which reads `W10State::editor_folds` (`FD-03`).
pub(crate) fn sync_editor_folds_from_controller(state: &mut WorkbenchState) {
    use std::collections::BTreeSet;
    use crate::workbench_app::emit::editor::folding_minimap::FoldRange;
    let Ok(controller) = state.controller.try_borrow() else {
        return;
    };
    let Some(path) = controller.active_display_path() else {
        return;
    };
    let (raw_ranges, raw_anchors) = controller.folding_snapshot_1based();
    let ranges: Vec<FoldRange> = raw_ranges
        .into_iter()
        .map(|(start_line, end_line)| FoldRange { start_line, end_line })
        .collect();
    let anchors: BTreeSet<usize> = raw_anchors.into_iter().collect();
    drop(controller);
    if state.w10.editor_folds.len() >= 64
        && !state.w10.editor_folds.contains_key(&path)
        && let Some(oldest) = state.w10.editor_folds.keys().next().cloned()
    {
        state.w10.editor_folds.remove(&oldest);
    }
    state
        .w10
        .editor_folds
        .entry(path)
        .or_default()
        .sync_from_ranges_and_anchors(&ranges, &anchors);
}

fn apply_secondary_palette_action(state: &mut WorkbenchState, action: QuickOpenAction) -> Result<(), String> {
    match action {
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
            let _ = crate::workbench_app::input::diff_lsp_events::handle_format_document(state);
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
    fn fold_all_and_unfold_all_palette_actions_sync_live_w10_folds() {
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
        let folds = state
            .w10
            .editor_folds
            .get("a/mod.rs")
            .unwrap_or_else(|| panic!("expected synced editor_folds for a/mod.rs"));
        assert!(folds.is_line_hidden(2), "body of fn first (line 1) must be hidden");
        assert!(folds.is_line_hidden(9), "body of fn second (line 8) must be hidden");

        apply_edit_palette_action(&mut state, QuickOpenAction::UnfoldAll)
            .unwrap_or_else(|e| panic!("unfold all: {e}"));
        let folds = state
            .w10
            .editor_folds
            .get("a/mod.rs")
            .unwrap_or_else(|| panic!("expected editor_folds entry"));
        assert!(!folds.is_line_hidden(2));
        assert!(!folds.is_line_hidden(9));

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
