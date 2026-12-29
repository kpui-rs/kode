// @author kongweiguang
#![deny(unsafe_code)]

//! Completion popup state and atomic transactional editing for primary + additional edits.

mod decode;
mod popup;

pub use decode::{decode_completion_edit_items, decode_completion_edit_list};
pub use popup::CompletionPopupState;

use serde_json::Value;

use crate::completion_rank::{SnippetTabstop, expand_snippet};
use crate::error::LspError;
use crate::features::position::{apply_text_edits, position_to_offset};
use crate::features::{HoverContent, LspCommand, TextEdit, Utf8Position, Utf8Range};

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
#[derive(Clone, Debug, Default)]
pub struct CompletionEditItem {
    /// Short label rendered in the completion popup list.
    pub label: String,
    /// Optional LSP completion item kind integer.
    pub kind: Option<u32>,
    /// Optional signature or import-source detail string.
    pub detail: Option<String>,
    /// Optional documentation block decoded from string or `MarkupContent`.
    pub documentation: Option<HoverContent>,
    /// Optional server ordering key.
    pub sort_text: Option<String>,
    /// Optional server client-filter key.
    pub filter_text: Option<String>,
    /// Whether the server recommends preselecting this item.
    pub preselect: bool,
    /// Whether the item is deprecated (`deprecated: true` or tag `1`).
    pub deprecated: bool,
    /// Optional LSP `CompletionItemTag` integers.
    pub tags: Vec<u32>,
    /// Primary text replacement applied at the cursor or token range.
    pub primary_edit: Option<TextEdit>,
    /// Optional `InsertReplaceEdit` `(insert_range, replace_range, new_text)` variant.
    pub insert_replace: Option<(Utf8Range, Utf8Range, String)>,
    /// Additional edits (such as auto-imports) committed atomically with the primary edit.
    pub additional_edits: Vec<TextEdit>,
    /// Fallback insert text when the server omitted `textEdit`.
    pub insert_text: Option<String>,
    /// Optional LSP `InsertTextFormat` (`1` = `PlainText`, `2` = `Snippet`).
    pub insert_text_format: Option<u32>,
    /// Optional follow-up command attached to the item.
    pub command: Option<LspCommand>,
    /// Original wire JSON retained for `completionItem/resolve` round-trips.
    pub raw_item: Value,
    /// Optional caller-supplied replacement range for `insertText`/label-only items.
    pub fallback_range: Option<Utf8Range>,
}

