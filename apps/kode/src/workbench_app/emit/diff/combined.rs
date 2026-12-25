// @author kongweiguang
#![deny(unsafe_code)]

//! Virtualized continuous-scroll `"Uncommitted Changes"` Combined Diff with `O(log N)` sticky headers.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;

/// Height of each sticky file header inside the Combined Diff scroll stream.
pub(crate) use crate::workbench_app::chrome::tokens::COMBINED_STICKY_HEADER_PX;

/// Metadata for one file section inside the Combined Diff tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CombinedDiffFileEntry {
    pub(crate) path: String,
    pub(crate) body_row_count: usize,
    pub(crate) collapsed: bool,
    pub(crate) checked: bool,
}

/// Prefix-sum virtual offset index enabling `O(log N)` sticky file lookup without reparsing diffs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CombinedDiffIndex {
    files: Vec<CombinedDiffFileEntry>,
    /// Inclusive prefix starts for each file header row (`len == files.len()`).
    prefix_starts: Vec<usize>,
    total_rows: usize,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Stateful offset index consumed by Combined Diff controller"))]
impl CombinedDiffIndex {
    /// Builds a prefix-sum offset index from ordered uncommitted file sections.
    #[must_use]
    pub(crate) fn new(files: Vec<CombinedDiffFileEntry>) -> Self {
        let mut index = Self {
            files,
            prefix_starts: Vec::new(),
            total_rows: 0,
        };
        index.rebuild_offsets();
        index
    }

    /// Toggles collapse state for `file_idx`, updating only prefix sums without reparsing content.
    pub(crate) fn toggle_collapse(&mut self, file_idx: usize) -> bool {
        let Some(entry) = self.files.get_mut(file_idx) else {
            return false;
        };
        entry.collapsed = !entry.collapsed;
        self.rebuild_offsets();
        true
    }

    /// Returns the total virtual row count across all headers and expanded file bodies.
    #[must_use]
    pub(crate) const fn total_rows(&self) -> usize {
        self.total_rows
    }

    /// Returns the owning file index for `scroll_row` in `O(log N)` time (for sticky headers).
    #[must_use]
    pub(crate) fn sticky_file_at(&self, scroll_row: usize) -> Option<(usize, &CombinedDiffFileEntry)> {
        if self.prefix_starts.is_empty() {
            return None;
        }
        let pos = self.prefix_starts.partition_point(|&start| start <= scroll_row);
        let idx = pos.checked_sub(1)?;
        Some((idx, &self.files[idx]))
    }

    /// Returns the slice of all file entries.
    #[allow(dead_code, reason = "Used by Combined Diff tab emitter")]
    #[must_use]
    pub(crate) fn files(&self) -> &[CombinedDiffFileEntry] {
        &self.files
    }

    fn rebuild_offsets(&mut self) {
        self.prefix_starts.clear();
        self.prefix_starts.reserve(self.files.len());
        let mut cursor = 0_usize;
        for file in &self.files {
            self.prefix_starts.push(cursor);
            // 1 sticky header row + body rows when expanded.
            cursor = cursor.saturating_add(1);
            if !file.collapsed {
                cursor = cursor.saturating_add(file.body_row_count);
            }
        }
        self.total_rows = cursor;
    }
}

/// Emits one `28px` sticky file header inside the Combined Diff scroll container.
pub(crate) fn emit_combined_sticky_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entry: &CombinedDiffFileEntry,
    toggle_action: BoundAction,
) {
    let marker = if entry.collapsed { "▸" } else { "▾" };
    let label = format!("{marker} {}", entry.path);
    writer.begin_container(node, context.styles.shell.git_diff.diff_fold_bar);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        COMBINED_STICKY_HEADER_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(toggle_action);
    writer.text_styled(node.child(1), context.styles.text.body, &label);
    writer.end();
}
