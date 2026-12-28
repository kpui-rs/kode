// @author kongweiguang
#![deny(unsafe_code)]

//! Structured inline IME preedit routing, clause classification, and Undo-isolation guards.
//!
//! # Input-surface audit (E3)
//!
//! Every surface that can receive Microsoft Pinyin composition is routed through one of two
//! funnels so target-scoped sessions and caret placement stay consistent:
//!
//! | Surface            | Routing entry                          | Commit destination        |
//! |--------------------|----------------------------------------|---------------------------|
//! | Editor             | `resolve_input_target` -> `TextSink`   | active buffer (atomic)    |
//! | Find-in-file       | `ActiveInput::EditorFind`              | find/replace query field  |
//! | Global search dock | `ActiveInput::Search`                  | `search_query`            |
//! | Quick open         | `TopmostOverlay` -> quick open text    | overlay query buffer      |
//! | Rename prompt      | explorer rename prompt text            | rename prompt buffer      |
//! | New file / folder  | `new_entry_prompt` text                | prompt input buffer       |
//! | Commit message     | `ActiveInput::Commit`                  | commit composer           |
//! | Settings search    | settings overlay text                  | settings query filter     |
//! | Terminal           | `ActiveInput::Terminal`                | PTY bytes (preedit local) |
//!
//! Preedit never mutates document text, dirty flags, Undo history, or LSP state on any surface.
//! A composition session records the surface that started it so a target switch can cancel the
//! stale session before its preedit can land in a different surface.

use std::cell::RefCell;
use std::ops::Range;

use kpui::types::ImeComposition;

use super::editor::pointer::PointerSelectionState;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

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

/// Stable identity of the text sink that owns one live IME composition session.
///
/// The `document`/`view` pair distinguishes two editor tabs or split panes so a commit is only
/// ever reconciled against the surface that started the composition. Non-editor sinks keep both
/// `None` so switching editor tabs behind a terminal/find box never drops a valid session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ImeTargetId {
    input: ActiveInput,
    document: Option<u64>,
    view: Option<u64>,
}

/// Snapshot of the surface, buffer revision, and byte range that an IME composition started on.
///
/// `doc_revision` pins the document generation at composition start, and `replace_range` records
/// the pre-edit byte range (empty for a caret, the selection for replacement) so callers can prove
/// the session still belongs to an unmodified snapshot. `last_payload` deduplicates an exact
/// re-delivery of the same structured update for the same target.
#[derive(Clone, Debug)]
struct ImeSession {
    target: ImeTargetId,
    doc_revision: u64,
    replace_range: Range<usize>,
    last_payload: ImeComposition,
}

thread_local! {
    /// Live IME composition metadata held outside `WorkbenchState` so no reducer or emission
    /// path observes it as durable document state.
    static IME_SESSION: RefCell<Option<ImeSession>> = const { RefCell::new(None) };
}

/// Captures the live target identity, buffer revision, replacement range, and anchor byte.
fn capture_target(state: &WorkbenchState) -> (ImeTargetId, u64, Range<usize>, usize) {
    let input = state.shell.active_input;
    let (document, view, revision, offset, selection) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            let doc = c.active_tab().map(|tab| tab.document_id().raw());
            let view = c.active_view_id().map(|view| view.raw());
            let revision = c
                .active_tab()
                .map_or(0, |tab| tab.buffer().revision().raw());
            let view_state = c.active_view_state();
            let offset = view_state.offset as usize;
            let selection = view_state
                .selection_range()
                .map(|(start, end)| start as usize..end as usize);
            (doc, view, revision, offset, selection)
        })
        .unwrap_or((None, None, 0, 0, None));
    // Only the editor binds its composition to a concrete document/view; every other sink keeps a
    // stable `{input, None, None}` identity so background tab changes and editor-revision churn do
    // not disturb it.
    let editor = input == ActiveInput::Editor;
    let target = if editor {
        ImeTargetId {
            input,
            document,
            view,
        }
    } else {
        ImeTargetId {
            input,
            document: None,
            view: None,
        }
    };
    let (revision, replace_range) = if editor {
        (revision, selection.unwrap_or(offset..offset))
    } else {
        (0, 0..0)
    };
    (target, revision, replace_range, offset)
}

