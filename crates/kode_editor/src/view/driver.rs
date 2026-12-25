// @author kongweiguang

//! Full `ComponentDriver` lifecycle, reducer messages, IME transaction checks, and scene caret paint.

use super::state::{projection_with_wrap, sync_ime_context};
use super::{CommittedImeEdit, EditorProps, EditorState};
use kode_buffer::{ByteOffset, CursorSelection, DocumentRevision};
use kpui::kernel::{
    ComponentDriver, ComponentError, ComponentPaintCtx, ImeCursorArea, ImeQueryCtx, MountCtx,
    PropsChangeOutcome, ReadCtx, SlotWriter, Tx, UnmountCtx,
};
use kpui::text::session::{ImeCancelPolicy, ImeSessionId};
use kpui::types::{Color, Revision, TopicId};

const TOPIC_EDITOR: TopicId = TopicId(0x4b45);

/// Local reducer messages accepted by the stateless editor driver.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum EditorMsg {
    /// Moves the primary caret to a checked 64-bit document byte offset.
    SetCaret(ByteOffset),
    /// Replaces all directed selections after document bounds and UTF-8 validation.
    SetSelections(Vec<CursorSelection>),
    /// Changes the document scroll coordinate.
    ScrollTo(kpui::types::DocPx),
    /// Changes the horizontal text scroll coordinate in hard-nowrap mode.
    ScrollHorizontallyTo(kpui::types::DocPx),
    /// Places the caret at the shaped display cell under one component-local point.
    HitTestCaret { x_px: f32, y_px: f32 },
    /// Rebuilds the visual index for a new wrap policy.
    SetWrapMode(super::WrapMode),
    /// Expands or collapses a fold at a physical line.
    SetFold { start_line: u64, collapsed: bool },
    /// Begins composition after checking the host's document revision.
    ImeBegin {
        /// Session identity supplied by the platform.
        session_id: ImeSessionId,
        /// Document revision observed by the platform when composition began.
        document_revision: DocumentRevision,
    },
    /// Updates provisional composition after session and document revision checks.
    ImePreedit {
        /// Session identity supplied by the platform.
        session_id: ImeSessionId,
        /// Document revision observed by the platform.
        document_revision: DocumentRevision,
        /// Text-session revision captured at composition start.
        base_session_revision: Revision,
        /// Current Chinese or other IME preedit text.
        text: String,
        /// Optional cursor offset in UTF-16 code units.
        cursor_utf16: Option<usize>,
    },
    /// Commits composition and exposes one revision-bound replacement to the document owner.
    ImeCommit {
        /// Session identity supplied by the platform.
        session_id: ImeSessionId,
        /// Document revision observed by the platform.
        document_revision: DocumentRevision,
        /// Final committed UTF-8 text.
        text: String,
    },
    /// Cancels provisional text and restores the text session's saved selection.
    ImeCancel {
        /// Session identity supplied by the platform.
        session_id: ImeSessionId,
        /// Document revision observed by the platform.
        document_revision: DocumentRevision,
    },
    /// Applies the configured policy and advances the session on focus loss.
    FocusLost(ImeCancelPolicy),
    /// Updates transient inline IME preedit without touching document bytes or Undo.
    SetImePreedit(Option<kpui::types::ImeComposition>),
}

/// `ComponentDriver` implementation for virtualized source editing.
#[derive(Clone, Copy, Debug, Default)]
pub struct EditorDriver;

impl ComponentDriver for EditorDriver {
    type Props = EditorProps;
    type State = EditorState;
    type Msg = EditorMsg;

    /// Creates compact fold state, one virtual B+Tree, and only a small local IME context.
    fn mount(props: &Self::Props, _cx: &mut MountCtx) -> Result<Self::State, ComponentError> {
        let mut state = EditorState::from_props(props);
        sync_ime_context(&mut state, props);
        Ok(state)
    }

    /// Rebuilds document-derived rows only when the source revision or wrap configuration changes.
    fn on_props_changed(
        state: &mut Self::State,
        old_props: &Self::Props,
        new_props: &Self::Props,
        _tx: &mut Tx,
    ) -> Result<PropsChangeOutcome, ComponentError> {
        if state.document_revision() != new_props.document.revision()
            || old_props.wrap_mode != new_props.wrap_mode
            || old_props.line_height_px != new_props.line_height_px
        {
            state.update_for_props(old_props, new_props);
            sync_ime_context(state, new_props);
        } else if old_props.scroll_top != new_props.scroll_top {
            state.scroll_top = new_props.scroll_top;
            state.measure_visible_projection(new_props);
        }
        Ok(PropsChangeOutcome::ReEmit)
    }

