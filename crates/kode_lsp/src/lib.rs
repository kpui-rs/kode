// @author kongweiguang
#![deny(unsafe_code)]

//! LSP protocol transport, framed JSON-RPC messaging, and stamped session gating.

mod builtin_servers;
mod catalog;
mod catalog_dynamic;
mod client;
mod codec;
mod completion_rank;
mod completion_tx;
mod diagnostics;
mod diagnostics_merge;
mod diagnostics_proj;
mod discovery;
mod document_symbols;
mod error;
mod features;
mod fence;
mod framing;
mod hover_nav;
mod hub;
mod inlay_hints;
mod installer;
mod mock_server;
mod position;
mod protocol;
mod session;
mod stamp;
mod status_pill;
mod sync;
mod ticket;
mod transport;
mod workspace_sync;

pub use builtin_servers::{
    BUILTIN_SERVERS, BuiltinServerSpec, MissingServerHint, builtin_server_configs,
    missing_server_hint, root_markers_for_language, servers_for_language,
};
pub use catalog::{
    BUILTIN_FORMATTERS, FormatterCatalogEntry, FormatterSpec, FormatterStatus, FormatterStdinMode,
    LspCatalogEntry, LspInstallState, PRIMARY_LSP_SERVERS, formatter_for_language,
    formatters_for_language, probe_catalog, probe_catalog_live, probe_formatters,
    probe_formatters_live, probe_primary_catalog,
};
pub use catalog_dynamic::{DynamicFormatterSpec, DynamicLspServerSpec, DynamicToolCatalog};
pub use installer::{
    DEFAULT_INSTALL_TIMEOUT, InstallEvent, InstallHandle, InstallRequest, MAX_INSTALL_LOG_LINES,
    resolve_python_installer, start_install,
};
pub use client::JsonRpcClient;
pub use codec::{LspCodec, canonicalize_file_uri, path_to_canonical_uri};
pub use completion_rank::{
    SnippetTabstop, completion_fuzzy_score, expand_snippet, expand_snippet_stops,
    rank_completion_items,
};
pub use completion_tx::{
    CompletionEditItem, CompletionEditMode, CompletionPopupState, CompletionSuppressed,
    CompletionTransaction, decode_completion_edit_items, decode_completion_edit_list,
    plan_completion_transaction, plan_completion_transaction_at,
    plan_completion_transaction_with_cursor, word_prefix_range,
};
pub use diagnostics::{Diagnostic, DiagnosticsStore, MAX_DIAGNOSTICS_PER_DOCUMENT};
pub use diagnostics_merge::{DiagnosticInput, MergedDiagnostic, PushPullDiagnosticsStore};
pub use diagnostics_proj::{
    DiagnosticSpan, DiagnosticUnderlineKind, diagnostics_at_position,
    project_document_diagnostic_spans, project_line_diagnostic_spans,
};
pub use discovery::{
    DiscoveredServer, DiscoverySource, LspServerConfig, discover_lsp_servers,
    discover_lsp_servers_in_path, discover_lsp_servers_in_path_with_pathext,
    is_windows_batch_file, resolve_lsp_executable,
};
pub use document_symbols::{
    LspDocumentSymbol, MAX_DOCUMENT_SYMBOLS, decode_document_symbols, symbol_kind_label,
};
pub use error::{FrameError, LspError};
pub use features::{
    CodeAction, CompletionItem, CompletionList, CompletionTextEdit, DocumentEdits,
    ExternalFormatterDescriptor, FormatterPipeline, HoverContent, HoverMarkupKind, HoverResult,
    LocationLink, LspCommand, LspFeatureClient, LspFeatureRequest, ParameterInformation,
    PrepareRenameResult, ResourceOperation, SemanticToken, SemanticTokensOverlay,
    SignatureHelpResult, SignatureInformation, StampedFeatureResult, TextEdit, Utf8Position,
    Utf8Range, WorkspaceEdit, WorkspaceSymbolItem,
};
pub use fence::{FencedValue, RequestFence, RequestFenceTracker, RequestSlot, StaleField};
pub use framing::{MAX_BODY_BYTES, MAX_HEADER_BYTES, read_frame, write_frame};
pub use hover_nav::{
    DEFAULT_NAV_HISTORY_CAP, HOVER_DWELL_DURATION, HoverBlock, HoverCardModel, HoverDwellKey,
    HoverDwellTracker, HoverDwellTrigger, NavHistory, NavLocation, format_hover_card,
};
pub use hub::{
    CRASH_BACKOFF_MS, CrashDecision, DID_CHANGE_DEBOUNCE_MS, DID_CHANGE_FULL_FALLBACK_EDITS,
    DidChangeCoalescer, HubEntry, IDLE_SHUTDOWN_SECS, LspHub, LspHubKey, LspLifecycleState,
    MAX_CRASH_RETRIES, SHUTDOWN_TIMEOUT_MS, ServerCapabilitiesSummary, SyncFlushMode,
    TextDocumentSyncKind, parse_capabilities_summary,
};
pub use inlay_hints::{
    InlayHintItem, InlayHintKind, MAX_INLAY_HINTS, decode_inlay_hints, hints_for_line,
};
pub use kode_core::services::{CancellationToken, DocumentId, RequestId};
pub use mock_server::MockLspServer;
pub use position::{PositionCodec, PositionEncodingKind, PositionError};
pub use protocol::{
    CancelRequestParams, DiagnosticsParams, DidChangeIncrementalParams, DidChangeParams,
    DidCloseParams, DidOpenParams, DidSaveParams, JsonRpcError, JsonRpcMessage,
    JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, LspDocumentId, LspPosition, LspRange,
    RpcId, TextDocumentContentChangeEvent,
};
pub use session::{LspRequest, LspSession, StampedDiagnostics, StampedResponse};
pub use stamp::AnalysisStamp;
pub use status_pill::{LspPillInput, LspPillKind, LspStatusPill};
pub use sync::{
    MAX_SYNC_BYTES, MAX_SYNC_LINES, SyncEligibility, SyncEligibilityPolicy, SyncIneligibilityReason,
};
pub use ticket::RequestTicket;
pub use transport::{
    ChannelPeer, ChannelTransport, LspTransport, StdioTransport, build_lsp_command,
    build_windows_cmd_line,
};
pub use workspace_sync::{LspDocumentSnapshot, LspWorkspaceSync};

#[cfg(test)]
mod tests;
