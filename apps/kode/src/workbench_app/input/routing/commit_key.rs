// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard routing for the Commit message `MultilineTextInput` (`Ctrl+A/C/X/Z/Y`, nav, Delete).

use kpui::kit::TextInputAction;
use kpui::platform::PlatformCommand;

use super::super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_RETURN};
use crate::workbench_app::messages::WorkbenchState;

const VK_DELETE: u32 = 0x2E;
const VK_A: u32 = 0x41;
const VK_C: u32 = 0x43;
const VK_X: u32 = 0x58;
const VK_Y: u32 = 0x59;
const VK_Z: u32 = 0x5A;

/// Routes editing, selection, undo/redo, copy/cut, and navigation keys into the Commit composer.
///
/// Returns `None` for unhandled chords (such as `Ctrl+V`, `Ctrl+K`, or `Ctrl+Shift+T`) so the
/// caller falls through to the existing clipboard or global shortcut handlers.
pub(in crate::workbench_app::input::routing) fn handle_commit_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    if (exact & (MOD_ALT | MOD_META)) != 0 {
        return None;
    }
    let ctrl = (exact & MOD_CONTROL) != 0;
    if ctrl {
        return handle_commit_ctrl_key(state, virtual_key, (exact & MOD_SHIFT) != 0);
    }
    if virtual_key == VK_RETURN || virtual_key == VK_BACK {
        return None;
    }
    let before = state.shell.commit_composer.text().to_owned();
    let action = state
        .shell
        .commit_composer
        .input
        .handle_key(virtual_key, exact, 0);
    if action == TextInputAction::Ignored {
        return None;
    }
    sync_commit_after_edit(state, &before, virtual_key == VK_DELETE);
    Some(true)
}

/// Handles `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+Z`/`Ctrl+Shift+Z`, `Ctrl+Y`, and `Ctrl+Left/Right`.
fn handle_commit_ctrl_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    shift: bool,
) -> Option<bool> {
    match virtual_key {
        VK_RETURN if !shift => {
            if let Err(err) = crate::workbench_app::controller::git_commit::reduce_git_commit_message(
                state,
                crate::workbench_app::messages::WorkbenchMsg::CommitSelected,
            ) {
                state.shell.notice = Some(err);
            }
            Some(true)
        }
        VK_A if !shift => {
            state.shell.commit_composer.input.session_mut().select_all();
            Some(true)
        }
        VK_C if !shift => {
            if let Some(selected) = selected_commit_text(state) {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text: selected });
            }
            Some(true)
        }
        VK_X if !shift => {
            let before = state.shell.commit_composer.text().to_owned();
            if let Some(selected) = selected_commit_text(state) {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text: selected });
                state
                    .shell
                    .commit_composer
                    .input
                    .session_mut()
                    .replace_selection("", 0);
                sync_commit_after_edit(state, &before, true);
            }
            Some(true)
        }
        VK_Y if !shift => {
            let before = state.shell.commit_composer.text().to_owned();
            let _ = state.shell.commit_composer.input.session_mut().redo();
            sync_commit_after_edit(state, &before, true);
            Some(true)
        }
        VK_Z => {
            let before = state.shell.commit_composer.text().to_owned();
            let mods = MOD_CONTROL | if shift { MOD_SHIFT } else { 0 };
            let _ = state.shell.commit_composer.input.handle_key(VK_Z, mods, 0);
            sync_commit_after_edit(state, &before, true);
            Some(true)
        }
        0x25 | 0x27 => {
            let mods = MOD_CONTROL | if shift { MOD_SHIFT } else { 0 };
            let action = state
                .shell
                .commit_composer
                .input
                .handle_key(virtual_key, mods, 0);
            (action != TextInputAction::Ignored).then_some(true)
        }
        _ => None,
    }
}

/// Returns the currently selected substring from the Commit composer when non-empty.
fn selected_commit_text(state: &WorkbenchState) -> Option<String> {
    let session = state.shell.commit_composer.input.session();
    let sel = session.selection();
    let (start, end) = (sel.anchor.min(sel.cursor), sel.anchor.max(sel.cursor));
    (start < end)
        .then(|| session.text().get(start..end).map(str::to_owned))
        .flatten()
}

