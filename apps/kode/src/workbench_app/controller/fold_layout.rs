// @author kongweiguang
#![deny(unsafe_code)]

//! Single-source fold command dispatch and display<->document line mapping.
//!
//! Every fold entry point (mouse chevron, keyboard `Ctrl+-`/`Ctrl+=`, palette fold-all and
//! fold-by-level) routes through [`KodeWorkbench::apply_fold_command`] so they all mutate the
//! same per-view `kode_editor::FoldingMap`. The projection, scrollbar, hit-testing, and caret
//! motion all consume [`KodeWorkbench::display_row_for_line`]/`physical_line_for_display` so a
//! collapsed block can never desynchronise display rows from document lines.

use kode_buffer::ByteOffset;
use kode_editor::folding::FoldLevel;

use super::KodeWorkbench;

/// One folding intent shared by every fold entry point (mouse chevron, keyboard, palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoldCommand {
    /// Toggle the fold anchored at a 0-based document line (mouse chevron / `ToggleEditorFold`).
    Toggle { anchor: u64 },
    /// Collapse every foldable region in the active document.
    FoldAll,
    /// Expand every collapsed region in the active document.
    UnfoldAll,
    /// Collapse every region at nesting depth `>= level` (`1..=7`).
    FoldLevel(u8),
    /// Collapse the innermost region enclosing the caret (`Ctrl+-`).
    FoldCurrent,
    /// Expand the innermost collapsed region enclosing the caret (`Ctrl+=`).
    UnfoldCurrent,
}

impl KodeWorkbench {
    /// Single controller entry point for every fold mutation so mouse, keyboard, palette, and
    /// per-level commands always drive the same per-view `FoldingMap`.
    pub(crate) fn apply_fold_command(&mut self, command: FoldCommand) -> bool {
        if self.active_tab().is_none() {
            return false;
        }
        match command {
            FoldCommand::Toggle { anchor } => {
                let _ = self.editor.folding_mut().toggle(anchor);
                true
            }
            FoldCommand::FoldAll => {
                self.editor.folding_mut().fold_all();
                true
            }
            FoldCommand::UnfoldAll => {
                self.editor.folding_mut().unfold_all();
                true
            }
            FoldCommand::FoldLevel(level) => {
                let Some(fold_level) = FoldLevel::new(level.clamp(FoldLevel::MIN, FoldLevel::MAX))
                else {
                    return false;
                };
                self.editor.folding_mut().fold_level(fold_level);
                true
            }
            FoldCommand::FoldCurrent => self.fold_at_caret(true),
            FoldCommand::UnfoldCurrent => self.fold_at_caret(false),
        }
    }

    /// Sets one 0-based anchor line collapsed or expanded inside the active `FoldingMap`.
    #[cfg(test)]
    pub(crate) fn set_fold_anchor_collapsed(&mut self, anchor: u64, collapsed: bool) {
        if collapsed {
            let _ = self.editor.folding_mut().fold(anchor);
        } else {
            let _ = self.editor.folding_mut().unfold(anchor);
        }
    }

    /// Returns the active view's structural fold projection (single fold source of truth).
    #[cfg(test)]
    pub(crate) fn active_folding(&self) -> &kode_editor::FoldingMap {
        self.editor.folding()
    }

    /// Total visible display rows for the active document after collapsed folds are removed.
    pub(crate) fn active_display_row_count(&self) -> u64 {
        let rows = self.editor.folding().display_row_count();
        if rows == 0 {
            self.active_line_count()
        } else {
            rows
        }
    }

    /// Maps a 0-based physical line to its display row, snapping hidden lines to their region header.
    pub(crate) fn display_row_for_line(&self, physical_line: u64) -> u64 {
        let map = self.editor.folding();
        if let Some(row) = map.display_row(physical_line) {
            return row;
        }
        for region in map.regions() {
            if region.is_collapsed()
                && region.start_line() < physical_line
                && physical_line < region.end_line()
                && let Some(row) = map.display_row(region.start_line())
            {
                return row;
            }
        }
        physical_line
    }

    /// Maps a display row back to its 0-based physical line, clamping to the last visible line.
    pub(crate) fn physical_line_for_display(&self, display_row: u64) -> u64 {
        let map = self.editor.folding();
        let total = map.display_row_count();
        if total == 0 {
            return display_row;
        }
        let row = display_row.min(total.saturating_sub(1));
        map.physical_line(row).unwrap_or(row)
    }

    /// Returns the 1-based physical line numbers currently visible from the top display row.
    ///
    /// Pointer hit-testing consumes this mapping so rows after a large collapsed block remain
    /// clickable instead of falling outside a contiguous physical window.
    pub(crate) fn active_visible_line_numbers(&self, max_lines: u64) -> Vec<u64> {
        let map = self.editor.folding();
        let total_display = self.active_display_row_count();
        if total_display == 0 || map.display_row_count() == 0 {
            let total = self.active_line_count();
            let start = self
                .active_view_state()
                .scroll_line
                .min(total.saturating_sub(1));
            return (start..total.min(start.saturating_add(max_lines.max(1))))
                .map(|idx| idx.saturating_add(1))
                .collect();
        }
        let top_row = self
            .active_view_state()
            .scroll_line
            .min(total_display.saturating_sub(1));
        let end_row = top_row.saturating_add(max_lines.max(1)).min(total_display);
        (top_row..end_row)
            .filter_map(|row| map.physical_line(row))
            .map(|physical| physical.saturating_add(1))
            .collect()
    }

    /// Expands every collapsed region that hides `line0` so the caret never rests inside a fold.
    pub(crate) fn unfold_line(&mut self, line0: u64) {
        loop {
            let target = {
                let map = self.editor.folding();
                map.regions()
                    .iter()
                    .filter(|region| {
                        region.is_collapsed()
                            && region.start_line() < line0
                            && line0 < region.end_line()
                    })
                    .map(|region| region.start_line())
                    .min()
            };
            match target {
                Some(start) => {
                    let _ = self.editor.folding_mut().unfold(start);
                }
                None => break,
            }
        }
    }

    /// Collapses or expands the innermost region enclosing the caret line so `Ctrl+-`/`Ctrl+=`
    /// match a mouse chevron click anchored on the same header.
    fn fold_at_caret(&mut self, collapse: bool) -> bool {
        let line0 = {
            let Some(tab) = self.active_tab() else {
                return false;
            };
            let buffer = tab.buffer();
            let caret = self.active_view_state().offset.min(buffer.len());
            buffer
                .offset_to_line_col(ByteOffset(caret))
                .map_or(0, |pos| pos.line)
        };
        let start = {
            let map = self.editor.folding();
            map.regions()
                .iter()
                .filter(|region| region.start_line() <= line0 && line0 < region.end_line())
                .min_by_key(|region| region.end_line().saturating_sub(region.start_line()))
                .map(|region| region.start_line())
        };
        let Some(start) = start else {
            return false;
        };
        if collapse {
            let _ = self.editor.folding_mut().fold(start);
        } else {
            let _ = self.editor.folding_mut().unfold(start);
        }
        true
    }
}
