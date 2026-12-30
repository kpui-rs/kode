// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal key encoding, shortcut classification, UTF-8 forwarding, and paste helpers.

pub(crate) use crate::workbench_app::terminal::{
    TerminalShortcut, TerminalSlot, classify_terminal_shortcut, encode_terminal_key,
};

/// Windows Control modifier bit within the normalized modifier mask.
const MOD_CONTROL: u16 = 2;
const VK_C: u32 = 0x43;
const VK_V: u32 = 0x56;

/// Maximum inline byte count forwarded synchronously before switching to chunked async paste.
const INLINE_TEXT_LIMIT_BYTES: usize = 64 * 1024;

/// Outcome of routing one normalized key-down press through the interactive terminal handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalKeyOutcome {
    /// Key press does not map to a terminal shortcut or VT escape sequence.
    Unhandled,
    /// Encoded VT sequence was written to the PTY and scrollback snapped to live bottom.
    SentBytes,
    /// `Ctrl+Shift+C` requested copying the active terminal selection text (if any).
    Copy(Option<String>),
    /// `Ctrl+Shift+V` requested reading clipboard text to paste asynchronously.
    PasteRequest,
    /// `Ctrl+Shift+T` requested opening a new terminal tab cleanly.
    NewTab,
    /// `Ctrl+Shift+W` requested closing the active terminal pane or tab cleanly.
    CloseTab,
    /// `Ctrl+Shift+K` cleared retained scrollback history on the active terminal mirror.
    ClearedScrollback,
    /// `Shift+PageUp/PageDown/Home/End` adjusted local scrollback without writing to the PTY.
    ScrolledScrollback,
    /// `Alt+Left/Right` moved focus to an adjacent split terminal pane.
    FocusedPane,
}

/// Encodes one normalized virtual-key press into VT/ANSI terminal input bytes.
pub(crate) const fn encode_key(virtual_key: u32, modifiers: u16) -> Option<&'static [u8]> {
    encode_terminal_key(virtual_key, modifiers)
}

/// Handles local terminal chords (`Ctrl+Shift+C/V/K`, `Shift+PageUp/PageDown/Home/End`) and VT
/// key forwarding (`Ctrl+L` -> `\x0c`).
///
/// Any keystroke written to the shell automatically snaps the active session's scrollback offset
/// back to `0` so live output stays visible.
pub(crate) fn handle_terminal_key(
    terminal: &mut TerminalSlot,
    virtual_key: u32,
    modifiers: u16,
) -> TerminalKeyOutcome {
    if let Some(shortcut) = classify_terminal_shortcut(virtual_key, modifiers) {
        return match shortcut {
            TerminalShortcut::Copy => TerminalKeyOutcome::Copy(terminal.selected_text()),
            TerminalShortcut::Paste => TerminalKeyOutcome::PasteRequest,
            TerminalShortcut::NewTab => TerminalKeyOutcome::NewTab,
            TerminalShortcut::CloseTab => {
                let _ = terminal.request_close_active();
                TerminalKeyOutcome::CloseTab
            }
            TerminalShortcut::ClearScrollback => {
                let _ = terminal.clear_active_scrollback();
                TerminalKeyOutcome::ClearedScrollback
            }
            TerminalShortcut::ScrollPageUp => {
                let _ = terminal.scroll_active_page_up();
                TerminalKeyOutcome::ScrolledScrollback
            }
            TerminalShortcut::ScrollPageDown => {
                let _ = terminal.scroll_active_page_down();
                TerminalKeyOutcome::ScrolledScrollback
            }
            TerminalShortcut::ScrollToTop => {
                let _ = terminal.scroll_active_to_top();
                TerminalKeyOutcome::ScrolledScrollback
            }
            TerminalShortcut::ScrollToBottom => {
                let _ = terminal.snap_active_to_bottom();
                TerminalKeyOutcome::ScrolledScrollback
            }
            TerminalShortcut::FocusPrevPane => {
                if terminal.focus_adjacent_split_pane(false) {
                    TerminalKeyOutcome::FocusedPane
                } else {
                    TerminalKeyOutcome::Unhandled
                }
            }
            TerminalShortcut::FocusNextPane => {
                if terminal.focus_adjacent_split_pane(true) {
                    TerminalKeyOutcome::FocusedPane
                } else {
                    TerminalKeyOutcome::Unhandled
                }
            }
        };
    }
    // Plain `Ctrl+C` copies the current selection when one exists; with no selection it falls
    // through to the standard interrupt encoding below so the shell still receives `\x03`.
    if modifiers & 0x0F == MOD_CONTROL {
        if virtual_key == VK_C
            && let Some(text) = terminal.selected_text()
        {
            return TerminalKeyOutcome::Copy(Some(text));
        }
        if virtual_key == VK_V {
            return TerminalKeyOutcome::PasteRequest;
        }
    }
    let Some(bytes) = encode_key(virtual_key, modifiers) else {
        return TerminalKeyOutcome::Unhandled;
    };
    let _ = terminal.write_active_bytes(bytes);
    let _ = terminal.snap_active_to_bottom();
    TerminalKeyOutcome::SentBytes
}

/// Sends committed UTF-8 text to the active terminal session without blocking the UI thread.
///
/// Automatically queues an auto-snap to bottom on `terminal` so typed input returns to live output.
pub(crate) fn send_text(terminal: &TerminalSlot, text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    if text.len() > INLINE_TEXT_LIMIT_BYTES {
        paste_async(terminal, text.to_string());
        return Ok(());
    }
    terminal.write_active_bytes(text.as_bytes())
}

