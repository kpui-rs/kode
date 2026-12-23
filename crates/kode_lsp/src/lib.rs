// @author kongweiguang
#![deny(unsafe_code)]

//! LSP protocol transport, framed JSON-RPC messaging, and stamped session gating.

mod client;
mod diagnostics;
mod error;
mod features;
mod framing;
mod position;
mod protocol;
mod session;
mod stamp;
mod sync;
mod transport;
mod workspace_sync;

pub use client::JsonRpcClient;
pub use diagnostics::{Diagnostic, DiagnosticsStore, MAX_DIAGNOSTICS_PER_DOCUMENT};
pub use error::{FrameError, LspError};
pub use features::{
    CodeAction, CompletionItem, CompletionTextEdit, DocumentEdits, ExternalFormatterDescriptor,
    FormatterPipeline, HoverContent, HoverMarkupKind, HoverResult, LocationLink, LspCommand,
    LspFeatureClient, LspFeatureRequest, SemanticToken, SemanticTokensOverlay,
    StampedFeatureResult, TextEdit, Utf8Position, Utf8Range, WorkspaceEdit,
};
pub use framing::{MAX_BODY_BYTES, MAX_HEADER_BYTES, read_frame, write_frame};
pub use kode_core::services::{CancellationToken, DocumentId, RequestId};
pub use position::{PositionCodec, PositionEncodingKind, PositionError};
pub use protocol::{
    CancelRequestParams, DiagnosticsParams, DidChangeIncrementalParams, DidChangeParams,
    DidCloseParams, DidOpenParams, DidSaveParams, JsonRpcError, JsonRpcMessage,
    JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, LspDocumentId, LspPosition, LspRange,
    RpcId, TextDocumentContentChangeEvent,
};
pub use session::{LspRequest, LspSession, StampedDiagnostics, StampedResponse};
pub use stamp::AnalysisStamp;
pub use sync::{
    MAX_SYNC_BYTES, MAX_SYNC_LINES, SyncEligibility, SyncEligibilityPolicy, SyncIneligibilityReason,
};
pub use transport::{ChannelPeer, ChannelTransport, LspTransport, StdioTransport};
pub use workspace_sync::{LspDocumentSnapshot, LspWorkspaceSync};

#[cfg(test)]
mod tests;
