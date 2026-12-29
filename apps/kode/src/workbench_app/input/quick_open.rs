// @author kongweiguang
#![deny(unsafe_code)]

//! Modal keyboard, text, and global shortcut adapters for the unified Quick Open modal.

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT};
use super::{
    VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, VK_UP,
};
use crate::workbench_app::quick_open::{QuickOpenAccept, QuickOpenMode, QuickOpenState};

const VK_A: u32 = 0x41;
const VK_E: u32 = 0x45;
const VK_G: u32 = 0x47;
const VK_N: u32 = 0x4E;
const VK_O: u32 = 0x4F;
const VK_P: u32 = 0x50;
const VK_F12: u32 = 0x7B;

/// Outcome returned after routing a key or text event through Quick Open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenInputOutcome {
    /// Quick Open is closed; caller should continue normal routing.
    Ignored,
    /// Quick Open consumed the event so nothing leaks to the editor underneath.
    Handled,
    /// User cancelled and closed Quick Open (`Esc`).
    Dismissed,
    /// User accepted an item or valid `:line[:col]` target (`Enter`).
    Accepted(QuickOpenAccept),
}

/// Maps canonical global Quick Open shortcuts (`Ctrl+Shift+N`, `Ctrl+Shift+A`, `Ctrl+Shift+P`,
/// `Ctrl+F12`, `Ctrl+Shift+O`, `Ctrl+G`, `Ctrl+E`).
#[must_use]
pub(crate) const fn match_quick_open_shortcut(
    virtual_key: u32,
    modifiers: u16,
) -> Option<QuickOpenMode> {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    match (exact, virtual_key) {
        (m, VK_N) if m == (MOD_CONTROL | MOD_SHIFT) => Some(QuickOpenMode::Files),
        (MOD_CONTROL, VK_E) => Some(QuickOpenMode::RecentFiles),
        (MOD_CONTROL, VK_G) => Some(QuickOpenMode::GoToLine),
        (m, VK_A) if m == (MOD_CONTROL | MOD_SHIFT) => Some(QuickOpenMode::Commands),
        (m, VK_P) if m == (MOD_CONTROL | MOD_SHIFT) => Some(QuickOpenMode::Commands),
        (MOD_CONTROL, VK_F12) => Some(QuickOpenMode::Symbols),
        (m, VK_O) if m == (MOD_CONTROL | MOD_SHIFT) => Some(QuickOpenMode::Symbols),
        _ => None,
    }
}

/// Routes key-down events while Quick Open is active, swallowing every key to block leakage.
pub(crate) fn handle_quick_open_key(
    state: &mut QuickOpenState,
    virtual_key: u32,
    modifiers: u16,
) -> QuickOpenInputOutcome {
    if !state.open {
        return QuickOpenInputOutcome::Ignored;
    }
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if let Some(target_mode) = match_quick_open_shortcut(virtual_key, exact) {
        if target_mode == QuickOpenMode::RecentFiles {
            // Ctrl+E always re-enters the recent-files ping-pong view with the previous file
            // preselected, even when the modal is already open on another mode.
            state.open_with_mode(QuickOpenMode::RecentFiles);
        } else {
            state.switch_mode(target_mode);
        }
        return QuickOpenInputOutcome::Handled;
    }

    match virtual_key {
        VK_ESCAPE => {
            state.close();
            QuickOpenInputOutcome::Dismissed
        }
        VK_RETURN => {
            let keep = state.keep_open || (exact & (MOD_SHIFT | MOD_ALT)) != 0;
            match state.accept_selected_with_keep_open(keep) {
                Some(accepted) => QuickOpenInputOutcome::Accepted(accepted),
                None => QuickOpenInputOutcome::Handled,
            }
        }
        VK_UP => {
            state.select_prev();
            QuickOpenInputOutcome::Handled
        }
        VK_DOWN => {
            state.select_next();
            QuickOpenInputOutcome::Handled
        }
        VK_PRIOR => {
            state.select_page(false);
            QuickOpenInputOutcome::Handled
        }
        VK_NEXT => {
            state.select_page(true);
            QuickOpenInputOutcome::Handled
        }
        VK_HOME if exact == 0 => {
            state.select_edge(false);
            QuickOpenInputOutcome::Handled
        }
        VK_END if exact == 0 => {
            state.select_edge(true);
            QuickOpenInputOutcome::Handled
        }
        VK_BACK => {
            let _ = state.pop_char();
            QuickOpenInputOutcome::Handled
        }
        VK_TAB => {
            cycle_mode(state, exact & MOD_SHIFT != 0);
            QuickOpenInputOutcome::Handled
        }
        // Swallow all remaining keys while open so editor shortcuts/arrows never leak underneath.
        _ => QuickOpenInputOutcome::Handled,
    }
}

/// Routes committed scalar text into the active Quick Open query field.
pub(crate) fn handle_quick_open_text(
    state: &mut QuickOpenState,
    text: &str,
) -> QuickOpenInputOutcome {
    if !state.open {
        return QuickOpenInputOutcome::Ignored;
    }
    let _ = state.push_text(text);
    QuickOpenInputOutcome::Handled
}

