// @author kongweiguang
#![deny(unsafe_code)]

//! Structured inline IME preedit routing, clause classification, and Undo-isolation guards.

use kpui::types::ImeComposition;

use super::editor::pointer::PointerSelectionState;
use crate::workbench_app::messages::WorkbenchState;

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_S: u32 = 0x53;
const VK_Y: u32 = 0x59;
const VK_Z: u32 = 0x5A;
const MOD_CONTROL: u16 = 2;

/// Visual styling bucket for one slice of inline IME preedit text.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Consumed by editor inline preedit rendering after WP-C3 merge.")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImeClauseKind {
    /// Unconverted pinyin/kana input rendered with muted 1.0px underline.
    Input,
    /// Active target conversion clause rendered with 40% selected bg + 1.5px accent underline.
    Target,
    /// Converted non-target clause rendered with standard muted underline.
    Converted,
    /// Error clause reported by the input method.
    Error,
}

/// One UTF-8 preedit slice paired with its visual clause styling bucket.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Consumed by editor inline preedit rendering after WP-C3 merge.")
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImePreeditSpan {
    pub(crate) text: String,
    pub(crate) kind: ImeClauseKind,
}

/// Updates live transient IME preedit from a simple `ImeComposition` text string.
///
/// Preedit state never mutates the document buffer, dirty flag, or Undo history.
pub(crate) fn apply_ime_text(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
    composition: &str,
) {
    let payload = if composition.is_empty() {
        None
    } else {
        Some(ImeComposition::from_text(composition))
    };
    apply_ime_payload(state, pointer, payload);
}

/// Updates live transient IME preedit from a full structured `ImeCompositionUpdate`.
pub(crate) fn apply_ime_update(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
    composition: &ImeComposition,
) {
    let payload = if composition.is_empty() {
        None
    } else {
        Some(composition.clone())
    };
    apply_ime_payload(state, pointer, payload);
}

/// Clears all transient IME preedit state on commit, cancel, blur, or capture loss.
pub(crate) fn clear_ime_state(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
) {
    apply_ime_payload(state, pointer, None);
}

/// Synchronizes `WorkbenchState` and `PointerSelectionState` without touching Undo history.
fn apply_ime_payload(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
    payload: Option<ImeComposition>,
) {
    let composing = payload.as_ref().is_some_and(|c| !c.is_empty());
    let anchor = state
        .controller
        .try_borrow()
        .ok()
        .map_or(0, |c| c.active_view_state().offset as usize);
    if let Some(comp) = payload.as_ref() {
        let s = comp.text[..comp.caret_range_utf8.start.min(comp.text.len())]
            .encode_utf16()
            .count();
        let e = comp.text[..comp.caret_range_utf8.end.min(comp.text.len())]
            .encode_utf16()
            .count();
        super::editor::ime_clipboard_wire::sync_ime_composition(anchor, &comp.text, s..e);
    } else {
        super::editor::ime_clipboard_wire::sync_ime_composition(anchor, "", 0..0);
    }
    state.ime_composing = composing;
    state.ime_composition = payload;
    if let Some(ptr) = pointer {
        super::editor::pointer::handle_ime_composition_change(ptr, composing);
    }
}

/// Handles `ImeComposition` and `ImeCompositionUpdate` events, returning `Some(true)` when handled.
pub(crate) fn try_handle_ime_event(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
    event: &kpui::platform::PlatformEvent,
) -> Option<bool> {
    match event {
        kpui::platform::PlatformEvent::ImeComposition { composition, .. } => {
            apply_ime_text(state, pointer, composition);
            Some(true)
        }
        kpui::platform::PlatformEvent::ImeCompositionUpdate { state: comp, .. } => {
            apply_ime_update(state, pointer, comp);
            Some(true)
        }
        _ => None,
    }
}

/// Returns whether active IME composition must absorb a key press before app shortcuts run.
///
/// Blocks `Escape`, `Ctrl+Z`, `Ctrl+Y`, `Ctrl+S`, `Backspace`, `Enter`, and arrow navigation
/// from hijacking active inline composition.
pub(crate) fn ime_should_consume_key(
    state: &WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    if !state.ime_composing {
        return false;
    }
    if modifiers & MOD_CONTROL != 0 {
        return matches!(virtual_key, VK_Z | VK_Y | VK_S);
    }
    matches!(
        virtual_key,
        VK_ESCAPE | VK_BACK | VK_RETURN | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN
    )
}

/// Splits an `ImeComposition` into styled UTF-8 clause spans for inline preedit rendering.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Consumed by editor inline preedit rendering after WP-C3 merge.")
)]
pub(crate) fn ime_preedit_spans(composition: &ImeComposition) -> Vec<ImePreeditSpan> {
    if composition.text.is_empty() {
        return Vec::new();
    }
    let text = &composition.text;
    let len = text.len();
    if composition.clauses.is_empty() {
        let range = clamp_range(text, composition.caret_range_utf8.start, composition.caret_range_utf8.end);
        if range.0 < range.1 {
            let mut spans = Vec::with_capacity(3);
            push_slice(&mut spans, text, 0, range.0, ImeClauseKind::Input);
            push_slice(&mut spans, text, range.0, range.1, ImeClauseKind::Target);
            push_slice(&mut spans, text, range.1, len, ImeClauseKind::Input);
            return spans;
        }
        return vec![ImePreeditSpan {
            text: text.clone(),
            kind: ImeClauseKind::Input,
        }];
    }
    let mut spans = Vec::with_capacity(composition.clauses.len());
    let mut cursor = 0usize;
    for (range, attr) in &composition.clauses {
        let (start, end) = clamp_range(text, range.start, range.end);
        if start > cursor {
            push_slice(&mut spans, text, cursor, start, ImeClauseKind::Input);
        }
        let kind = match *attr {
            ImeComposition::ATTR_TARGET_CONVERTED | ImeComposition::ATTR_TARGET_NOTCONVERTED => {
                ImeClauseKind::Target
            }
            ImeComposition::ATTR_CONVERTED | ImeComposition::ATTR_FIXEDCONVERTED => {
                ImeClauseKind::Converted
            }
            ImeComposition::ATTR_INPUT_ERROR => ImeClauseKind::Error,
            _ => ImeClauseKind::Input,
        };
        push_slice(&mut spans, text, start, end, kind);
        cursor = cursor.max(end);
    }
    if cursor < len {
        push_slice(&mut spans, text, cursor, len, ImeClauseKind::Input);
    }
    spans
}

/// Pushes a non-empty valid UTF-8 subslice into `out`.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Helper for ime_preedit_spans.")
)]
fn push_slice(
    out: &mut Vec<ImePreeditSpan>,
    text: &str,
    start: usize,
    end: usize,
    kind: ImeClauseKind,
) {
    if start < end
        && let Some(slice) = text.get(start..end)
    {
        out.push(ImePreeditSpan {
            text: slice.to_owned(),
            kind,
        });
    }
}

/// Clamps both range bounds down to valid UTF-8 character boundaries in order.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Helper for ime_preedit_spans.")
)]
fn clamp_range(text: &str, start: usize, end: usize) -> (usize, usize) {
    let mut s = start.min(text.len());
    while s > 0 && !text.is_char_boundary(s) {
        s -= 1;
    }
    let mut e = end.min(text.len()).max(s);
    while e > s && !text.is_char_boundary(e) {
        e -= 1;
    }
    (s, e)
}