    /// Applies one local reducer message and declares the editor topic changed after mutation.
    fn update(
        state: &mut Self::State,
        props: &Self::Props,
        msg: Self::Msg,
        tx: &mut Tx,
    ) -> Result<(), ComponentError> {
        reduce_editor_message(state, props, msg);
        tx.changed(TOPIC_EDITOR);
        Ok(())
    }

    /// Emits only visible projected rows and their gutter and text spans.
    fn emit(state: &Self::State, props: &Self::Props, cx: &ReadCtx, ui: &mut SlotWriter) {
        super::emit::emit_view(state, props, cx, ui);
    }

    /// Adds connected selection rectangles and one high-contrast caret to the retained scene.
    fn paint_scene(state: &Self::State, props: &Self::Props, cx: &mut ComponentPaintCtx) {
        let selection = Color::from_rgba8_unpremultiplied(42, 111, 210, 88);
        let caret = Color::from_rgba8_unpremultiplied(245, 245, 245, 255);
        for rect in state.selection_rectangles(props) {
            let _ = cx.push_colored_rect(rect, selection);
        }
        let _ = cx.push_colored_rect(state.completion_anchor_rect(props), caret);
    }

    /// Answers platform IME queries synchronously from current local geometry.
    fn ime_cursor_area(
        state: &Self::State,
        props: &Self::Props,
        cx: &ImeQueryCtx,
    ) -> Option<ImeCursorArea> {
        Some(ImeCursorArea::new(
            state.completion_anchor_rect(props),
            cx.revision(),
        ))
    }

    /// Drops local state; the document owner retains text and persistence resources.
    fn unmount(_state: Self::State, _cx: &mut UnmountCtx) {}
}

/// Reduces input messages while keeping the lifecycle hook below the lint line budget.
fn reduce_editor_message(state: &mut EditorState, props: &EditorProps, msg: EditorMsg) {
    match msg {
        EditorMsg::SetCaret(offset) => set_caret(state, props, offset),
        EditorMsg::SetSelections(selections) => set_selections(state, props, selections),
        EditorMsg::ScrollTo(offset) => {
            if offset.0.is_finite() && offset.0 >= 0.0 {
                state.scroll_top = offset;
                state.measure_visible_projection(props);
            }
        }
        EditorMsg::ScrollHorizontallyTo(offset) => {
            if offset.0.is_finite() && offset.0 >= 0.0 {
                state.horizontal_scroll_px = offset;
            }
        }
        EditorMsg::HitTestCaret { x_px, y_px } => {
            if let Some(offset) = super::geometry::hit_test_offset(state, props, x_px, y_px) {
                set_caret(state, props, offset);
            }
        }
        EditorMsg::SetWrapMode(mode) => set_wrap_mode(state, props, mode),
        EditorMsg::SetFold {
            start_line,
            collapsed,
        } => set_fold(state, props, start_line, collapsed),
        EditorMsg::ImeBegin {
            session_id,
            document_revision,
        } => {
            state.last_ime_accepted = document_revision == props.document.revision()
                && state.text_session.begin_composition(session_id).is_ok();
        }
        EditorMsg::ImePreedit {
            session_id,
            document_revision,
            base_session_revision,
            text,
            cursor_utf16,
        } => apply_ime_preedit(
            state,
            props,
            session_id,
            document_revision,
            base_session_revision,
            &text,
            cursor_utf16,
        ),
        EditorMsg::ImeCommit {
            session_id,
            document_revision,
            text,
        } => {
            state.last_ime_accepted =
                commit_ime(state, props, session_id, document_revision, &text);
        }
        EditorMsg::ImeCancel {
            session_id,
            document_revision,
        } => {
            state.last_ime_accepted = document_revision == props.document.revision()
                && state.text_session.cancel_composition(session_id).is_ok();
            if state.last_ime_accepted {
                sync_ime_context(state, props);
            }
        }
        EditorMsg::FocusLost(policy) => {
            state.text_session.on_focus_lost(policy);
            state.ime_preedit = None;
            state.last_ime_accepted = true;
        }
        EditorMsg::SetImePreedit(preedit) => {
            state.set_ime_preedit(preedit);
            state.last_ime_accepted = true;
        }
    }
}

