// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal key encoding, UTF-8 text forwarding, and non-blocking paste helpers.

pub(crate) use crate::workbench_app::terminal::encode_terminal_key;
use crate::workbench_app::terminal::TerminalSlot;

/// Maximum inline byte count forwarded synchronously before switching to chunked async paste.
const INLINE_TEXT_LIMIT_BYTES: usize = 64 * 1024;

/// Encodes one normalized virtual-key press into VT/ANSI terminal input bytes.
pub(crate) const fn encode_key(virtual_key: u32, modifiers: u16) -> Option<&'static [u8]> {
    encode_terminal_key(virtual_key, modifiers)
}

/// Sends committed UTF-8 text to the active terminal session without blocking the UI thread.
///
/// Small payloads write via `feed_bytes`; payloads exceeding `64 KiB` transparently switch to
/// the background chunked paste path.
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

/// Sends arbitrarily large paste payloads asynchronously without failing on `WouldBlock`.
pub(crate) fn paste_async(terminal: &TerminalSlot, text: String) {
    terminal.paste_active_async(text);
}
