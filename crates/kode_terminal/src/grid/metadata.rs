// @author kongweiguang

//! Grapheme, hyperlink, title, and screen-state accessors for the terminal grid.

use super::{CLUSTER_MARK, TermGrid};
use crate::TermCell;

impl TermGrid {
    /// Resolves an interned grapheme cell to its live complete Unicode text.
    #[must_use]
    pub fn grapheme_text(&self, cell: &TermCell) -> Option<&str> {
        if cell.scalar_or_cluster_id & CLUSTER_MARK == 0 {
            return None;
        }
        let index = (cell.scalar_or_cluster_id & !CLUSTER_MARK).checked_sub(1)? as usize;
        self.clusters
            .get(index)
            .and_then(Option::as_ref)
            .filter(|entry| entry.generation == cell.hyperlink_or_cluster_tag)
            .map(|entry| entry.text.as_str())
    }

    /// Returns the number of live grapheme table entries.
    #[must_use]
    pub fn grapheme_count(&self) -> usize {
        self.clusters.iter().filter(|entry| entry.is_some()).count()
    }

    /// Returns the configured grapheme table capacity.
    #[must_use]
    pub const fn grapheme_capacity(&self) -> usize {
        self.cluster_limit
    }

    /// Returns the active bounded window title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the URL attached to a cell while its hyperlink slot is live.
    #[must_use]
    pub fn hyperlink_for_cell(&self, cell: &TermCell) -> Option<&str> {
        let tag = cell.hyperlink_or_cluster_tag;
        if tag == 0 || cell.scalar_or_cluster_id & CLUSTER_MARK != 0 {
            return None;
        }
        self.hyperlinks
            .get(usize::from(tag - 1))
            .and_then(Option::as_ref)
            .map(|entry| entry.uri.as_str())
    }

    /// Returns the number of live OSC-8 hyperlink entries.
    #[must_use]
    pub fn hyperlink_count(&self) -> usize {
        self.hyperlinks
            .iter()
            .filter(|entry| entry.is_some())
            .count()
    }

    /// Returns whether the alternate screen is selected.
    #[must_use]
    pub const fn is_alternate_screen(&self) -> bool {
        self.alternate_active
    }
}
