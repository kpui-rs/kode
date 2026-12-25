// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal key encoding, shortcut classification, UTF-8 forwarding, and paste helpers.

pub(crate) use crate::workbench_app::terminal::{
    TerminalShortcut, TerminalSlot, classify_terminal_shortcut, encode_terminal_key,
};

/// Maximum inline byte count forwarded synchronously before switching to chunked async paste.
const INLINE_TEXT_LIMIT_BYTES: usize = 64 * 1024;

/// Outcome of routing one normalized key-down press through the interactive terminal handler.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
)]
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
    /// `Ctrl+Shift+K` cleared retained scrollback history on the active terminal mirror.
    ClearedScrollback,
}

/// Encodes one normalized virtual-key press into VT/ANSI terminal input bytes.
pub(crate) const fn encode_key(virtual_key: u32, modifiers: u16) -> Option<&'static [u8]> {
    encode_terminal_key(virtual_key, modifiers)
}

/// Handles local terminal chords (`Ctrl+Shift+C/V/K`) and VT key forwarding (`Ctrl+L` -> `\x0c`).
///
/// Any keystroke written to the shell automatically snaps the active session's scrollback offset
/// back to `0` so live output stays visible.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
)]
pub(crate) fn handle_terminal_key(
    terminal: &mut TerminalSlot,
    virtual_key: u32,
    modifiers: u16,
) -> TerminalKeyOutcome {
    if let Some(shortcut) = classify_terminal_shortcut(virtual_key, modifiers) {
        return match shortcut {
            TerminalShortcut::Copy => TerminalKeyOutcome::Copy(terminal.selected_text()),
            TerminalShortcut::Paste => TerminalKeyOutcome::PasteRequest,
            TerminalShortcut::ClearScrollback => {
                let _ = terminal.clear_active_scrollback();
                TerminalKeyOutcome::ClearedScrollback
            }
        };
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
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
)]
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
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "wired by Wave 7B Integration Owner in input.rs")
)]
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
}
