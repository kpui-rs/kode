// @author kongweiguang

//! Viewport-only editor rendering, document props, state rollback, and platform IME integration.

mod anchor;
mod document;
mod driver;
mod emit;
mod geometry;
mod props;
mod row_keys;
mod rows;
mod state;

pub use anchor::{
    AnchorAffinity, AnchorEdit, SelectionAnchor, ViewAnchor, remap_line_number, remap_offset,
};
pub use document::{EditorDocument, EditorTextSource, LineWindow, ViewError};
pub use driver::{EditorDriver, EditorMsg};
pub use kpui::text::session::{
    ImeCancelPolicy as EditorImeCancelPolicy, ImeSessionId as EditorImeSessionId,
};
pub use props::{EditorProps, GitChangeKind, GitLineChange, WrapMode};
pub use rows::{VisualPosition, VisualProjection, VisualRowSource};
pub use state::{CommittedImeEdit, EditorCheckpoint, EditorState};
