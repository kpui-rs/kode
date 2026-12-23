// @author kongweiguang
#![deny(unsafe_code)]

//! LSP protocol transport, framed JSON-RPC messaging, and stamped session gating.

mod client;
mod error;
mod framing;
mod position;
mod protocol;
mod session;
mod stamp;
mod sync;
mod transport;

pub use client::JsonRpcClient;
pub use error::{FrameError, LspError};
pub use framing::{MAX_BODY_BYTES, MAX_HEADER_BYTES, read_frame, write_frame};
pub use kode_core::services::{CancellationToken, DocumentId, RequestId};
pub use position::{PositionCodec, PositionEncodingKind, PositionError};
pub use protocol::{
    CancelRequestParams, DiagnosticsParams, DidChangeParams, DidOpenParams, JsonRpcError,
    JsonRpcMessage, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, LspDocumentId, RpcId,
};
pub use session::{LspRequest, LspSession, StampedDiagnostics, StampedResponse};
pub use stamp::AnalysisStamp;
pub use sync::{
    MAX_SYNC_BYTES, MAX_SYNC_LINES, SyncEligibility, SyncEligibilityPolicy, SyncIneligibilityReason,
};
pub use transport::{ChannelPeer, ChannelTransport, LspTransport, StdioTransport};

#[cfg(test)]
mod tests;
