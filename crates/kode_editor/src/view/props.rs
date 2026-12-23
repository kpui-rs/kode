// @author kongweiguang

//! Private-field configuration, wrapping choices, and Git gutter values.

use super::EditorDocument;
use crate::HighlightCache;
use kode_buffer::ByteOffset;
use kpui::types::DocPx;
use std::sync::Arc;

/// Editor line wrapping policy.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WrapMode {
    /// Preserve physical lines even when they exceed the viewport width.
    #[default]
    HardNoWrap,
    /// Wrap by the viewport width and the configured average glyph advance.
    SoftWrap {
        /// Logical viewport width.
        viewport_width_px: f32,
        /// Average logical width of one text column.
        column_width_px: f32,
    },
}

impl WrapMode {
    /// Returns validated wrap cells and the configured average advance for shaped line geometry.
    pub(super) fn columns_and_width(self) -> Option<(u32, f32)> {
        match self {
            Self::HardNoWrap => None,
            Self::SoftWrap {
                column_width_px, ..
            } => Some((self.columns().unwrap_or(1), column_width_px.max(1.0))),
        }
    }

    /// Returns the effective byte-column width for soft wrap, or `None` for hard nowrap.
    #[must_use]
    pub fn columns(self) -> Option<u32> {
        match self {
            Self::HardNoWrap => None,
            Self::SoftWrap {
                viewport_width_px,
                column_width_px,
            } if viewport_width_px.is_finite()
                && column_width_px.is_finite()
                && column_width_px > 0.0 =>
            {
                Some(
                    (viewport_width_px / column_width_px)
                        .floor()
                        .clamp(1.0, u32::MAX as f32) as u32,
                )
            }
            Self::SoftWrap { .. } => Some(1),
        }
    }
}

/// Git working-tree status shown beside a physical source line.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitChangeKind {
    /// A line exists only in the working tree.
    Added,
    /// A line differs from the index or base revision.
    Modified,
    /// A deleted line is represented by a gutter marker on its following line.
    Deleted,
}

/// One line-numbered Git gutter marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitLineChange {
    line: u64,
    kind: GitChangeKind,
}

impl GitLineChange {
    /// Creates a marker for a zero-based physical line.
    #[must_use]
    pub const fn new(line: u64, kind: GitChangeKind) -> Self {
        Self { line, kind }
    }

    /// Returns the marked physical line.
    #[must_use]
    pub const fn line(self) -> u64 {
        self.line
    }

    /// Returns the gutter marker kind.
    #[must_use]
    pub const fn kind(self) -> GitChangeKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DocumentEdit {
    pub(super) old_line_start: u64,
    pub(super) old_line_end: u64,
    pub(super) inserted_lines: u64,
    pub(super) byte_start: ByteOffset,
    pub(super) byte_end: ByteOffset,
    pub(super) inserted_bytes: u64,
}

/// Evolving editor configuration consumed by the component driver.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct EditorProps {
    pub(super) document: EditorDocument,
    pub(super) viewport_width_px: f32,
    pub(super) viewport_height_px: f32,
    pub(super) scroll_top: DocPx,
    pub(super) line_height_px: f32,
    pub(super) column_width_px: f32,
    pub(super) gutter_width_px: f32,
    pub(super) overscan_rows: u32,
    pub(super) wrap_mode: WrapMode,
    pub(super) git_changes: Vec<GitLineChange>,
    pub(super) highlights: Option<Arc<HighlightCache>>,
    pub(super) document_edit: Option<DocumentEdit>,
}

impl PartialEq for EditorProps {
    /// Compares logical inputs and source identity, excluding mutable source contents outside its revision.
    fn eq(&self, other: &Self) -> bool {
        let same_highlights = match (&self.highlights, &other.highlights) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            _ => false,
        };
        Arc::ptr_eq(&self.document.source, &other.document.source)
            && self.document.file_name() == other.document.file_name()
            && self.document.revision() == other.document.revision()
            && self.viewport_width_px == other.viewport_width_px
            && self.viewport_height_px == other.viewport_height_px
            && self.scroll_top == other.scroll_top
            && self.line_height_px == other.line_height_px
            && self.column_width_px == other.column_width_px
            && self.gutter_width_px == other.gutter_width_px
            && self.overscan_rows == other.overscan_rows
            && self.wrap_mode == other.wrap_mode
            && self.git_changes == other.git_changes
            && same_highlights
            && self.document_edit == other.document_edit
    }
}

