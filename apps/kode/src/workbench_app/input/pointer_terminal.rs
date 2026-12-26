// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal pointer link-open and keyboard chord routing extracted from `pointer_bridge.rs`.

use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px};

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::links::{ResolvedLinkAction, open_safe_url};

const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_ROW_KEY_BASE: u64 = 100;
const VK_F: u32 = 0x46;

/// Routes text input into the terminal find bar when open, or forwards UTF-8 bytes to the PTY.
pub(super) fn handle_terminal_text_input(state: &mut WorkbenchState, text: &str) -> bool {
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && controller.terminal_slot().is_find_open()
    {
        controller.terminal_slot_mut().append_find_query(text);
        return true;
    }
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    super::terminal::send_text(controller.terminal_slot(), text).is_ok()
}

/// Handles `Ctrl+Shift+C/V/K/F`, `Ctrl+Up/Down` OSC-133 jump, and find navigation inside terminal.
pub(super) fn handle_terminal_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let exact = modifiers & 0x0F;
    if (exact == super::MOD_CONTROL || exact == (super::MOD_CONTROL | super::MOD_SHIFT))
        && virtual_key == VK_F
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let query = controller
            .terminal_slot()
            .selected_text()
            .unwrap_or_default();
        controller.terminal_slot_mut().open_find_with_query(query);
        return Some(true);
    }
    if exact == super::MOD_CONTROL
        && (virtual_key == super::VK_UP || virtual_key == super::VK_DOWN)
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let jumped = if virtual_key == super::VK_UP {
            controller.terminal_slot_mut().jump_prev_command()
        } else {
            controller.terminal_slot_mut().jump_next_command()
        };
        return jumped.is_some().then_some(true);
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && controller.terminal_slot().is_find_open()
    {
        if virtual_key == super::VK_ESCAPE && exact == 0 {
            controller.terminal_slot_mut().close_find();
            return Some(true);
        }
        if virtual_key == super::VK_BACK && exact == 0 {
            controller.terminal_slot_mut().pop_find_query();
            return Some(true);
        }
        if virtual_key == super::VK_RETURN && exact == 0 {
            let _ = controller.terminal_slot_mut().find_next_match();
            return Some(true);
        }
        if virtual_key == super::VK_RETURN && exact == super::MOD_SHIFT {
            let _ = controller.terminal_slot_mut().find_prev_match();
            return Some(true);
        }
    }
    let outcome = {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        super::terminal::handle_terminal_key(
            controller.terminal_slot_mut(),
            virtual_key,
            modifiers,
        )
    };
    match outcome {
        super::terminal::TerminalKeyOutcome::Unhandled => None,
        super::terminal::TerminalKeyOutcome::SentBytes
        | super::terminal::TerminalKeyOutcome::ClearedScrollback => Some(true),
        super::terminal::TerminalKeyOutcome::Copy(Some(text)) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        super::terminal::TerminalKeyOutcome::Copy(None) => Some(true),
        super::terminal::TerminalKeyOutcome::PasteRequest => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::RequestClipboardText {
                        window: state.window_id,
                    });
            }
            Some(true)
        }
    }
}

/// Resolves and opens a safe URL or workspace `file:line[:col]` link on `Ctrl+Click`.
pub(super) fn try_open_terminal_link(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_idx: usize,
    visible_rows: usize,
) -> bool {
    let row_key = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64));
    let Some(byte_offset) = ctx
        .text_hit_test(LocalNodeKey::semantic(row_key.child(2)), pt)
        .map(|caret| caret.byte_offset())
    else {
        return false;
    };
    let action = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.terminal_slot().resolve_link_at(row_idx, byte_offset, visible_rows));
    match action {
        Some(ResolvedLinkAction::OpenUrl(url)) => {
            let _ = open_safe_url(&url);
            true
        }
        Some(ResolvedLinkAction::OpenFile {
            relative_path,
            line,
            col,
        }) => {
            let opened = state
                .controller
                .try_borrow_mut()
                .ok()
                .is_some_and(|mut c| c.open_file_at(&relative_path, line, col).is_ok());
            if opened {
                state.shell.active_input = ActiveInput::Editor;
            }
            opened
        }
        None => false,
    }
}