/// Moves the caret only when the byte offset is in range and on a UTF-8 boundary.
fn set_caret(state: &mut EditorState, props: &EditorProps, offset: ByteOffset) {
    if offset.0 <= props.document.byte_len()
        && let Some(snapped) =
            super::geometry::snap_grapheme_boundary(&props.document, offset, false)
    {
        state.caret = snapped;
        state.selections.clear();
        state.selections.push(CursorSelection::caret(snapped));
        sync_ime_context(state, props);
    }
}

/// Replaces selections only after validating every endpoint against the current source.
fn set_selections(state: &mut EditorState, props: &EditorProps, selections: Vec<CursorSelection>) {
    let in_bounds = |selection: &CursorSelection| {
        selection.anchor().0 <= props.document.byte_len()
            && selection.head().0 <= props.document.byte_len()
    };
    if selections.iter().all(in_bounds) {
        state.selections = selections
            .into_iter()
            .map(|selection| {
                let anchor = super::geometry::snap_grapheme_boundary(
                    &props.document,
                    selection.anchor(),
                    false,
                )
                .unwrap_or(selection.anchor());
                let head = super::geometry::snap_grapheme_boundary(
                    &props.document,
                    selection.head(),
                    true,
                )
                .unwrap_or(selection.head());
                CursorSelection::new(anchor, head)
            })
            .collect();
        if let Some(primary) = state.selections.last() {
            state.caret = primary.head();
            sync_ime_context(state, props);
        }
    }
}

/// Changes one fold and rebuilds the projected virtual index when the region exists.
fn set_fold(state: &mut EditorState, props: &EditorProps, start_line: u64, collapsed: bool) {
    let mut folding = state.projection.folding().clone();
    let changed = if collapsed {
        folding.fold(start_line)
    } else {
        folding.unfold(start_line)
    };
    if changed {
        let previous = state.projection.clone();
        let mut projection = projection_with_wrap(&props.document, folding, state.wrap_mode);
        projection.adopt_row_keys(&previous);
        state.projection = projection;
        state.measure_visible_projection(props);
        state.rebuild_index(props);
    }
}

/// Applies provisional text only when both document and text-session revisions remain current.
fn apply_ime_preedit(
    state: &mut EditorState,
    props: &EditorProps,
    session_id: ImeSessionId,
    document_revision: DocumentRevision,
    base_session_revision: Revision,
    text: &str,
    cursor_utf16: Option<usize>,
) {
    state.last_ime_accepted = document_revision == props.document.revision()
        && state
            .text_session
            .update_composition(session_id, Some(base_session_revision), text, cursor_utf16)
            .is_ok();
}

/// Builds the requested wrap projection and atomically replaces the virtual index on success.
fn set_wrap_mode(state: &mut EditorState, props: &EditorProps, mode: super::WrapMode) {
    let previous = state.projection.clone();
    let mut projection =
        projection_with_wrap(&props.document, state.projection.folding().clone(), mode);
    projection.adopt_row_keys(&previous);
    state.projection = projection;
    state.wrap_mode = mode;
    state.measure_visible_projection(props);
    state.rebuild_index(props);
}

/// Captures one committed composition as a `kode_buffer`-ready byte replacement.
fn commit_ime(
    state: &mut EditorState,
    props: &EditorProps,
    session_id: ImeSessionId,
    document_revision: DocumentRevision,
    text: &str,
) -> bool {
    if document_revision != props.document.revision() {
        return false;
    }
    let Some(preedit) = state.text_session.preedit() else {
        return false;
    };
    let span = preedit.preedit_span();
    let start = span.start;
    let end = start.saturating_add(preedit.replaced_text().len());
    let Some(document_start) = state.ime_context_base.checked_add(start as u64) else {
        return false;
    };
    let Some(document_end) = state.ime_context_base.checked_add(end as u64) else {
        return false;
    };
    if state
        .text_session
        .commit_composition(session_id, text)
        .is_err()
    {
        return false;
    }
    state.pending_ime_edit = Some(CommittedImeEdit::new(
        document_start,
        document_end,
        text.to_owned(),
        document_revision,
    ));
    state.caret = document_start
        .checked_add(text.len() as u64)
        .unwrap_or(document_start);
    state.selections = vec![CursorSelection::caret(state.caret)];
    true
}
