// @author kongweiguang

//! Viewport-independent editor document, anchor, grapheme geometry, and visual projection.

mod anchor;
mod document;
mod geometry;
mod row_keys;
mod rows;

pub use anchor::{
    AnchorAffinity, AnchorEdit, SelectionAnchor, ViewAnchor, remap_line_number, remap_offset,
};
pub use document::{EditorDocument, EditorTextSource, LineWindow, ViewError};
pub use geometry::{byte_at_display_column, display_column_at_byte, snap_grapheme_boundary};
pub use rows::{
    VisualPosition, VisualProjection, VisualRowSource, WrapMode, WrappedLineBreaks, word_wrap,
};
