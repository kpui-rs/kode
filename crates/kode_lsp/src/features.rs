// @author kongweiguang
#![deny(unsafe_code)]

//! Stamped typed requests and UTF-8 LSP feature result models.

mod client;
pub(crate) mod decode;
mod decode_completion;
mod edit;
mod extra_requests;
mod formatter;
pub(crate) mod position;
mod request;
mod target_source;
mod types;

pub use client::LspFeatureClient;
pub use edit::{DocumentEdits, ResourceOperation, WorkspaceEdit};
pub use extra_requests::{
    ParameterInformation, PrepareRenameResult, SignatureHelpResult, SignatureInformation,
    WorkspaceSymbolItem,
};
pub use formatter::{ExternalFormatterDescriptor, FormatterPipeline};
pub use request::LspFeatureRequest;
pub use types::{
    CodeAction, CompletionItem, CompletionList, CompletionTextEdit, HoverContent, HoverMarkupKind,
    HoverResult, LocationLink, LspCommand, SemanticToken, SemanticTokensOverlay,
    StampedFeatureResult, TextEdit, Utf8Position, Utf8Range,
};
