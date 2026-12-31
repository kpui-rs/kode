// @author kongweiguang
#![deny(unsafe_code)]

//! Evolving public feature values with UTF-8 coordinates and explicit freshness access.

macro_rules! impl_getters {
    (@items $ty:ty { $( $rest:tt )* }) => {
        impl $ty {
            impl_getters!(@methods $( $rest )*);
        }
    };
    (@methods) => {};
    (@methods $(#[$meta:meta])* const copy $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(&self) -> $ret { self.$field }
        impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* const ref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(&self) -> &$ret { &self.$field }
        impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* const opt_ref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(&self) -> Option<&$ret> { self.$field.as_ref() }
        impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* deref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub fn $name(&self) -> $ret { &self.$field }
        impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* opt_deref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub fn $name(&self) -> Option<$ret> { self.$field.as_deref() }
        impl_getters!(@methods $( $rest )*);
    };
}

mod completion;
mod debug;

pub use completion::{CompletionItem, CompletionList, CompletionTextEdit};

use std::sync::Arc;

use crate::error::LspError;
use crate::stamp::AnalysisStamp;

/// One zero-based source position whose column counts UTF-8 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Utf8Position {
    line: usize,
    character: usize,
}

/// One half-open source range with UTF-8 byte columns.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Utf8Range {
    start: Utf8Position,
    end: Utf8Position,
}

/// One validated UTF-8 text replacement from an LSP response.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextEdit {
    range: Utf8Range,
    new_text: String,
}

/// Markup representation carried by one hover content block.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HoverMarkupKind {
    /// Markdown text from LSP `MarkupContent`.
    Markdown,
    /// Plain text from LSP `MarkupContent` or a marked string.
    PlainText,
    /// Language-tagged code from an LSP marked string.
    Code,
}

/// One hover content block in its original presentation format.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HoverContent {
    pub(super) kind: HoverMarkupKind,
    pub(super) language: Option<String>,
    pub(super) value: String,
}

/// Typed hover response with an optional UTF-8 range.
#[non_exhaustive]
pub struct HoverResult {
    pub(super) contents: Vec<HoverContent>,
    pub(super) range: Option<Utf8Range>,
}

/// Definition or reference location converted to UTF-8 byte columns.
#[non_exhaustive]
pub struct LocationLink {
    pub(super) origin_selection_range: Option<Utf8Range>,
    pub(super) target_uri: String,
    pub(super) target_range: Utf8Range,
    pub(super) target_selection_range: Utf8Range,
}

/// A command returned directly or attached to a code action or completion item.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LspCommand {
    pub(super) title: String,
    pub(super) command: String,
    pub(super) arguments: Vec<serde_json::Value>,
}

/// Code action decoded with an optional validated workspace edit and command.
#[non_exhaustive]
pub struct CodeAction {
    pub(super) title: String,
    pub(super) kind: Option<String>,
    pub(super) edit: Option<super::WorkspaceEdit>,
    pub(super) command: Option<LspCommand>,
}

/// One delta-decoded semantic token mapped to UTF-8 columns.
#[non_exhaustive]
pub struct SemanticToken {
    pub(super) line: usize,
    pub(super) start: usize,
    pub(super) length: usize,
    pub(super) token_type: u32,
    pub(super) modifiers: u32,
}

/// Semantic-token overlay bound to the exact document analysis stamp.
#[non_exhaustive]
pub struct SemanticTokensOverlay {
    pub(super) tokens: Vec<SemanticToken>,
    pub(super) result_id: Option<String>,
}

/// A feature value that can only be accessed against its current analysis stamp.
#[non_exhaustive]
pub struct StampedFeatureResult<T> {
    stamp: AnalysisStamp,
    session: Arc<crate::session::LspSession>,
    value: T,
}

impl Utf8Position {
    /// Creates a source position from a logical line and UTF-8 byte column.
    #[must_use]
    pub const fn new(line: usize, character: usize) -> Self {
        Self { line, character }
    }
}

impl Utf8Range {
    /// Creates an ordered half-open source range.
    pub fn new(start: Utf8Position, end: Utf8Position) -> Result<Self, LspError> {
        if position_after(&start, &end) {
            return Err(LspError::Protocol(
                "UTF-8 range start follows its end".into(),
            ));
        }
        Ok(Self { start, end })
    }
}

impl TextEdit {
    /// Creates one replacement; source boundary validation occurs against a document snapshot.
    #[must_use]
    pub fn new(range: Utf8Range, new_text: impl Into<String>) -> Self {
        Self {
            range,
            new_text: new_text.into(),
        }
    }
}

