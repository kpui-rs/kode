// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive state machine for the `Ctrl+Space` completion popup list.

use super::{
    CompletionEditItem, CompletionEditMode, CompletionSuppressed, CompletionTransaction,
    plan_completion_transaction,
};

/// Interactive state machine for the `Ctrl+Space` completion popup list.
#[derive(Clone, Debug, Default)]
pub struct CompletionPopupState {
    open: bool,
    document_version: u64,
    filter: String,
    items: Vec<CompletionEditItem>,
    visible_indices: Vec<usize>,
    selected: usize,
}

impl CompletionPopupState {
    /// Creates a closed completion popup.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether the popup is currently open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the document version captured when this popup was populated.
    #[must_use]
    pub const fn document_version(&self) -> u64 {
        self.document_version
    }

    /// Returns the active case-insensitive filter string.
    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Returns the index into `visible_items()` of the currently highlighted row.
    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.selected
    }

    /// Opens the completion popup unless suppressed by active IME composition.
    pub fn open(
        &mut self,
        document_version: u64,
        items: Vec<CompletionEditItem>,
        ime_composing: bool,
    ) -> Result<(), CompletionSuppressed> {
        if ime_composing {
            self.close();
            return Err(CompletionSuppressed::ImeComposing);
        }
        self.open = !items.is_empty();
        self.document_version = document_version;
        self.filter.clear();
        self.items = items;
        self.selected = 0;
        self.rebuild_filter();
        Ok(())
    }

    /// Dismisses the popup and drops cached completion entries.
    pub fn close(&mut self) {
        self.open = false;
        self.filter.clear();
        self.items.clear();
        self.visible_indices.clear();
        self.selected = 0;
    }

    /// Updates the popup filter and resets selection to the top ranked match.
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        self.filter = filter.into();
        self.selected = 0;
        self.rebuild_filter();
    }

    /// Moves selection down with wrapping.
    pub fn select_next(&mut self) {
        if !self.visible_indices.is_empty() {
            self.selected = (self.selected + 1) % self.visible_indices.len();
        }
    }

    /// Moves selection up with wrapping.
    pub fn select_prev(&mut self) {
        if !self.visible_indices.is_empty() {
            self.selected = self
                .selected
                .checked_sub(1)
                .unwrap_or(self.visible_indices.len() - 1);
        }
    }

    /// Moves selection directly to `index`, clamped to the currently visible item range.
    pub fn select_index(&mut self, index: usize) {
        if !self.visible_indices.is_empty() {
            self.selected = index.min(self.visible_indices.len() - 1);
        }
    }

    /// Returns all currently visible completion items in ranked order.
    #[must_use]
    pub fn visible_items(&self) -> Vec<&CompletionEditItem> {
        self.visible_indices
            .iter()
            .filter_map(|&idx| self.items.get(idx))
            .collect()
    }

    /// Returns the currently highlighted completion item, if any.
    #[must_use]
    pub fn selected_item(&self) -> Option<&CompletionEditItem> {
        let idx = *self.visible_indices.get(self.selected)?;
        self.items.get(idx)
    }

    /// Plans and validates the atomic edit transaction for the currently selected item.
    ///
    /// Does NOT close or mutate the document if validation fails, leaving rollback unnecessary.
    pub fn accept_selected(
        &mut self,
        source: &str,
        actual_version: u64,
        ime_composing: bool,
        mode: CompletionEditMode,
    ) -> Result<CompletionTransaction, CompletionSuppressed> {
        if ime_composing {
            return Err(CompletionSuppressed::ImeComposing);
        }
        let item = self
            .selected_item()
            .ok_or(CompletionSuppressed::EmptySelection)?;
        let tx = plan_completion_transaction(
            source,
            self.document_version,
            actual_version,
            ime_composing,
            item,
            mode,
        )?;
        self.close();
        Ok(tx)
    }

    /// Ranks exact prefix matches before substring matches using case-insensitive comparison.
    fn rebuild_filter(&mut self) {
        let needle = self.filter.trim().to_ascii_lowercase();
        if needle.is_empty() {
            self.visible_indices = (0..self.items.len()).collect();
            return;
        }
        let mut prefix = Vec::new();
        let mut contains = Vec::new();
        for (idx, item) in self.items.iter().enumerate() {
            let hay = item.label.to_ascii_lowercase();
            if hay.starts_with(&needle) {
                prefix.push(idx);
            } else if hay.contains(&needle) {
                contains.push(idx);
            }
        }
        prefix.extend(contains);
        self.visible_indices = prefix;
        if self.selected >= self.visible_indices.len() {
            self.selected = 0;
        }
    }
}
