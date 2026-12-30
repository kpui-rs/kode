// @author kongweiguang
#![deny(unsafe_code)]

//! Pure virtual-key to VT/ANSI escape-sequence encoding for interactive terminal input.

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;
const MOD_META: u16 = 8;

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_DELETE: u32 = 0x2E;
const VK_C: u32 = 0x43;
const VK_D: u32 = 0x44;
const VK_K: u32 = 0x4B;
const VK_L: u32 = 0x4C;
const VK_T: u32 = 0x54;
const VK_V: u32 = 0x56;
const VK_W: u32 = 0x57;
const VK_Z: u32 = 0x5A;

/// Local UI shortcut actions intercepted before forwarding bytes to the active shell PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalShortcut {
    /// Copies active mouse selection text to clipboard (`Ctrl+Shift+C`).
    Copy,
    /// Requests clipboard text to paste into the active terminal (`Ctrl+Shift+V`).
    Paste,
    /// Opens a new terminal tab cleanly (`Ctrl+Shift+T`).
    NewTab,
    /// Closes the active terminal pane or tab cleanly (`Ctrl+Shift+W`).
    CloseTab,
    /// Clears retained scrollback history on the active terminal mirror (`Ctrl+Shift+K`).
    ClearScrollback,
    /// Scrolls local scrollback up by one viewport page (`Shift+PageUp`).
    ScrollPageUp,
    /// Scrolls local scrollback down by one viewport page (`Shift+PageDown`).
    ScrollPageDown,
    /// Jumps local scrollback to the oldest retained line (`Shift+Home`).
    ScrollToTop,
    /// Snaps local scrollback back to live bottom output (`Shift+End`).
    ScrollToBottom,
    /// Moves focus to the previous split terminal pane (`Alt+Left`).
    FocusPrevPane,
    /// Moves focus to the next split terminal pane (`Alt+Right`).
    FocusNextPane,
}

/// Classifies local terminal chords while keeping `Ctrl+L` flowing to the shell as `\x0c`.
///
/// Intercepts `Shift+PageUp/PageDown/Home/End` before PTY encoding so local scrollback navigation
/// works reliably instead of being dropped when `Shift` is held. `Alt+Left/Right` switch focus
/// between split terminal panes when a split layout is active.
pub(crate) const fn classify_terminal_shortcut(
    virtual_key: u32,
    modifiers: u16,
) -> Option<TerminalShortcut> {
    let exact_mods = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact_mods == MOD_ALT {
        return match virtual_key {
            VK_LEFT => Some(TerminalShortcut::FocusPrevPane),
            VK_RIGHT => Some(TerminalShortcut::FocusNextPane),
            _ => None,
        };
    }
    if exact_mods == MOD_SHIFT {
        return match virtual_key {
            VK_PRIOR => Some(TerminalShortcut::ScrollPageUp),
            VK_NEXT => Some(TerminalShortcut::ScrollPageDown),
            VK_HOME => Some(TerminalShortcut::ScrollToTop),
            VK_END => Some(TerminalShortcut::ScrollToBottom),
            _ => None,
        };
    }
    if exact_mods != (MOD_CONTROL | MOD_SHIFT) {
        return None;
    }
    match virtual_key {
        VK_C => Some(TerminalShortcut::Copy),
        VK_V => Some(TerminalShortcut::Paste),
        VK_T => Some(TerminalShortcut::NewTab),
        VK_W => Some(TerminalShortcut::CloseTab),
        VK_K => Some(TerminalShortcut::ClearScrollback),
        _ => None,
    }
}

/// Encodes one normalized virtual-key press into VT/ANSI terminal input bytes.
///
/// Shared between `input/terminal.rs` and unit tests so key encoding has a single owner.
pub(crate) const fn encode_terminal_key(virtual_key: u32, modifiers: u16) -> Option<&'static [u8]> {
    let exact_mods = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    if exact_mods == MOD_CONTROL {
        return match virtual_key {
            VK_C => Some(b"\x03"),
            VK_D => Some(b"\x04"),
            VK_L => Some(b"\x0c"),
            VK_Z => Some(b"\x1a"),
            _ => None,
        };
    }
    if exact_mods != 0 {
        return None;
    }
    match virtual_key {
        VK_RETURN => Some(b"\r"),
        VK_BACK => Some(b"\x7f"),
        VK_TAB => Some(b"\t"),
        VK_ESCAPE => Some(b"\x1b"),
        VK_UP => Some(b"\x1b[A"),
        VK_DOWN => Some(b"\x1b[B"),
        VK_RIGHT => Some(b"\x1b[C"),
        VK_LEFT => Some(b"\x1b[D"),
        VK_HOME => Some(b"\x1b[H"),
        VK_END => Some(b"\x1b[F"),
        VK_DELETE => Some(b"\x1b[3~"),
        VK_PRIOR => Some(b"\x1b[5~"),
        VK_NEXT => Some(b"\x1b[6~"),
        _ => None,
    }
}
