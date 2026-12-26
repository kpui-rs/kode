// @author kongweiguang
#![deny(unsafe_code)]

//! Stable Explorer viewport positions, independent of the current tree row ordinal.

use kpui::types::RowKey;

use super::{ExplorerController, ExplorerRow};

/// The top row and its fractional offset before a projection or geometry change.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExplorerScrollAnchor {
    pub(crate) anchor_key: Option<RowKey>,
    pub(crate) anchor_path: String,
    pub(crate) intra_row_offset_px: f32,
    pub(crate) row_height_px: f32,
    pub(crate) fallback_ordinal: usize,
    pub(crate) projection_gen: u64,
}

impl Default for ExplorerScrollAnchor {
    /// Starts without an identity until the first nonempty projection is available.
    fn default() -> Self {
        Self {
            anchor_key: None,
            anchor_path: String::new(),
            intra_row_offset_px: 0.0,
            row_height_px: crate::theme::metrics::TREE_ROW,
            fallback_ordinal: 0,
            projection_gen: 0,
        }
    }
}

impl ExplorerScrollAnchor {
    /// Captures a registered row identity at the actual, clamped top of the viewport.
    pub(crate) fn capture(
        rows: &[ExplorerRow],
        ordinal: usize,
        intra: f32,
        height: f32,
        generation: u64,
    ) -> Self {
        let height = valid_height(height);
        let index = ordinal.min(rows.len().saturating_sub(1));
        let row = rows.get(index);
        Self {
            anchor_key: row.map(|row| row.key),
            anchor_path: row.map_or_else(String::new, |row| row.path.replace('\\', "/")),
            intra_row_offset_px: clamp_intra(intra, height),
            row_height_px: height,
            fallback_ordinal: index,
            projection_gen: generation,
        }
    }

    /// Resolves identities before ordinals and keeps the final viewport within content bounds.
    pub(crate) fn resolve(
        &self,
        rows: &[ExplorerRow],
        path_is_live: bool,
        height: f32,
        visible_rows: usize,
    ) -> (usize, f32) {
        let height = valid_height(height);
        if rows.is_empty() {
            return (0, 0.0);
        }
        let exact = self.anchor_key.and_then(|key| {
            if rows
                .get(self.fallback_ordinal)
                .is_some_and(|row| row.key == key)
            {
                Some(self.fallback_ordinal)
            } else {
                rows.iter().position(|row| row.key == key)
            }
        });
        let index = exact
            .or_else(|| {
                rows.iter()
                    .position(|row| row.path.replace('\\', "/") == self.anchor_path)
            })
            .or_else(|| {
                if !path_is_live {
                    return None;
                }
                let chain = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        row.has_children
                            && is_descendant(&row.path.replace('\\', "/"), &self.anchor_path)
                    })
                    .min_by_key(|(_, row)| row.path.len())
                    .map(|(index, _)| index);
                let ancestor = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        row.has_children
                            && is_descendant(&self.anchor_path, &row.path.replace('\\', "/"))
                    })
                    .max_by_key(|(_, row)| row.path.len())
                    .map(|(index, _)| index);
                chain.or(ancestor)
            })
            .unwrap_or_else(|| self.fallback_ordinal.saturating_sub(1).min(rows.len() - 1));
        let max = rows.len().saturating_sub(visible_rows.max(1));
        let scaled = clamp_intra(self.intra_row_offset_px, valid_height(self.row_height_px))
            * height
            / valid_height(self.row_height_px);
        if index >= max {
            (max, 0.0)
        } else {
            (index, clamp_intra(scaled, height))
        }
    }
}

/// Accepts only complete path components and treats the workspace root as an ancestor.
fn is_descendant(path: &str, parent: &str) -> bool {
    if parent.is_empty() {
        !path.is_empty()
    } else {
        path.strip_prefix(parent)
            .is_some_and(|suffix| suffix.starts_with('/'))
    }
}

/// Uses the theme metric if invalid geometry arrives from a platform transition.
fn valid_height(height: f32) -> f32 {
    if height.is_finite() && height > 0.0 {
        height
    } else {
        crate::theme::metrics::TREE_ROW
    }
}

/// Keeps the fractional component strictly inside one row, including at floating-point boundaries.
fn clamp_intra(intra: f32, height: f32) -> f32 {
    if !intra.is_finite() || intra <= 0.0 {
        0.0
    } else {
        intra.min(f32::from_bits(height.to_bits() - 1))
    }
}

impl ExplorerController {
    /// Distinguishes a hidden registered entry from a deletion when choosing a fallback.
    pub(crate) fn contains_path(&self, path: &str) -> bool {
        self.workspace.entry(path).is_some()
    }

    /// Records a completed rename so an old anchor can find the new registered row key.
    pub(crate) fn note_path_rename(&mut self, from: &str, to: &str) {
        self.index_gen = self.index_gen.saturating_add(1);
        if self.rename_history.len() == 128 {
            self.rename_history.pop_front();
        }
        self.rename_history.push_back((
            self.index_gen,
            from.replace('\\', "/"),
            to.replace('\\', "/"),
        ));
    }

    /// Records only successful watcher batches, preserving rename order within the batch.
    pub(super) fn record_watch_renames(&mut self, events: &[kode_core::workspace::FsChangeEvent]) {
        for event in events {
            if let kode_core::workspace::FsChangeEvent::Renamed { from, to } = event {
                self.note_path_rename(from, to);
            }
        }
    }

    /// Follows only rewrites newer than the captured identity, including directory descendants.
    pub(crate) fn renamed_path_since(&self, path: &str, generation: u64) -> Option<String> {
        let mut current = path.to_owned();
        let mut changed = false;
        for (revision, from, to) in &self.rename_history {
            if *revision >= generation
                && let Some(suffix) = current.strip_prefix(from)
                && (suffix.is_empty() || suffix.starts_with('/'))
            {
                current = format!("{to}{suffix}");
                changed = true;
            }
        }
        changed.then_some(current)
    }
}

#[cfg(test)]
mod tests;
