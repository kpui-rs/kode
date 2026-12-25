// @author kongweiguang
#![deny(unsafe_code)]

//! Completion popup state and atomic transactional editing for primary + additional edits.

use serde_json::Value;

use crate::error::LspError;
use crate::features::position::{apply_text_edits, decode_range, position_to_offset};
use crate::features::{TextEdit, Utf8Range};
use crate::position::PositionCodec;

/// Mode used when applying an LSP `InsertReplaceEdit` completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionEditMode {
    /// Apply the narrower `insert` range.
    Insert,
    /// Apply the full `replace` range.
    Replace,
}

/// Reason a completion request, popup open, or transactional apply was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionSuppressed {
    /// IME composition is active; completion UI and commits are strictly suppressed.
    ImeComposing,
    /// Document version changed between popup population and commit.
    VersionMismatch {
        /// Version captured when completion items were loaded.
        expected: u64,
        /// Current live document version.
        actual: u64,
    },
    /// Primary and additional edits overlap or share the same zero-width insertion offset.
    OverlappingEdits,
    /// No completion item is currently selected.
    EmptySelection,
    /// An edit range fell outside source bounds or inside a multi-byte scalar.
    InvalidRange(String),
}

/// Full completion item preserving both the primary edit and any `additionalTextEdits`.
#[derive(Clone, Debug)]
pub struct CompletionEditItem {
    /// Short label rendered in the completion popup list.
    pub label: String,
    /// Optional LSP completion item kind integer.
    pub kind: Option<u32>,
    /// Optional signature or import-source detail string.
    pub detail: Option<String>,
    /// Primary text replacement applied at the cursor or token range.
    pub primary_edit: Option<TextEdit>,
    /// Optional `InsertReplaceEdit` `(insert_range, replace_range, new_text)` variant.
    pub insert_replace: Option<(Utf8Range, Utf8Range, String)>,
    /// Additional edits (such as auto-imports) committed atomically with the primary edit.
    pub additional_edits: Vec<TextEdit>,
    /// Fallback insert text when the server omitted `textEdit`.
    pub insert_text: Option<String>,
}

impl CompletionEditItem {
    /// Creates a minimal completion item backed by one primary [`TextEdit`].
    #[must_use]
    pub fn with_primary_edit(label: impl Into<String>, primary_edit: TextEdit) -> Self {
        Self {
            label: label.into(),
            kind: None,
            detail: None,
            primary_edit: Some(primary_edit),
            insert_replace: None,
            additional_edits: Vec::new(),
            insert_text: None,
        }
    }

    /// Attaches `additionalTextEdits` to be applied atomically in the same transaction.
    #[must_use]
    pub fn with_additional_edits(mut self, edits: Vec<TextEdit>) -> Self {
        self.additional_edits = edits;
        self
    }

    /// Attaches an `InsertReplaceEdit` triple.
    #[must_use]
    pub fn with_insert_replace(
        mut self,
        insert_range: Utf8Range,
        replace_range: Utf8Range,
        new_text: impl Into<String>,
    ) -> Self {
        self.insert_replace = Some((insert_range, replace_range, new_text.into()));
        self
    }
}

/// Validated, sorted, non-overlapping atomic edit plan for one completion accept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionTransaction {
    /// Document version that this transaction was validated against.
    pub document_version: u64,
    /// All edits (primary + additional) sorted in ascending source order.
    pub edits: Vec<TextEdit>,
    /// Resulting full document text after applying every edit atomically.
    pub result_text: String,
}

/// Decodes LSP completion responses while retaining `additionalTextEdits` for atomic commit.
pub fn decode_completion_edit_items(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Vec<CompletionEditItem>, LspError> {
    let values = if value.is_null() {
        &[][..]
    } else if let Some(items) = value.as_array() {
        items.as_slice()
    } else {
        value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| LspError::Protocol("completion result items must be an array".into()))?
            .as_slice()
    };

    values
        .iter()
        .map(|raw| decode_one_item(raw, source, codec))
        .collect()
}