impl CompletionEditItem {
    /// Creates a minimal completion item backed by one primary [`TextEdit`].
    #[must_use]
    pub fn with_primary_edit(label: impl Into<String>, primary_edit: TextEdit) -> Self {
        Self {
            label: label.into(),
            kind: None,
            detail: None,
            documentation: None,
            sort_text: None,
            filter_text: None,
            preselect: false,
            deprecated: false,
            tags: Vec::new(),
            primary_edit: Some(primary_edit),
            insert_replace: None,
            additional_edits: Vec::new(),
            insert_text: None,
            insert_text_format: None,
            command: None,
            raw_item: Value::Null,
            fallback_range: None,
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

    /// Attaches a prefix-word replacement range for `insertText`/label-only completion items.
    #[must_use]
    pub fn with_fallback_range(mut self, range: Utf8Range) -> Self {
        self.fallback_range = Some(range);
        self
    }

    /// Returns whether this item uses LSP snippet syntax (`insertTextFormat == 2`).
    #[must_use]
    pub const fn is_snippet(&self) -> bool {
        matches!(self.insert_text_format, Some(2))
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
    /// Final caret UTF-8 byte offset within the expanded primary text when snippet-expanded.
    pub snippet_caret_offset: Option<usize>,
    /// Ordered snippet tabstops relative to the expanded primary insertion text.
    pub snippet_tabstops: Vec<SnippetTabstop>,
}

/// Computes the identifier prefix range immediately preceding `cursor` on its line.
pub fn word_prefix_range(source: &str, cursor: Utf8Position) -> Result<Utf8Range, LspError> {
    let cursor_offset = position_to_offset(source, &cursor)?;
    let line_start = source[..cursor_offset]
        .rfind('\n')
        .map_or(0, |idx| idx + 1);
    let prefix = &source[line_start..cursor_offset];
    let mut start_col = prefix.len();
    for (idx, ch) in prefix.char_indices().rev() {
        if ch.is_alphanumeric() || ch == '_' {
            start_col = idx;
        } else {
            break;
        }
    }
    Utf8Range::new(Utf8Position::new(cursor.line(), start_col), cursor)
}

/// Validates and merges primary + additional edits into ONE atomic document transaction.
///
/// Uses `item.fallback_range` when the server omitted `textEdit`; use
/// [`plan_completion_transaction_with_cursor`] or [`plan_completion_transaction_at`] when the
/// caller owns an active caret or word range.
pub fn plan_completion_transaction(
    source: &str,
    expected_version: u64,
    actual_version: u64,
    ime_composing: bool,
    item: &CompletionEditItem,
    mode: CompletionEditMode,
) -> Result<CompletionTransaction, CompletionSuppressed> {
    plan_completion_transaction_at(
        source,
        expected_version,
        actual_version,
        ime_composing,
        item,
        mode,
        item.fallback_range.clone(),
    )
}

/// Plans an atomic completion transaction using `cursor`'s prefix word range as fallback.
pub fn plan_completion_transaction_with_cursor(
    source: &str,
    expected_version: u64,
    actual_version: u64,
    ime_composing: bool,
    item: &CompletionEditItem,
    mode: CompletionEditMode,
    cursor: Utf8Position,
) -> Result<CompletionTransaction, CompletionSuppressed> {
    let fallback = word_prefix_range(source, cursor)
        .map_err(|err| CompletionSuppressed::InvalidRange(format!("{err:?}")))?;
    plan_completion_transaction_at(
        source,
        expected_version,
        actual_version,
        ime_composing,
        item,
        mode,
        Some(fallback),
    )
}

/// Plans an atomic completion transaction with an explicit fallback range for `insertText`/label.
///
/// When `item.is_snippet()` is true, the primary insertion text is expanded through
/// [`expand_snippet`] so raw `$1` placeholders are never written into the document buffer.
pub fn plan_completion_transaction_at(
    source: &str,
    expected_version: u64,
    actual_version: u64,
    ime_composing: bool,
    item: &CompletionEditItem,
    mode: CompletionEditMode,
    fallback_range: Option<Utf8Range>,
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

    let (primary_range, raw_text) =
        if let Some((insert_range, replace_range, new_text)) = &item.insert_replace {
            let chosen = match mode {
                CompletionEditMode::Insert => insert_range.clone(),
                CompletionEditMode::Replace => replace_range.clone(),
            };
            (chosen, new_text.as_str())
        } else if let Some(primary) = &item.primary_edit {
            (primary.range().clone(), primary.new_text())
        } else if let Some(range) = fallback_range.or_else(|| item.fallback_range.clone()) {
            let replacement = item.insert_text.as_deref().unwrap_or(&item.label);
            (range, replacement)
        } else {
            return Err(CompletionSuppressed::InvalidRange(
                "insertText/label-only completion requires cursor or fallback_range".into(),
            ));
        };

    let (primary_text, snippet_caret_offset, snippet_tabstops) = if item.is_snippet() {
        let (plain, caret, stops) = expand_snippet(raw_text);
        (plain, Some(caret), stops)
    } else {
        (raw_text.to_owned(), None, Vec::new())
    };

    let mut combined = Vec::with_capacity(item.additional_edits.len().saturating_add(1));
    combined.push(TextEdit::new(primary_range, primary_text));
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
        snippet_caret_offset,
        snippet_tabstops,
    })
}