/// Synchronizes `WorkbenchState` and `PointerSelectionState` without touching Undo history.
fn apply_ime_payload(
    state: &mut WorkbenchState,
    pointer: Option<&mut PointerSelectionState>,
    payload: Option<ImeComposition>,
) {
    let composing = payload.as_ref().is_some_and(|c| !c.is_empty());
    let (target, revision, replace_range, anchor) = capture_target(state);
    if let Some(comp) = payload.as_ref().filter(|c| !c.is_empty()) {
        // Collapse duplicate preedit delivery for the same session: the platform emits both a plain
        // `ImeComposition` and a structured `ImeCompositionUpdate` for one native update, and an
        // exact re-delivery must not re-arm the session or re-run the glyph work. Comparing the
        // whole payload keeps structured clause styling authoritative over the plain text variant.
        // A target or document-revision change means the composition no longer belongs to the live
        // surface, so it is cancelled before any new preedit is anchored.
        let (duplicated, changed, effective_range) =
            IME_SESSION.with(|slot| match slot.borrow().as_ref() {
                Some(session) => {
                    let duplicated = session.target == target
                        && session.doc_revision == revision
                        && session.last_payload == *comp;
                    let changed = session.target != target || session.doc_revision != revision;
                    let range = if changed {
                        replace_range.clone()
                    } else {
                        session.replace_range.clone()
                    };
                    (duplicated, changed, range)
                }
                None => (false, false, replace_range.clone()),
            });
        if duplicated {
            return;
        }
        if changed {
            super::editor::ime_clipboard_wire::sync_ime_composition(anchor, "", 0..0);
        }
        IME_SESSION.with(|slot| {
            *slot.borrow_mut() = Some(ImeSession {
                target,
                doc_revision: revision,
                replace_range: effective_range,
                last_payload: comp.clone(),
            });
        });
        let s = comp.text[..comp.caret_range_utf8.start.min(comp.text.len())]
            .encode_utf16()
            .count();
        let e = comp.text[..comp.caret_range_utf8.end.min(comp.text.len())]
            .encode_utf16()
            .count();
        super::editor::ime_clipboard_wire::sync_ime_composition(anchor, &comp.text, s..e);
    } else {
        IME_SESSION.with(|slot| {
            *slot.borrow_mut() = None;
        });
        super::editor::ime_clipboard_wire::sync_ime_composition(anchor, "", 0..0);
    }
    state.ime_composing = composing;
    state.ime_composition = payload;
    if let Some(ptr) = pointer {
        super::editor::pointer::handle_ime_composition_change(ptr, composing);
    }
}

/// Cancels a composition whose recorded target no longer matches the live focus.
///
/// Called once per frame while a composition is active so switching tabs, split panes, or input
/// surfaces never leaves a stale preedit dangling over a new surface. Returns `true` when a stale
/// session was cancelled.
pub(crate) fn reconcile_composition_target(state: &mut WorkbenchState) -> bool {
    let active = IME_SESSION.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|session| (session.target, session.doc_revision))
    });
    let Some((active_target, active_revision)) = active else {
        return false;
    };
    let (current, revision, _, _) = capture_target(state);
    if current == active_target && revision == active_revision {
        return false;
    }
    clear_ime_state(state, None);
    true
}

/// Recorded composition session metadata surfaced to integration tests.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionSnapshot {
    pub(crate) input: ActiveInput,
    pub(crate) document: Option<u64>,
    pub(crate) view: Option<u64>,
    pub(crate) revision: u64,
    pub(crate) replace_range: Range<usize>,
}

/// Returns the recorded session metadata for tests.
#[cfg(test)]
#[must_use]
pub(crate) fn session_snapshot(_state: &WorkbenchState) -> Option<SessionSnapshot> {
    IME_SESSION.with(|slot| {
        slot.borrow().as_ref().map(|session| SessionSnapshot {
            input: session.target.input,
            document: session.target.document,
            view: session.target.view,
            revision: session.doc_revision,
            replace_range: session.replace_range.clone(),
        })
    })
}

/// Clears the thread-local session between isolated unit tests.
#[cfg(test)]
pub(crate) fn clear_session_for_test() {
    IME_SESSION.with(|slot| {
        *slot.borrow_mut() = None;
    });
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
pub(crate) fn ime_preedit_spans(composition: &ImeComposition) -> Vec<ImePreeditSpan> {
    if composition.text.is_empty() {
        return Vec::new();
    }
    let text = &composition.text;
    let len = text.len();
    if composition.clauses.is_empty() {
        let range = clamp_range(
            text,
            composition.caret_range_utf8.start,
            composition.caret_range_utf8.end,
        );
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
