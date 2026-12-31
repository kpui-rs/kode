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

impl_getters!(@items CompletionList {
    /// Returns whether the server truncated results and expects re-querying on further input.
    const copy is_incomplete -> bool => is_incomplete;
    /// Returns the decoded completion items in server order.
    deref items -> &[CompletionItem] => items;
});

impl CompletionList {
    /// Consumes the list and returns its decoded items.
    #[must_use]
    pub fn into_items(self) -> Vec<CompletionItem> {
        self.items
    }
}

impl_getters!(@items CompletionItem {
    /// Returns the completion label shown by the host.
    deref label -> &str => label;
    /// Returns the optional LSP completion kind.
    const copy kind -> Option<u32> => kind;
    /// Returns optional detail text.
    opt_deref detail -> &str => detail;
    /// Returns optional documentation content decoded from string or `MarkupContent`.
    const opt_ref documentation -> HoverContent => documentation;
    /// Returns the optional server sorting key.
    opt_deref sort_text -> &str => sort_text;
    /// Returns the optional server filtering key.
    opt_deref filter_text -> &str => filter_text;
    /// Returns whether the server marked this item for preselection.
    const copy preselect -> bool => preselect;
    /// Returns whether the item is deprecated (`deprecated: true` or tag `1`).
    const copy deprecated -> bool => deprecated;
    /// Returns optional LSP `CompletionItemTag` integers.
    deref tags -> &[u32] => tags;
    /// Returns optional insertion text.
    opt_deref insert_text -> &str => insert_text;
    /// Returns the optional LSP `InsertTextFormat` (`1` = `PlainText`, `2` = `Snippet`).
    const copy insert_text_format -> Option<u32> => insert_text_format;
    /// Returns an optional text edit with UTF-8 byte columns.
    const opt_ref text_edit -> CompletionTextEdit => text_edit;
    /// Returns validated additional edits (such as auto-imports) attached to this item.
    deref additional_text_edits -> &[TextEdit] => additional_text_edits;
    /// Returns an optional follow-up command attached to this completion item.
    const opt_ref command -> LspCommand => command;
    /// Returns the original wire JSON object retained for `completionItem/resolve`.
    const ref raw_item -> Value => raw_item;
});

impl CompletionItem {
    /// Returns whether the item uses LSP snippet syntax (`insertTextFormat == 2`).
    #[must_use]
    pub const fn is_snippet(&self) -> bool {
        matches!(self.insert_text_format, Some(2))
    }
}

impl_getters!(@items CompletionTextEdit {
    /// Returns the standard replacement range when the server used `TextEdit`.
    const opt_ref range -> Utf8Range => range;
    /// Returns the narrower insertion range for `InsertReplaceEdit`.
    const opt_ref insert_range -> Utf8Range => insert_range;
    /// Returns the replacement range for `InsertReplaceEdit`.
    const opt_ref replace_range -> Utf8Range => replace_range;
    /// Returns the server replacement text.
    deref new_text -> &str => new_text;
});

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