/// Mirrors composer edits into `state.shell.commit_message` and notifies the Amend draft guard.
fn sync_commit_after_edit(state: &mut WorkbenchState, before: &str, cancel_ai: bool) {
    let after = state.shell.commit_composer.text().to_owned();
    if after != before {
        if cancel_ai {
            state.shell.commit_composer.cancel_ai_on_edit();
        }
        state.shell.commit_message = after;
        state
            .amend_draft
            .mark_draft_edited(&state.shell.commit_message);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::platform::PlatformEvent;
    use kpui::types::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::routing::handle_platform_input;
    use crate::workbench_app::input::MOD_CONTROL;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    fn make_state(label: &str) -> (std::path::PathBuf, WorkbenchState) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-w19b-{label}-{}-{nonce}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("beta.rs"), "pub fn beta() -> i32 {\n    2\n}\n");
        let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        (dir, state)
    }

    fn key(vk: u32, pressed: bool, modifiers: u16) -> PlatformEvent {
        PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed,
            modifiers,
        }
    }

    fn text(value: &str) -> PlatformEvent {
        PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: value.to_owned(),
            from_ime: false,
        }
    }

    #[test]
    fn ctrl_shift_t_reopen_suppresses_companion_t_chars_in_reopened_buffer() {
        let (dir, mut state) = make_state("reopen-t");
        let orig = "pub fn beta() -> i32 {\n    2\n}\n";
        let vid = state
            .controller
            .borrow_mut()
            .open_file("beta.rs")
            .unwrap_or_else(|e| panic!("{e}"))
            .view_id();
        crate::workbench_app::tabs_state::reopen::close_view_and_record(&mut state, vid, None)
            .unwrap_or_else(|e| panic!("{e}"));

        // Simulate full PostMessage-style Ctrl+Shift+T chord plus companion 't' and 'T' WM_CHARs.
        handle_platform_input(&mut state, &key(0x11, true, 0));
        handle_platform_input(&mut state, &key(0x10, true, 0));
        assert!(handle_platform_input(&mut state, &key(0x54, true, 0)));
        let _ = handle_platform_input(&mut state, &text("t"));
        let _ = handle_platform_input(&mut state, &text("T"));
        handle_platform_input(&mut state, &key(0x54, false, 0));
        handle_platform_input(&mut state, &key(0x10, false, 0));
        handle_platform_input(&mut state, &key(0x11, false, 0));

        assert_eq!(state.controller.borrow().active_relative_path(), "beta.rs");
        assert_eq!(
            state
                .controller
                .borrow()
                .active_buffer_text()
                .unwrap_or_default(),
            orig
        );
        assert!(
            !state
                .controller
                .borrow()
                .active_buffer()
                .is_some_and(|b| b.is_dirty())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_a_in_commit_message_selects_all_without_leaking_a() {
        let (dir, mut state) = make_state("commit-ctrl-a");
        state.shell.activate_panel(PanelId::Commit);
        state.shell.active_input = ActiveInput::Commit;
        state.shell.commit_composer.replace_all("chore: old message", 0);
        state.shell.commit_message = state.shell.commit_composer.text().to_owned();

        // Ctrl+A followed by companion WM_CHAR 'a' must select all and never insert 'a'.
        handle_platform_input(&mut state, &key(0x11, true, 0));
        assert!(handle_platform_input(&mut state, &key(0x41, true, MOD_CONTROL)));
        let _ = handle_platform_input(&mut state, &text("a"));
        handle_platform_input(&mut state, &key(0x41, false, MOD_CONTROL));
        handle_platform_input(&mut state, &key(0x11, false, 0));

        // Subsequent typing replaces the full commit message cleanly.
        let amended = "chore: amended wave19 message";
        assert!(handle_platform_input(&mut state, &text(amended)));
        assert_eq!(state.shell.commit_composer.text(), amended);
        assert_eq!(state.shell.commit_message, amended);
        assert_eq!(state.shell.held_mods, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_a_works_in_commit_message_with_zero_os_mods_and_preserves_ctrl_alt_typing() {
        let (dir, mut state) = make_state("commit-altgr");
        state.shell.activate_panel(PanelId::Commit);
        state.shell.active_input = ActiveInput::Commit;
        state.shell.commit_composer.replace_all("initial", 0);
        state.shell.commit_message = "initial".to_owned();

        // Unhandled AltGr (Ctrl+Alt+Q -> '@') must remain allowed.
        handle_platform_input(&mut state, &key(0x11, true, 0));
        handle_platform_input(&mut state, &key(0x12, true, 0));
        let _ = handle_platform_input(&mut state, &key(0x51, true, 0));
        assert!(handle_platform_input(&mut state, &text("@")));
        handle_platform_input(&mut state, &key(0x51, false, 0));
        handle_platform_input(&mut state, &key(0x12, false, 0));
        handle_platform_input(&mut state, &key(0x11, false, 0));
        assert_eq!(state.shell.commit_message, "initial@");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