/// Sends committed UTF-8 text and snaps the active mirror back to live bottom immediately.
#[cfg(test)]
pub(crate) fn send_text_and_snap(terminal: &mut TerminalSlot, text: &str) -> Result<(), String> {
    let result = send_text(terminal, text);
    if !text.is_empty() {
        let _ = terminal.snap_active_to_bottom();
    }
    result
}

/// Sends arbitrarily large paste payloads asynchronously without failing on `WouldBlock`.
pub(crate) fn paste_async(terminal: &TerminalSlot, text: String) {
    terminal.paste_active_async(text);
}

/// Sends arbitrarily large paste payloads asynchronously and snaps to bottom immediately.
#[cfg(test)]
pub(crate) fn paste_async_and_snap(terminal: &mut TerminalSlot, text: String) {
    if !text.is_empty() {
        let _ = terminal.snap_active_to_bottom();
    }
    paste_async(terminal, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_terminal::driver::TerminalTransport;
    use std::time::{Duration, Instant};

    #[test]
    fn handle_terminal_key_routes_shortcuts_and_preserves_ctrl_l() {
        let mut slot = TerminalSlot::new();
        let _id = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|error| panic!("open failed: {error}"));
        assert_eq!(
            handle_terminal_key(&mut slot, 0x43, 3),
            TerminalKeyOutcome::Copy(None)
        );
        assert_eq!(
            handle_terminal_key(&mut slot, 0x56, 3),
            TerminalKeyOutcome::PasteRequest
        );
        assert_eq!(
            handle_terminal_key(&mut slot, 0x4B, 3),
            TerminalKeyOutcome::ClearedScrollback
        );
        assert_eq!(
            handle_terminal_key(&mut slot, 0x4C, 2),
            TerminalKeyOutcome::SentBytes
        );
        assert!(send_text_and_snap(&mut slot, "echo ok").is_ok());
        paste_async_and_snap(&mut slot, "pasted".to_string());
    }

    #[test]
    fn shift_page_home_end_route_to_local_scrollback_without_pty_encoding() {
        use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};

        const MOD_SHIFT: u16 = 1;
        const VK_PRIOR: u32 = 0x21;
        const VK_NEXT: u32 = 0x22;
        const VK_END: u32 = 0x23;
        const VK_HOME: u32 = 0x24;

        let mut slot = TerminalSlot::new();
        let id = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|error| panic!("open failed: {error}"));
        let init = GridDelta::new(
            TerminalRevision::INITIAL,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), 8, 4),
        )
        .with_full_repaint(true);
        assert!(slot.apply_mirror_delta_for_test(id, true, &init));
        let mut prev = TerminalRevision::new(1);
        for step in 1..=3_u32 {
            let next = TerminalRevision::new(prev.raw() + 1);
            let mut pushed = GridDelta::new(
                prev,
                TerminalSnapshotMeta::new(next, 8, 4).with_scrollback_lines(step * 4),
            )
            .with_full_repaint(true);
            assert!(pushed.push_dirty_row(0, &[TermCell::from_char('L', 0xFFFF_FFFF, 0, 0); 8]));
            assert!(slot.apply_mirror_delta_for_test(id, true, &pushed));
            prev = next;
        }
        // Shift+PageUp/PageDown/Home/End must be intercepted locally, never returning SentBytes.
        assert_eq!(handle_terminal_key(&mut slot, VK_PRIOR, MOD_SHIFT), TerminalKeyOutcome::ScrolledScrollback);
        assert_eq!(slot.screen_view(4).scroll_offset, 4);
        assert_eq!(handle_terminal_key(&mut slot, VK_HOME, MOD_SHIFT), TerminalKeyOutcome::ScrolledScrollback);
        assert_eq!(slot.screen_view(4).scroll_offset, 12);
        assert_eq!(handle_terminal_key(&mut slot, VK_NEXT, MOD_SHIFT), TerminalKeyOutcome::ScrolledScrollback);
        assert_eq!(slot.screen_view(4).scroll_offset, 8);
        assert_eq!(handle_terminal_key(&mut slot, VK_END, MOD_SHIFT), TerminalKeyOutcome::ScrolledScrollback);
        assert_eq!(slot.screen_view(4).scroll_offset, 0);
        // Confirm encode_key still refuses Shift-modified navigation keys.
        assert_eq!(encode_key(VK_PRIOR, MOD_SHIFT), None);
        assert_eq!(encode_key(VK_NEXT, MOD_SHIFT), None);
    }

    #[test]
    fn ctrl_c_copies_selection_else_interrupts_and_ctrl_v_pastes() {
        let mut slot = TerminalSlot::new();
        let _id = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|error| panic!("open failed: {error}"));
        // No selection: Ctrl+C must fall through to the SIGINT encoding, not copy.
        assert_eq!(
            handle_terminal_key(&mut slot, 0x43, 2),
            TerminalKeyOutcome::SentBytes
        );
        // Plain Ctrl+V requests a clipboard paste.
        assert_eq!(
            handle_terminal_key(&mut slot, 0x56, 2),
            TerminalKeyOutcome::PasteRequest
        );
        // Feed echo output, select everything, then Ctrl+C copies the selection text.
        slot.write_active_bytes(b"copy-me")
            .unwrap_or_else(|error| panic!("write failed: {error}"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let _ = slot.poll_deltas();
            let has_text = slot.active_mirror().is_some_and(|mirror| {
                mirror
                    .visible_lines(0, 24)
                    .0
                    .iter()
                    .any(|line| line.contains("copy-me"))
            });
            if has_text {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(slot.select_all_active());
        match handle_terminal_key(&mut slot, 0x43, 2) {
            TerminalKeyOutcome::Copy(Some(text)) => assert!(text.contains("copy-me")),
            other => panic!("expected Copy(Some(_)), got {other:?}"),
        }
    }
}