impl EditorProps {
    /// Creates a viewport with conservative monospace metrics and hard nowrap enabled.
    #[must_use]
    pub fn new(document: EditorDocument) -> Self {
        Self {
            document,
            viewport_width_px: 1200.0,
            viewport_height_px: 800.0,
            scroll_top: DocPx(0.0),
            line_height_px: 20.0,
            column_width_px: 8.0,
            gutter_width_px: 64.0,
            overscan_rows: 8,
            wrap_mode: WrapMode::HardNoWrap,
            git_changes: Vec::new(),
            highlights: None,
            document_edit: None,
        }
    }

    /// Sets finite positive logical viewport dimensions.
    #[must_use]
    pub fn with_viewport(mut self, width_px: f32, height_px: f32) -> Self {
        if width_px.is_finite() && width_px > 0.0 {
            self.viewport_width_px = width_px;
        }
        if height_px.is_finite() && height_px > 0.0 {
            self.viewport_height_px = height_px;
        }
        self
    }

    /// Sets a finite non-negative vertical document coordinate.
    #[must_use]
    pub fn with_scroll_top(mut self, scroll_top: DocPx) -> Self {
        if scroll_top.0.is_finite() && scroll_top.0 >= 0.0 {
            self.scroll_top = scroll_top;
        }
        self
    }

    /// Sets finite positive text metrics and a finite non-negative gutter width.
    #[must_use]
    pub fn with_metrics(
        mut self,
        line_height_px: f32,
        column_width_px: f32,
        gutter_width_px: f32,
    ) -> Self {
        if line_height_px.is_finite() && line_height_px > 0.0 {
            self.line_height_px = line_height_px;
        }
        if column_width_px.is_finite() && column_width_px > 0.0 {
            self.column_width_px = column_width_px;
        }
        if gutter_width_px.is_finite() && gutter_width_px >= 0.0 {
            self.gutter_width_px = gutter_width_px;
        }
        self
    }

    /// Selects hard nowrap or viewport-width soft wrap.
    #[must_use]
    pub const fn with_wrap_mode(mut self, wrap_mode: WrapMode) -> Self {
        self.wrap_mode = wrap_mode;
        self
    }

    /// Sets the number of visual rows rendered beyond each viewport edge.
    #[must_use]
    pub const fn with_overscan_rows(mut self, overscan_rows: u32) -> Self {
        self.overscan_rows = overscan_rows;
        self
    }

    /// Attaches line and byte splice metadata for one document revision transition.
    #[must_use]
    pub fn with_document_edit(
        mut self,
        old_line_start: u64,
        old_line_end: u64,
        inserted_lines: u64,
        byte_start: ByteOffset,
        byte_end: ByteOffset,
        inserted_bytes: u64,
    ) -> Self {
        self.document_edit = Some(DocumentEdit {
            old_line_start,
            old_line_end,
            inserted_lines,
            byte_start,
            byte_end,
            inserted_bytes,
        });
        self
    }

    /// Attaches sorted line-level Git gutter changes.
    #[must_use]
    pub fn with_git_changes(mut self, mut changes: Vec<GitLineChange>) -> Self {
        changes.sort_by_key(|change| change.line);
        self.git_changes = changes;
        self
    }

    /// Attaches an immutable syntax snapshot used only for visible line fragments.
    #[must_use]
    pub fn with_highlights(mut self, highlights: Arc<HighlightCache>) -> Self {
        self.highlights = Some(highlights);
        self
    }

    /// Returns the read-only editor document.
    #[must_use]
    pub const fn document(&self) -> &EditorDocument {
        &self.document
    }

    /// Returns the configured wrap policy.
    #[must_use]
    pub const fn wrap_mode(&self) -> WrapMode {
        self.wrap_mode
    }
}
