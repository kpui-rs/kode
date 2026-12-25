// @author kongweiguang

//! Explicit component state checkpoints and rebuildable virtual editor indices.

mod revision;
pub(super) use revision::sync_ime_context;

use super::{EditorDocument, EditorProps, VisualProjection, WrapMode, geometry};
use crate::{FoldingMap, MAX_LINE_SLICE_BYTES};
use kode_buffer::{ByteOffset, CursorSelection, DocumentRevision};
use kpui::kernel::StoreState;
use kpui::layout::{RowSource, VirtualIndex};
use kpui::text::session::{ImeSessionId, Selection, TextSession};
use kpui::types::{DocPx, ImeComposition, Point, Px, Rect, Revision};

/// Checkpointed user-visible and IME state for deterministic rollback and reconstruction.
#[derive(Clone, Debug)]
pub struct EditorCheckpoint {
    projection: VisualProjection,
    wrap_mode: WrapMode,
    scroll_top: DocPx,
    horizontal_scroll_px: DocPx,
    selections: Vec<CursorSelection>,
    caret: ByteOffset,
    text_session: TextSession,
    ime_context_base: ByteOffset,
    ime_preedit: Option<ImeComposition>,
    pending_ime_edit: Option<CommittedImeEdit>,
    last_ime_accepted: bool,
    document_revision: DocumentRevision,
    line_height_px: f32,
}

/// Committed IME edit awaiting the document owner to apply it as an `EditTransaction`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommittedImeEdit {
    start: ByteOffset,
    end: ByteOffset,
    text: String,
    base_revision: DocumentRevision,
}

impl CommittedImeEdit {
    /// Creates a document-revision-bound replacement for the owning component driver.
    pub(crate) fn new(
        start: ByteOffset,
        end: ByteOffset,
        text: String,
        base_revision: DocumentRevision,
    ) -> Self {
        Self {
            start,
            end,
            text,
            base_revision,
        }
    }

    /// Returns the replaced document start byte.
    #[must_use]
    pub const fn start(&self) -> ByteOffset {
        self.start
    }

    /// Returns the replaced document end byte.
    #[must_use]
    pub const fn end(&self) -> ByteOffset {
        self.end
    }

    /// Returns committed UTF-8 composition text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the document revision on which the IME edit was based.
    #[must_use]
    pub const fn base_revision(&self) -> DocumentRevision {
        self.base_revision
    }
}

/// Editor-local selection, fold, viewport, and composition state.
#[derive(Debug)]
pub struct EditorState {
    pub(super) projection: VisualProjection,
    pub(super) index: Option<VirtualIndex>,
    pub(super) wrap_mode: WrapMode,
    pub(super) scroll_top: DocPx,
    pub(super) horizontal_scroll_px: DocPx,
    pub(super) selections: Vec<CursorSelection>,
    pub(super) caret: ByteOffset,
    pub(super) text_session: TextSession,
    pub(super) ime_context_base: ByteOffset,
    pub(super) ime_preedit: Option<ImeComposition>,
    pub(super) pending_ime_edit: Option<CommittedImeEdit>,
    pub(super) last_ime_accepted: bool,
    pub(super) document_revision: DocumentRevision,
    pub(super) line_height_px: f32,
}

impl EditorState {
    /// Builds compact fold state and a virtual row index without scanning off-screen text.
    pub(super) fn from_props(props: &EditorProps) -> Self {
        let folding = FoldingMap::new(props.document.line_count());
        let projection = projection_with_wrap(&props.document, folding, props.wrap_mode);
        let index = make_index(&projection, props);
        let context = props
            .document
            .read_line_window(0, 0, MAX_LINE_SLICE_BYTES)
            .map(|window| (window.base(), window.text().to_owned()))
            .unwrap_or((ByteOffset::ZERO, String::new()));
        let mut text_session = TextSession::new(context.1);
        let _ = text_session.set_selection(Selection::new(0, 0));
        Self {
            projection,
            index,
            wrap_mode: props.wrap_mode,
            scroll_top: props.scroll_top,
            horizontal_scroll_px: DocPx(0.0),
            selections: vec![CursorSelection::caret(ByteOffset::ZERO)],
            caret: ByteOffset::ZERO,
            text_session,
            ime_context_base: context.0,
            ime_preedit: None,
            pending_ime_edit: None,
            last_ime_accepted: true,
            document_revision: props.document.revision(),
            line_height_px: props.line_height_px,
        }
    }

    /// Returns the current document revision represented by the local state.
    #[must_use]
    pub const fn document_revision(&self) -> DocumentRevision {
        self.document_revision
    }

    /// Returns the current vertical document coordinate.
    #[must_use]
    pub const fn scroll_top(&self) -> DocPx {
        self.scroll_top
    }

    /// Returns the current horizontal logical-pixel scroll coordinate.
    #[must_use]
    pub const fn horizontal_scroll_px(&self) -> DocPx {
        self.horizontal_scroll_px
    }

    /// Returns the framework virtual index when its source row count was accepted.
    #[must_use]
    pub const fn virtual_index(&self) -> Option<&VirtualIndex> {
        self.index.as_ref()
    }

    /// Returns the fold and soft-wrap projection.
    #[must_use]
    pub const fn projection(&self) -> &VisualProjection {
        &self.projection
    }

    /// Returns the active IME session state for lifecycle and integration assertions.
    #[must_use]
    pub const fn text_session(&self) -> &TextSession {
        &self.text_session
    }

    /// Returns the transient inline IME preedit isolated from buffer revisions and Undo.
    #[must_use]
    pub const fn ime_preedit(&self) -> Option<&ImeComposition> {
        self.ime_preedit.as_ref()
    }

