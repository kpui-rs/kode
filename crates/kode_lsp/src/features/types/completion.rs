// @author kongweiguang
#![deny(unsafe_code)]

//! Completion item and list models preserving full LSP 3.17 metadata for resolve and snippets.

use std::fmt;

use serde_json::Value;

use super::{HoverContent, LspCommand, TextEdit, Utf8Range};

/// Decoded `textDocument/completion` list carrying server incompleteness metadata.
#[non_exhaustive]
pub struct CompletionList {
    pub(crate) is_incomplete: bool,
    pub(crate) items: Vec<CompletionItem>,
}

/// One completion item decoded from a server response.
#[non_exhaustive]
pub struct CompletionItem {
    pub(crate) label: String,
    pub(crate) kind: Option<u32>,
    pub(crate) detail: Option<String>,
    pub(crate) documentation: Option<HoverContent>,
    pub(crate) sort_text: Option<String>,
    pub(crate) filter_text: Option<String>,
    pub(crate) preselect: bool,
    pub(crate) deprecated: bool,
    pub(crate) tags: Vec<u32>,
    pub(crate) insert_text: Option<String>,
    pub(crate) insert_text_format: Option<u32>,
    pub(crate) text_edit: Option<CompletionTextEdit>,
    pub(crate) additional_text_edits: Vec<TextEdit>,
    pub(crate) command: Option<LspCommand>,
    pub(crate) raw_item: Value,
}

/// Standard or insert/replace completion text edit converted to UTF-8 coordinates.
#[non_exhaustive]
pub struct CompletionTextEdit {
    pub(crate) range: Option<Utf8Range>,
    pub(crate) insert_range: Option<Utf8Range>,
    pub(crate) replace_range: Option<Utf8Range>,
    pub(crate) new_text: String,
}

impl CompletionList {
    /// Returns whether the server truncated results and expects re-querying on further input.
    #[must_use]
    pub const fn is_incomplete(&self) -> bool {
        self.is_incomplete
    }

    /// Returns the decoded completion items in server order.
    #[must_use]
    pub fn items(&self) -> &[CompletionItem] {
        &self.items
    }

    /// Consumes the list and returns its decoded items.
    #[must_use]
    pub fn into_items(self) -> Vec<CompletionItem> {
        self.items
    }
}

impl CompletionItem {
    /// Returns the completion label shown by the host.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns the optional LSP completion kind.
    #[must_use]
    pub const fn kind(&self) -> Option<u32> {
        self.kind
    }

    /// Returns optional detail text.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Returns optional documentation content decoded from string or `MarkupContent`.
    #[must_use]
    pub const fn documentation(&self) -> Option<&HoverContent> {
        self.documentation.as_ref()
    }

    /// Returns the optional server sorting key.
    #[must_use]
    pub fn sort_text(&self) -> Option<&str> {
        self.sort_text.as_deref()
    }

    /// Returns the optional server filtering key.
    #[must_use]
    pub fn filter_text(&self) -> Option<&str> {
        self.filter_text.as_deref()
    }

    /// Returns whether the server marked this item for preselection.
    #[must_use]
    pub const fn preselect(&self) -> bool {
        self.preselect
    }

    /// Returns whether the item is deprecated (`deprecated: true` or tag `1`).
    #[must_use]
    pub const fn deprecated(&self) -> bool {
        self.deprecated
    }

    /// Returns optional LSP `CompletionItemTag` integers.
    #[must_use]
    pub fn tags(&self) -> &[u32] {
        &self.tags
    }

    /// Returns optional insertion text.
    #[must_use]
    pub fn insert_text(&self) -> Option<&str> {
        self.insert_text.as_deref()
    }

    /// Returns the optional LSP `InsertTextFormat` (`1` = `PlainText`, `2` = `Snippet`).
    #[must_use]
    pub const fn insert_text_format(&self) -> Option<u32> {
        self.insert_text_format
    }

    /// Returns whether the item uses LSP snippet syntax (`insertTextFormat == 2`).
    #[must_use]
    pub const fn is_snippet(&self) -> bool {
        matches!(self.insert_text_format, Some(2))
    }

    /// Returns an optional text edit with UTF-8 byte columns.
    #[must_use]
    pub const fn text_edit(&self) -> Option<&CompletionTextEdit> {
        self.text_edit.as_ref()
    }

    /// Returns validated additional edits (such as auto-imports) attached to this item.
    #[must_use]
    pub fn additional_text_edits(&self) -> &[TextEdit] {
        &self.additional_text_edits
    }

    /// Returns an optional follow-up command attached to this completion item.
    #[must_use]
    pub const fn command(&self) -> Option<&LspCommand> {
        self.command.as_ref()
    }

    /// Returns the original wire JSON object retained for `completionItem/resolve`.
    #[must_use]
    pub const fn raw_item(&self) -> &Value {
        &self.raw_item
    }
}

impl CompletionTextEdit {
    /// Returns the standard replacement range when the server used `TextEdit`.
    #[must_use]
    pub const fn range(&self) -> Option<&Utf8Range> {
        self.range.as_ref()
    }

    /// Returns the narrower insertion range for `InsertReplaceEdit`.
    #[must_use]
    pub const fn insert_range(&self) -> Option<&Utf8Range> {
        self.insert_range.as_ref()
    }

    /// Returns the replacement range for `InsertReplaceEdit`.
    #[must_use]
    pub const fn replace_range(&self) -> Option<&Utf8Range> {
        self.replace_range.as_ref()
    }

    /// Returns the server replacement text.
    #[must_use]
    pub fn new_text(&self) -> &str {
        &self.new_text
    }
}

impl fmt::Debug for CompletionList {
    /// Formats incompleteness flag and item count without dumping every label.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompletionList")
            .field("is_incomplete", &self.is_incomplete)
            .field("item_count", &self.items.len())
            .finish()
    }
}

impl fmt::Debug for CompletionTextEdit {
    /// Formats available replacement ranges and text size without echoing contents.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompletionTextEdit")
            .field("range", &self.range)
            .field("insert_range", &self.insert_range)
            .field("replace_range", &self.replace_range)
            .field("new_text_bytes", &self.new_text.len())
            .finish()
    }
}

impl fmt::Debug for CompletionItem {
    /// Formats stable completion metadata and omits potentially large insertion contents.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompletionItem")
            .field("label", &self.label)
            .field("kind", &self.kind)
            .field("detail", &self.detail)
            .field("has_documentation", &self.documentation.is_some())
            .field("sort_text", &self.sort_text)
            .field("filter_text", &self.filter_text)
            .field("preselect", &self.preselect)
            .field("deprecated", &self.deprecated)
            .field("tags", &self.tags)
            .field("insert_text_present", &self.insert_text.is_some())
            .field("insert_text_format", &self.insert_text_format)
            .field("text_edit", &self.text_edit)
            .field("additional_edit_count", &self.additional_text_edits.len())
            .field("has_command", &self.command.is_some())
            .finish()
    }
}
