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
        QuickOpenAction::FoldAll => super::reduce::with_controller(state, |c| {
            let _ = c.fold_all_active();
            Ok(())
        }),
        QuickOpenAction::UnfoldAll => super::reduce::with_controller(state, |c| {
            let _ = c.unfold_all_active();
            Ok(())
        }),
        QuickOpenAction::FoldLevel2 => super::reduce::with_controller(state, |c| {
            let _ = c.fold_level_active(2);
            Ok(())
        }),
        QuickOpenAction::ToggleGitBlame => {
            state.shell.w6.blame_visible = !state.shell.w6.blame_visible;
            if state.shell.w6.blame_visible {
                crate::workbench_app::emit::editor::gutter_diff::request_blame_async(state, None);
            }
            Ok(())
        }
        other => apply_lsp_palette_action(state, other),
    }
}

fn apply_lsp_palette_action(state: &mut WorkbenchState, action: QuickOpenAction) -> Result<(), String> {
    match action {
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