    /// Sets or clears transient inline IME preedit without modifying document bytes.
    pub fn set_ime_preedit(&mut self, preedit: Option<ImeComposition>) {
        self.ime_preedit = preedit.filter(|p| !p.is_empty());
    }

    /// Returns the current nonzero IME session identity.
    #[must_use]
    pub const fn ime_session_id(&self) -> ImeSessionId {
        self.text_session.session_id()
    }

    /// Returns whether the last IME message passed both session and document revision checks.
    #[must_use]
    pub const fn last_ime_accepted(&self) -> bool {
        self.last_ime_accepted
    }

    /// Returns the pending committed IME replacement, if the document owner has not consumed it.
    #[must_use]
    pub const fn pending_ime_edit(&self) -> Option<&CommittedImeEdit> {
        self.pending_ime_edit.as_ref()
    }

    /// Transfers the pending IME edit to the document owner for `EditTransaction` application.
    pub fn take_pending_ime_edit(&mut self) -> Option<CommittedImeEdit> {
        self.pending_ime_edit.take()
    }

    /// Returns all active 64-bit document selections.
    #[must_use]
    pub fn selections(&self) -> &[CursorSelection] {
        &self.selections
    }

    /// Returns the current primary caret rectangle for IME and completion popup anchoring.
    #[must_use]
    pub fn completion_anchor_rect(&self, props: &EditorProps) -> Rect<Px> {
        geometry::caret_rect(self, props)
    }

    /// Calculates visible connected selection rectangles for the current document and viewport.
    #[must_use]
    pub fn selection_rectangles(&self, props: &EditorProps) -> Vec<Rect<Px>> {
        geometry::selection_rectangles(self, props)
    }

    /// Creates a platform-neutral IME target snapshot from synchronous local caret geometry.
    #[must_use]
    pub fn ime_target_snapshot(
        &self,
        props: &EditorProps,
        world_offset: Point<Px>,
    ) -> kpui::types::ImeTargetSnapshot {
        let caret = geometry::caret_rect(self, props);
        self.text_session
            .ime_target_snapshot(caret, caret, world_offset)
    }

    /// Rebuilds the `VirtualIndex` after fold or wrap projection changes.
    pub(super) fn rebuild_index(&mut self, props: &EditorProps) {
        self.index = make_index(&self.projection, props);
    }
}

impl StoreState for EditorState {
    type Checkpoint = EditorCheckpoint;

    /// Captures durable editor state while omitting rebuildable index allocations.
    fn checkpoint(&self) -> Self::Checkpoint {
        EditorCheckpoint {
            projection: self.projection.clone(),
            wrap_mode: self.wrap_mode,
            scroll_top: self.scroll_top,
            horizontal_scroll_px: self.horizontal_scroll_px,
            selections: self.selections.clone(),
            caret: self.caret,
            text_session: self.text_session.clone(),
            ime_context_base: self.ime_context_base,
            ime_preedit: self.ime_preedit.clone(),
            pending_ime_edit: self.pending_ime_edit.clone(),
            last_ime_accepted: self.last_ime_accepted,
            document_revision: self.document_revision,
            line_height_px: self.line_height_px,
        }
    }

    /// Restores the checkpoint and reconstructs the derived virtual index.
    fn rollback(&mut self, checkpoint: Self::Checkpoint) {
        *self = Self::reconstruct(&checkpoint);
    }

    /// Reconstructs a separate state value with an independently allocated virtual index.
    fn reconstruct(checkpoint: &Self::Checkpoint) -> Self {
        let index = VirtualIndex::with_revision(
            checkpoint.projection.row_count(),
            DocPx(f64::from(checkpoint.line_height_px)),
            Revision(checkpoint.document_revision.raw()),
        )
        .ok();
        Self {
            projection: checkpoint.projection.clone(),
            index,
            wrap_mode: checkpoint.wrap_mode,
            scroll_top: checkpoint.scroll_top,
            horizontal_scroll_px: checkpoint.horizontal_scroll_px,
            selections: checkpoint.selections.clone(),
            caret: checkpoint.caret,
            text_session: checkpoint.text_session.clone(),
            ime_context_base: checkpoint.ime_context_base,
            ime_preedit: checkpoint.ime_preedit.clone(),
            pending_ime_edit: checkpoint.pending_ime_edit.clone(),
            last_ime_accepted: checkpoint.last_ime_accepted,
            document_revision: checkpoint.document_revision,
            line_height_px: checkpoint.line_height_px,
        }
    }
}

/// Builds a framework B+Tree index from the projected `RowSource` contract.
fn make_index(projection: &VisualProjection, props: &EditorProps) -> Option<VirtualIndex> {
    let rows = projection.row_source_for_document(
        &props.document,
        Revision(props.document.revision().raw()),
        DocPx(f64::from(props.line_height_px)),
    );
    VirtualIndex::with_revision(rows.row_count(), rows.estimated_height(), rows.revision()).ok()
}

/// Builds the selected wrap projection, falling back to nowrap if a source cannot be read.
pub(super) fn projection_with_wrap(
    document: &EditorDocument,
    folding: FoldingMap,
    mode: WrapMode,
) -> VisualProjection {
    match mode {
        WrapMode::HardNoWrap => VisualProjection::hard(folding),
        WrapMode::SoftWrap {
            viewport_width_px,
            column_width_px,
        } => VisualProjection::soft(
            document,
            folding.clone(),
            viewport_width_px,
            column_width_px,
        )
        .unwrap_or_else(|_| VisualProjection::hard(folding)),
    }
}

/// Keeps the IME line-local selection ordered while preserving both byte endpoints.
pub(super) fn session_selection(start: usize, end: usize) -> Selection {
    Selection::new(start.min(end), start.max(end))
}
