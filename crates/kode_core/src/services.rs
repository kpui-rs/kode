// @author kongweiguang
#![deny(unsafe_code)]

//! Frozen host service contracts shared by built-in and extension providers.

pub mod audit;
pub mod command;
pub mod context;
pub mod contribution;
pub mod decoration;
pub mod diagnostic;
pub mod document;
pub mod edit;
pub mod grant;
pub mod identity;
pub mod input;
pub mod language;
pub mod os;
pub mod process;
pub mod session;
pub mod spec_chunk;
pub mod spec_vectors;
pub mod task;
pub mod tasks_json;
pub mod tasks_json_runner;
pub mod workspace_uri;

pub use audit::{AuditAction, AuditOutcome, ExtensionAuditEvent};
pub use command::{
    CommandCallback, CommandContext, CommandDefinition, CommandExecutionError, CommandMetadata,
    CommandOwnerLease, CommandRegistry, CommandRegistryError,
};
pub use context::{
    ContextKey, ContextKeyService, ContextPredicate, ContextValue, ContextValueType, equals,
};
pub use contribution::{
    Contribution, ContributionError, ContributionKind, ContributionRegistry, ContributionSnapshot,
    ContributionTrust,
};
pub use decoration::{DecorationBatch, DecorationError, DecorationProvider, DecorationSpan};
pub use diagnostic::{
    Diagnostic, DiagnosticError, DiagnosticPublisher, DiagnosticSet, DiagnosticStamp,
};
pub use document::{
    CloseBlocker, CloseBlockerCategory, CloseNegotiationReport, DocumentEntry, DocumentRegistry,
    DocumentRegistryError, DocumentSnapshot, OpenDocument, ResourceId, ResourceKey,
    SaveAbortReason, SaveStatus, SaveStatusRecord, Utf8Slice, Utf8SliceError, ViewEntry, ViewId,
};
pub use edit::{EditError, EditOutcome, EditRequestLedger, EditTransaction, TextEdit};
pub use grant::{
    ExtensionGrantIdentity, ExtensionGrantSet, GrantBoundary, GrantCapability, GrantError,
    GrantState,
};
pub use identity::{CommandId, DocumentId, ExtensionId, OwnerId, RequestId};
pub use input::{InputDisposition, InputEvent, InputInterceptor};
pub use language::{
    AnalysisStamp, CancellationToken, LanguageError, LanguageProvider, LanguageResult,
};
pub use os::{generate_recovery_entropy, trash_path};
pub use process::{
    ProcessError, ProcessHandle, ProcessPolicy, ProcessSpec, ProcessSupervisor, RestartBudget,
};
pub use session::{
    ExtensionQuotas, ExtensionSession, ExtensionSessionError, ExtensionSessionState,
};
pub use spec_chunk::{
    SPEC_ACTION_RECORD_BYTES, SPEC_FLAG_FULL_SNAPSHOT, SPEC_FLAG_RESERVED_V2_DELTA,
    SPEC_HEADER_BYTES, SPEC_MAX_ACTIONS, SPEC_MAX_DEPTH, SPEC_MAX_FRAME_BYTES, SPEC_MAX_NODES,
    SPEC_MAX_STRING_BYTES, SPEC_NODE_RECORD_BYTES, SpecActionRecordV1, SpecChunkError,
    SpecChunkHeader, SpecNodeRecordV1, SpecValidationPolicy, ValidatedSpecChunk,
    validate_spec_chunk,
};
pub use task::{TaskDescriptor, TaskError, TaskProvider, WorkspaceTrust};
pub use workspace_uri::{WorkspaceUri, WorkspaceUriError};