/// Cycles across Search Everywhere modes (`All`, `Files`, `GoToLine`, `Commands`, `Symbols`) on `Tab` / `Shift+Tab`.
fn cycle_mode(state: &mut QuickOpenState, reverse: bool) {
    let all = QuickOpenMode::CYCLE;
    let current = state.mode();
    let idx = all.iter().position(|&m| m == current).unwrap_or(0);
    let next_idx = if reverse {
        (idx + all.len() - 1) % all.len()
    } else {
        (idx + 1) % all.len()
    };
    state.switch_mode(all[next_idx]);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kode_core::WorkspaceFileIndex;

    use super::*;

    #[test]
    fn shortcuts_map_to_all_four_quick_open_modes() {
        assert_eq!(
            match_quick_open_shortcut(VK_N, MOD_CONTROL | MOD_SHIFT),
            Some(QuickOpenMode::Files)
        );
        assert_eq!(
            match_quick_open_shortcut(VK_E, MOD_CONTROL),
            Some(QuickOpenMode::RecentFiles)
        );
        assert_eq!(
            match_quick_open_shortcut(VK_G, MOD_CONTROL),
            Some(QuickOpenMode::GoToLine)
        );
        assert_eq!(
            match_quick_open_shortcut(VK_A, MOD_CONTROL | MOD_SHIFT),
            Some(QuickOpenMode::Commands)
        );
        assert_eq!(
            match_quick_open_shortcut(VK_P, MOD_CONTROL | MOD_SHIFT),
            Some(QuickOpenMode::Commands)
        );
        assert_eq!(match_quick_open_shortcut(VK_P, MOD_CONTROL), None);
        assert_eq!(
            match_quick_open_shortcut(VK_P, MOD_CONTROL | MOD_SHIFT | MOD_ALT),
            None
        );
        assert_eq!(
            match_quick_open_shortcut(VK_F12, MOD_CONTROL),
            Some(QuickOpenMode::Symbols)
        );
        assert_eq!(
            match_quick_open_shortcut(VK_O, MOD_CONTROL | MOD_SHIFT),
            Some(QuickOpenMode::Symbols)
        );
        assert_eq!(match_quick_open_shortcut(VK_N, MOD_ALT), None);
    }

    #[test]
    fn closed_modal_ignores_events_and_open_modal_swallows_all_keys() {
        let mut state = QuickOpenState::new();
        assert_eq!(
            handle_quick_open_key(&mut state, VK_DOWN, 0),
            QuickOpenInputOutcome::Ignored
        );
        assert_eq!(
            handle_quick_open_text(&mut state, "abc"),
            QuickOpenInputOutcome::Ignored
        );

        state.set_workspace_gen(1);
        state.apply_index_snapshot(Arc::new(WorkspaceFileIndex::from_paths(
            vec!["a.rs".to_owned(), "b.rs".to_owned()],
            1,
        )));
        state.open_with_mode(QuickOpenMode::Files);

        assert_eq!(
            handle_quick_open_key(&mut state, 0x41, 0),
            QuickOpenInputOutcome::Handled
        );
        assert_eq!(
            handle_quick_open_text(&mut state, "b"),
            QuickOpenInputOutcome::Handled
        );
        assert_eq!(state.query, "b");
        assert_eq!(state.selected, 0);

        let accepted = handle_quick_open_key(&mut state, VK_RETURN, 0);
        assert_eq!(
            accepted,
            QuickOpenInputOutcome::Accepted(QuickOpenAccept::OpenFile {
                path: "b.rs".to_owned()
            })
        );
        assert!(!state.open);

        state.open_with_mode(QuickOpenMode::Files);
        assert_eq!(
            handle_quick_open_key(&mut state, VK_ESCAPE, 0),
            QuickOpenInputOutcome::Dismissed
        );
        assert!(!state.open);
    }

    #[test]
    fn tab_cycles_modes_and_backspace_updates_prefix() {
        let mut state = QuickOpenState::new();
        state.open_with_mode(QuickOpenMode::Files);
        assert_eq!(state.mode(), QuickOpenMode::Files);
        handle_quick_open_key(&mut state, VK_TAB, 0);
        assert_eq!(state.mode(), QuickOpenMode::GoToLine);
        handle_quick_open_key(&mut state, VK_TAB, 0);
        assert_eq!(state.mode(), QuickOpenMode::Commands);
        handle_quick_open_key(&mut state, VK_TAB, 0);
        assert_eq!(state.mode(), QuickOpenMode::Symbols);
        handle_quick_open_key(&mut state, VK_TAB, 0);
        assert_eq!(state.mode(), QuickOpenMode::All);
        handle_quick_open_key(&mut state, VK_TAB, MOD_SHIFT);
        assert_eq!(state.mode(), QuickOpenMode::Symbols);
        handle_quick_open_key(&mut state, VK_BACK, 0);
        assert_eq!(state.mode(), QuickOpenMode::Files);
    }

    #[test]
    fn shift_enter_and_keep_open_accept_without_closing_modal() {
        let mut state = QuickOpenState::new();
        state.set_workspace_gen(1);
        state.apply_index_snapshot(Arc::new(WorkspaceFileIndex::from_paths(
            vec!["alpha.rs".to_owned(), "beta.rs".to_owned()],
            1,
        )));
        state.open_with_mode(QuickOpenMode::Files);

        let first = handle_quick_open_key(&mut state, VK_RETURN, MOD_SHIFT);
        assert!(matches!(
            first,
            QuickOpenInputOutcome::Accepted(QuickOpenAccept::OpenFile { .. })
        ));
        assert!(state.open, "Shift+Enter must keep Quick Open open");

        state.keep_open = true;
        handle_quick_open_key(&mut state, VK_DOWN, 0);
        let second = handle_quick_open_key(&mut state, VK_RETURN, 0);
        assert!(matches!(
            second,
            QuickOpenInputOutcome::Accepted(QuickOpenAccept::OpenFile { .. })
        ));
        assert!(state.open, "keep_open toggle must keep Quick Open open");

        state.keep_open = false;
        let third = handle_quick_open_key(&mut state, VK_RETURN, 0);
        assert!(matches!(
            third,
            QuickOpenInputOutcome::Accepted(QuickOpenAccept::OpenFile { .. })
        ));
        assert!(!state.open);
    }
}