/// Decodes one JSON completion object including `textEdit` and `additionalTextEdits`.
fn decode_one_item(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<CompletionEditItem, LspError> {
    let label = value
        .get("label")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("completion label must be a string".into()))?
        .to_owned();
    let kind = match value.get("kind") {
        Some(raw) => Some(
            raw.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| LspError::Protocol("completion kind must fit u32".into()))?,
        ),
        None => None,
    };
    let detail = match value.get("detail") {
        Some(raw) => Some(
            raw.as_str()
                .ok_or_else(|| LspError::Protocol("completion detail must be a string".into()))?
                .to_owned(),
        ),
        None => None,
    };
    let insert_text = match value.get("insertText") {
        Some(raw) => Some(
            raw.as_str()
                .ok_or_else(|| LspError::Protocol("completion insertText must be a string".into()))?
                .to_owned(),
        ),
        None => None,
    };

    let mut primary_edit = None;
    let mut insert_replace = None;
    if let Some(text_edit) = value.get("textEdit") {
        let new_text = text_edit
            .get("newText")
            .and_then(Value::as_str)
            .ok_or_else(|| LspError::Protocol("completion textEdit newText is missing".into()))?
            .to_owned();
        if let Some(range) = text_edit.get("range") {
            let decoded = decode_range(range, source, codec)?;
            primary_edit = Some(TextEdit::new(decoded, new_text));
        } else {
            let insert_val = text_edit
                .get("insert")
                .ok_or_else(|| LspError::Protocol("completion insert range is missing".into()))?;
            let replace_val = text_edit
                .get("replace")
                .ok_or_else(|| LspError::Protocol("completion replace range is missing".into()))?;
            let insert_range = decode_range(insert_val, source, codec)?;
            let replace_range = decode_range(replace_val, source, codec)?;
            insert_replace = Some((insert_range, replace_range, new_text));
        }
    }

    let mut additional_edits = Vec::new();
    if let Some(raw_additional) = value.get("additionalTextEdits") {
        let array = raw_additional.as_array().ok_or_else(|| {
            LspError::Protocol("completion additionalTextEdits must be an array".into())
        })?;
        for edit in array {
            let range = edit
                .get("range")
                .ok_or_else(|| LspError::Protocol("additionalTextEdit range is missing".into()))?;
            let new_text = edit.get("newText").and_then(Value::as_str).ok_or_else(|| {
                LspError::Protocol("additionalTextEdit newText must be a string".into())
            })?;
            let decoded = decode_range(range, source, codec)?;
            additional_edits.push(TextEdit::new(decoded, new_text));
        }
    }

    Ok(CompletionEditItem {
        label,
        kind,
        detail,
        primary_edit,
        insert_replace,
        additional_edits,
        insert_text,
    })
}

/// Validates and merges primary + additional edits into ONE atomic document transaction.
///
/// Refuses to produce a transaction when IME composition is active, when the document version
/// drifted, or when any two edits overlap or violate UTF-8 scalar boundaries.
pub fn plan_completion_transaction(
    source: &str,
    expected_version: u64,
    actual_version: u64,
    ime_composing: bool,
    item: &CompletionEditItem,
    mode: CompletionEditMode,
) -> Result<CompletionTransaction, CompletionSuppressed> {
    if ime_composing {
        return Err(CompletionSuppressed::ImeComposing);
    }
    if expected_version != actual_version {
        return Err(CompletionSuppressed::VersionMismatch {
            expected: expected_version,
            actual: actual_version,
        });
    }

    let mut combined = Vec::with_capacity(item.additional_edits.len().saturating_add(1));
    if let Some((insert_range, replace_range, new_text)) = &item.insert_replace {
        let chosen = match mode {
            CompletionEditMode::Insert => insert_range.clone(),
            CompletionEditMode::Replace => replace_range.clone(),
        };
        combined.push(TextEdit::new(chosen, new_text.clone()));
    } else if let Some(primary) = &item.primary_edit {
        combined.push(TextEdit::new(primary.range().clone(), primary.new_text()));
    }
    for edit in &item.additional_edits {
        combined.push(TextEdit::new(edit.range().clone(), edit.new_text()));
    }

    let mut keyed = Vec::with_capacity(combined.len());
    for edit in combined {
        let start = position_to_offset(source, edit.range().start())
            .map_err(|err| CompletionSuppressed::InvalidRange(format!("{err:?}")))?;
        let end = position_to_offset(source, edit.range().end())
            .map_err(|err| CompletionSuppressed::InvalidRange(format!("{err:?}")))?;
        if start > end {
            return Err(CompletionSuppressed::InvalidRange(
                "completion edit start follows end".into(),
            ));
        }
        keyed.push((start, end, edit));
    }

    keyed.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in keyed.windows(2) {
        let (prev_start, prev_end, _) = pair[0];
        let (next_start, _, _) = pair[1];
        if next_start < prev_end || (next_start == prev_start && next_start == prev_end) {
            return Err(CompletionSuppressed::OverlappingEdits);
        }
    }

    let edits: Vec<TextEdit> = keyed.into_iter().map(|(_, _, edit)| edit).collect();
    let result_text = apply_text_edits(source, &edits).map_err(|err| match err {
        LspError::OverlappingEdits(_) => CompletionSuppressed::OverlappingEdits,
        other => CompletionSuppressed::InvalidRange(format!("{other:?}")),
    })?;

    Ok(CompletionTransaction {
        document_version: actual_version,
        edits,
        result_text,
    })
}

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