impl HoverMarkupKind {
    /// Returns the stable presentation kind name.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::PlainText => "plaintext",
            Self::Code => "code",
        }
    }
}

impl_getters!(@items Utf8Position {
    /// Returns the zero-based logical line.
    const copy line -> usize => line;
    /// Returns the zero-based UTF-8 byte column.
    const copy character -> usize => character;
});

impl_getters!(@items Utf8Range {
    /// Returns the inclusive start position.
    const ref start -> Utf8Position => start;
    /// Returns the exclusive end position.
    const ref end -> Utf8Position => end;
});

impl_getters!(@items TextEdit {
    /// Returns the replacement range in UTF-8 byte columns.
    const ref range -> Utf8Range => range;
    /// Returns the replacement text.
    deref new_text -> &str => new_text;
});

impl_getters!(@items HoverContent {
    /// Returns the markup or code presentation kind.
    const ref kind -> HoverMarkupKind => kind;
    /// Returns an optional language tag for code blocks.
    opt_deref language -> &str => language;
    /// Returns the complete content text.
    deref value -> &str => value;
});

impl_getters!(@items HoverResult {
    /// Returns all parsed hover content blocks in server order.
    deref contents -> &[HoverContent] => contents;
    /// Returns an optional converted UTF-8 range.
    const opt_ref range -> Utf8Range => range;
});

impl_getters!(@items LocationLink {
    /// Returns the optional origin selection range in UTF-8 byte columns.
    const opt_ref origin_selection_range -> Utf8Range => origin_selection_range;
    /// Returns the target document URI.
    deref target_uri -> &str => target_uri;
    /// Returns the complete target range in UTF-8 byte columns.
    const ref target_range -> Utf8Range => target_range;
    /// Returns the selected target range in UTF-8 byte columns.
    const ref target_selection_range -> Utf8Range => target_selection_range;
});

impl_getters!(@items LspCommand {
    /// Returns the command title.
    deref title -> &str => title;
    /// Returns the server command identifier.
    deref command -> &str => command;
    /// Returns opaque command arguments without derive-based deserialization.
    deref arguments -> &[serde_json::Value] => arguments;
});

impl_getters!(@items CodeAction {
    /// Returns the action title.
    deref title -> &str => title;
    /// Returns the optional action kind.
    opt_deref kind -> &str => kind;
    /// Returns an optional validated workspace edit.
    const opt_ref edit -> super::WorkspaceEdit => edit;
    /// Returns an optional server command.
    const opt_ref command_value -> LspCommand => command;
});

impl_getters!(@items SemanticToken {
    /// Returns the zero-based logical line.
    const copy line -> usize => line;
    /// Returns the UTF-8 byte start column.
    const copy start -> usize => start;
    /// Returns the UTF-8 byte span length.
    const copy length -> usize => length;
    /// Returns the token type index from the server legend.
    const copy token_type -> u32 => token_type;
    /// Returns the packed token modifier bitset from the server legend.
    const copy modifiers -> u32 => modifiers;
});

impl_getters!(@items SemanticTokensOverlay {
    /// Returns the immutable decoded token slice.
    deref tokens -> &[SemanticToken] => tokens;
    /// Returns the optional server result identifier.
    opt_deref result_id -> &str => result_id;
});

impl<T> StampedFeatureResult<T> {
    /// Creates one response value bound to the request's exact analysis stamp.
    pub(crate) const fn new(
        stamp: AnalysisStamp,
        session: Arc<crate::session::LspSession>,
        value: T,
    ) -> Self {
        Self {
            stamp,
            session,
            value,
        }
    }

    /// Returns the stamp that produced this feature value.
    #[must_use]
    pub const fn stamp(&self) -> AnalysisStamp {
        self.stamp
    }

    /// Borrows the value only if the supplied active stamp still matches exactly.
    pub fn value_for(&self, active: AnalysisStamp) -> Result<&T, LspError> {
        if self.stamp == active && self.session.validate_active_stamp(self.stamp).is_ok() {
            Ok(&self.value)
        } else {
            Err(LspError::StaleResponseDropped)
        }
    }

    /// Consumes the value only if the supplied active stamp still matches exactly.
    pub fn into_value_for(self, active: AnalysisStamp) -> Result<T, LspError> {
        if self.stamp == active && self.session.validate_active_stamp(self.stamp).is_ok() {
            Ok(self.value)
        } else {
            Err(LspError::StaleResponseDropped)
        }
    }
}

/// Compares UTF-8 positions in source order without flattening line boundaries.
pub(crate) fn position_after(start: &Utf8Position, end: &Utf8Position) -> bool {
    start.line > end.line || (start.line == end.line && start.character > end.character)
}
