// @author kongweiguang
#![deny(unsafe_code)]

//! Manual debug formatting for public feature snapshots without derive macros.

use std::fmt;

use super::*;

impl fmt::Debug for Utf8Position {
    /// Formats the line and byte column without changing their units.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Utf8Position")
            .field("line", &self.line)
            .field("character", &self.character)
            .finish()
    }
}

impl fmt::Debug for Utf8Range {
    /// Formats the half-open range endpoints.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Utf8Range")
            .field("start", &self.start)
            .field("end", &self.end)
            .finish()
    }
}

impl fmt::Debug for TextEdit {
    /// Formats edit coordinates and replacement size without dumping text.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TextEdit")
            .field("range", &self.range)
            .field("new_text_bytes", &self.new_text.len())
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
            .field("insert_text_present", &self.insert_text.is_some())
            .field("text_edit", &self.text_edit)
            .finish()
    }
}

impl fmt::Debug for HoverMarkupKind {
    /// Formats the fixed presentation kind.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl fmt::Debug for HoverContent {
    /// Formats markup kind and content size without echoing server text.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HoverContent")
            .field("kind", &self.kind)
            .field("language", &self.language)
            .field("bytes", &self.value.len())
            .finish()
    }
}

impl fmt::Debug for HoverResult {
    /// Formats hover structure without exposing source text.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HoverResult")
            .field("contents", &self.contents)
            .field("range", &self.range)
            .finish()
    }
}

impl fmt::Debug for LocationLink {
    /// Formats converted location identity without exposing content.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocationLink")
            .field("origin_selection_range", &self.origin_selection_range)
            .field("target_uri", &self.target_uri)
            .field("target_range", &self.target_range)
            .field("target_selection_range", &self.target_selection_range)
            .finish()
    }
}

impl fmt::Debug for LspCommand {
    /// Formats command identity and argument count while keeping argument values private.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LspCommand")
            .field("title", &self.title)
            .field("command", &self.command)
            .field("argument_count", &self.arguments.len())
            .finish()
    }
}

impl fmt::Debug for CodeAction {
    /// Formats action metadata and nested edit/command presence.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CodeAction")
            .field("title", &self.title)
            .field("kind", &self.kind)
            .field("edit", &self.edit)
            .field("command", &self.command)
            .finish()
    }
}

impl fmt::Debug for SemanticToken {
    /// Formats the complete token span and legend indexes.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SemanticToken")
            .field("line", &self.line)
            .field("start", &self.start)
            .field("length", &self.length)
            .field("token_type", &self.token_type)
            .field("modifiers", &self.modifiers)
            .finish()
    }
}

impl fmt::Debug for SemanticTokensOverlay {
    /// Formats token count and optional server identity.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SemanticTokensOverlay")
            .field("token_count", &self.tokens.len())
            .field("result_id", &self.result_id)
            .finish()
    }
}

impl<T: fmt::Debug> fmt::Debug for StampedFeatureResult<T> {
    /// Formats the exact stamp and typed result.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StampedFeatureResult")
            .field("stamp", &self.stamp)
            .field("value", &self.value)
            .finish()
    }
}
