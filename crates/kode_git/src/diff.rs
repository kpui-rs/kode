// @author kongweiguang

//! Diff computation, hunk transactions, and synchronized pane row sources.

mod algorithm;
mod apply;
mod build;
pub mod line_patch;
mod model;
mod side_by_side;

#[cfg(test)]
mod tests;

pub(crate) use apply::{apply_stage_hunk_exact, apply_unstage_hunk_exact};
pub use apply::{revert_hunk, stage_hunk};
pub use line_patch::{
    BuiltLinePatch, PatchDirection, PatchEol, PatchLineKind, SelectableDiffLine, build_line_patch,
    collect_selectable_lines, detect_eol,
};
pub use model::{
    DiffHunk, DiffLine, DiffRow, DiffSide, DiffSnapshot, DiffSummary, DiffSummaryReason,
    IntralineChange,
};
pub use side_by_side::{AlignedDiffRow, SideBySideRowSource, SideBySideView};
