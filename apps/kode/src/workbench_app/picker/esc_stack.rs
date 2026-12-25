// @author kongweiguang
#![deny(unsafe_code)]

//! Global single-authority `Esc` consumption priority stack (`kode/10` section 4.4).

#![cfg_attr(not(test), allow(dead_code, reason = "Hooked into global Esc handler during Wave F integration"))]

/// Ordered `Esc` target layers from highest to lowest priority; first hit stops bubbling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EscLayer {
    Ime,
    KeyChordRecorder,
    ActiveOverlay,
    Picker,
    FindOrEx,
    MultiCursor,
    VimInsert,
    ActiveToolWindow,
}

/// Snapshot of active UI scopes consulted when pressing `Esc`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EscContext {
    pub(crate) ime_composing: bool,
    pub(crate) recording_key_chord: bool,
    pub(crate) menu_modal_or_tooltip_open: bool,
    pub(crate) picker_open: bool,
    pub(crate) find_or_ex_open: bool,
    pub(crate) has_multi_cursors: bool,
    pub(crate) vim_insert_mode: bool,
    pub(crate) active_tool_window_focused: bool,
}

/// Resolves the unique highest-priority consumer for one `Esc` keystroke.
#[must_use]
pub(crate) const fn resolve_esc_target(ctx: &EscContext) -> Option<EscLayer> {
    if ctx.ime_composing {
        Some(EscLayer::Ime)
    } else if ctx.recording_key_chord {
        Some(EscLayer::KeyChordRecorder)
    } else if ctx.menu_modal_or_tooltip_open {
        Some(EscLayer::ActiveOverlay)
    } else if ctx.picker_open {
        Some(EscLayer::Picker)
    } else if ctx.find_or_ex_open {
        Some(EscLayer::FindOrEx)
    } else if ctx.has_multi_cursors {
        Some(EscLayer::MultiCursor)
    } else if ctx.vim_insert_mode {
        Some(EscLayer::VimInsert)
    } else if ctx.active_tool_window_focused {
        Some(EscLayer::ActiveToolWindow)
    } else {
        None
    }
}
