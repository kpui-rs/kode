// @author kongweiguang
#![deny(unsafe_code)]

//! Evolving public feature values with UTF-8 coordinates and explicit freshness access.

mod debug;

use std::sync::Arc;

use crate::error::LspError;
use crate::stamp::AnalysisStamp;

/// One zero-based source position whose column counts UTF-8 bytes.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub struct Utf8Position {
    line: usize,
    character: usize,
}

/// One half-open source range with UTF-8 byte columns.
#[derive(PartialEq, Eq)]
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

/// One completion item decoded from a server response.
#[non_exhaustive]
pub struct CompletionItem {
    pub(super) label: String,
    pub(super) kind: Option<u32>,
    pub(super) detail: Option<String>,
    pub(super) insert_text: Option<String>,
    pub(super) text_edit: Option<CompletionTextEdit>,
}

/// Standard or insert/replace completion text edit converted to UTF-8 coordinates.
#[non_exhaustive]
pub struct CompletionTextEdit {
    pub(super) range: Option<Utf8Range>,
    pub(super) insert_range: Option<Utf8Range>,
    pub(super) replace_range: Option<Utf8Range>,
    pub(super) new_text: String,
}

/// Markup representation carried by one hover content block.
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

/// A command returned directly or attached to a code action.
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

impl Copy for Utf8Position {}

impl Clone for Utf8Position {
    /// Copies a small line and byte-column pair.
    fn clone(&self) -> Self {
        *self
    }
}

impl Clone for Utf8Range {
    /// Copies both immutable source endpoints.
    fn clone(&self) -> Self {
        Self {
            start: self.start,
            end: self.end,
        }
    }
}

impl Utf8Position {
    /// Creates a source position from a logical line and UTF-8 byte column.
    #[must_use]
    pub const fn new(line: usize, character: usize) -> Self {
        Self { line, character }
    }

    /// Returns the zero-based logical line.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the zero-based UTF-8 byte column.
    #[must_use]
    pub const fn character(&self) -> usize {
        self.character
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

    /// Returns the inclusive start position.
    #[must_use]
    pub const fn start(&self) -> &Utf8Position {
        &self.start
    }

    /// Returns the exclusive end position.
    #[must_use]
    pub const fn end(&self) -> &Utf8Position {
        &self.end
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

    /// Returns the replacement range in UTF-8 byte columns.
    #[must_use]
    pub const fn range(&self) -> &Utf8Range {
        &self.range
    }

    /// Returns the replacement text.
    #[must_use]
    pub fn new_text(&self) -> &str {
        &self.new_text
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

    /// Returns optional insertion text.
    #[must_use]
    pub fn insert_text(&self) -> Option<&str> {
        self.insert_text.as_deref()
    }

    /// Returns an optional text edit with UTF-8 byte columns.
    #[must_use]
    pub const fn text_edit(&self) -> Option<&CompletionTextEdit> {
        self.text_edit.as_ref()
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

impl HoverContent {
    /// Returns the markup or code presentation kind.
    #[must_use]
    pub const fn kind(&self) -> &HoverMarkupKind {
        &self.kind
    }

    /// Returns an optional language tag for code blocks.
    #[must_use]
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// Returns the complete content text.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl HoverResult {
    /// Returns all parsed hover content blocks in server order.
    #[must_use]
    pub fn contents(&self) -> &[HoverContent] {
        &self.contents
    }

    /// Returns an optional converted UTF-8 range.
    #[must_use]
    pub const fn range(&self) -> Option<&Utf8Range> {
        self.range.as_ref()
    }
}

impl LocationLink {
    /// Returns the optional origin selection range in UTF-8 byte columns.
    #[must_use]
    pub const fn origin_selection_range(&self) -> Option<&Utf8Range> {
        self.origin_selection_range.as_ref()
    }

    /// Returns the target document URI.
    #[must_use]
    pub fn target_uri(&self) -> &str {
        &self.target_uri
    }

    /// Returns the complete target range in UTF-8 byte columns.
    #[must_use]
    pub const fn target_range(&self) -> &Utf8Range {
        &self.target_range
    }

    /// Returns the selected target range in UTF-8 byte columns.
    #[must_use]
    pub const fn target_selection_range(&self) -> &Utf8Range {
        &self.target_selection_range
    }
}

impl LspCommand {
    /// Returns the command title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the server command identifier.
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }

    /// Returns opaque command arguments without derive-based deserialization.
    #[must_use]
    pub fn arguments(&self) -> &[serde_json::Value] {
        &self.arguments
    }
}

impl CodeAction {
    /// Returns the action title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the optional action kind.
    #[must_use]
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }

    /// Returns an optional validated workspace edit.
    #[must_use]
    pub const fn edit(&self) -> Option<&super::WorkspaceEdit> {
        self.edit.as_ref()
    }

    /// Returns an optional server command.
    #[must_use]
    pub const fn command_value(&self) -> Option<&LspCommand> {
        self.command.as_ref()
    }
}

impl SemanticToken {
    /// Returns the zero-based logical line.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the UTF-8 byte start column.
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }

    /// Returns the UTF-8 byte span length.
    #[must_use]
    pub const fn length(&self) -> usize {
        self.length
    }

    /// Returns the token type index from the server legend.
    #[must_use]
    pub const fn token_type(&self) -> u32 {
        self.token_type
    }

    /// Returns the packed token modifier bitset from the server legend.
    #[must_use]
    pub const fn modifiers(&self) -> u32 {
        self.modifiers
    }
}

impl SemanticTokensOverlay {
    /// Returns the immutable decoded token slice.
    #[must_use]
    pub fn tokens(&self) -> &[SemanticToken] {
        &self.tokens
    }

    /// Returns the optional server result identifier.
    #[must_use]
    pub fn result_id(&self) -> Option<&str> {
        self.result_id.as_deref()
    }
}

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
