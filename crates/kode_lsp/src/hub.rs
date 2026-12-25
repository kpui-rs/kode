// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-window shared [`LspHub`], lifecycle state machine, capability summary, and coalescer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kode_core::services::WorkspaceTrust;
use serde_json::Value;

use crate::discovery::{DiscoveredServer, LspLaunchDecision, LspTrustGate, LspTrustPrompt};

/// Idle duration (seconds) after all document references close before graceful shutdown.
pub const IDLE_SHUTDOWN_SECS: u64 = 120;
/// Timeout (ms) waiting for graceful `shutdown -> exit` response.
pub const SHUTDOWN_TIMEOUT_MS: u64 = 1_500;
/// Coalescing debounce window (ms) for incremental `didChange` notifications.
pub const DID_CHANGE_DEBOUNCE_MS: u64 = 100;
/// Edit count threshold above which `didChange` falls back to a single `Full` sync.
pub const DID_CHANGE_FULL_FALLBACK_EDITS: usize = 500;
/// Exponential backoff schedule (ms) for crashing LSP server restarts (max 3 retries).
pub const CRASH_BACKOFF_MS: [u64; 3] = [1_000, 2_000, 5_000];
/// Maximum automatic restart attempts before transitioning to `Failed`.
pub const MAX_CRASH_RETRIES: usize = 3;

/// Deterministic pooling key ensuring identical workspaces share one server instance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LspHubKey {
    /// Canonicalized workspace root path.
    pub canonical_root: PathBuf,
    /// Server executable path or program name.
    pub program: String,
    /// Exact argument list passed without shell interpolation.
    pub args: Vec<String>,
    /// Deterministic FNV-1a hash of `initializationOptions`.
    pub init_options_hash: u64,
    /// Deterministic FNV-1a hash of environment overrides.
    pub env_hash: u64,
}

impl LspHubKey {
    /// Builds a hub key from server metadata and optional serialized options/env blobs.
    #[must_use]
    pub fn new(
        canonical_root: PathBuf,
        program: impl Into<String>,
        args: Vec<String>,
        init_options_json: &str,
        env_pairs: &str,
    ) -> Self {
        Self {
            canonical_root,
            program: program.into(),
            args,
            init_options_hash: fnv1a_64(init_options_json.as_bytes()),
            env_hash: fnv1a_64(env_pairs.as_bytes()),
        }
    }
}

/// Server lifecycle state machine matching `kode/09` §5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LspLifecycleState {
    /// Discovered or registered, handshake not started.
    Uninitialized,
    /// Blocked pending explicit user Workspace Trust authorization.
    AwaitingTrust,
    /// `initialize` sent, awaiting `ServerCapabilities` and `initialized` ack.
    Initializing,
    /// Handshake complete; ready for document sync and feature requests.
    Ready,
    /// Server exited unexpectedly; waiting for exponential backoff restart.
    Restarting {
        /// 1-based restart attempt index (`1..=3`).
        attempt: usize,
    },
    /// Exhausted crash retries or failed handshake.
    Failed {
        /// Diagnostic failure description.
        reason: String,
    },
    /// Graceful `shutdown -> exit` in progress or completed.
    ShuttingDown,
}

/// Negotiated document synchronization mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextDocumentSyncKind {
    /// Server disables document sync.
    None,
    /// Full document content sent on every change.
    Full,
    /// Incremental UTF-16 ranged edits (preferred).
    Incremental,
}

/// Compact summary parsed from LSP `InitializeResult.capabilities`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCapabilitiesSummary {
    /// Preferred document sync mode (`Incremental` when advertised as `2`).
    pub sync_kind: TextDocumentSyncKind,
    /// Trigger characters for `textDocument/completion`.
    pub completion_triggers: Vec<char>,
    /// Trigger characters for `textDocument/signatureHelp`.
    pub signature_triggers: Vec<char>,
    /// Whether `textDocument/foldingRange` is supported.
    pub supports_folding_range: bool,
    /// Whether `textDocument/inlayHint` is supported.
    pub supports_inlay_hints: bool,
    /// Whether `textDocument/diagnostic` pull diagnostics are supported.
    pub supports_pull_diagnostics: bool,
    /// Whether `textDocument/prepareRename` is supported.
    pub supports_rename_prepare: bool,
    /// Whether `textDocument/formatting` is supported.
    pub supports_document_formatting: bool,
    /// Whether `textDocument/hover` is supported.
    pub supports_hover: bool,
    /// Whether `textDocument/definition` is supported.
    pub supports_definition: bool,
    /// Whether `textDocument/typeDefinition` is supported.
    pub supports_type_definition: bool,
    /// Whether `textDocument/implementation` is supported.
    pub supports_implementation: bool,
    /// Whether `textDocument/references` is supported.
    pub supports_references: bool,
    /// Whether `textDocument/codeAction` is supported.
    pub supports_code_action: bool,
    /// Whether `textDocument/documentSymbol` is supported.
    pub supports_document_symbol: bool,
    /// Whether `workspace/symbol` is supported.
    pub supports_workspace_symbol: bool,
    /// Whether `textDocument/semanticTokens` is supported.
    pub supports_semantic_tokens: bool,
}

/// Parses an LSP `capabilities` JSON object into a compact [`ServerCapabilitiesSummary`].
#[must_use]
pub fn parse_capabilities_summary(caps: &Value) -> ServerCapabilitiesSummary {
    let sync_kind = match caps.get("textDocumentSync") {
        Some(Value::Number(n)) => sync_kind_from_u64(n.as_u64().unwrap_or(1)),
        Some(Value::Object(obj)) => obj
            .get("change")
            .and_then(Value::as_u64)
            .map_or(TextDocumentSyncKind::Full, sync_kind_from_u64),
        _ => TextDocumentSyncKind::None,
    };
    let completion_triggers = caps
        .get("completionProvider")
        .and_then(|v| v.get("triggerCharacters"))
        .map(parse_trigger_chars)
        .unwrap_or_default();
    let signature_triggers = caps
        .get("signatureHelpProvider")
        .and_then(|v| v.get("triggerCharacters"))
        .map(parse_trigger_chars)
        .unwrap_or_default();
    let supports_rename_prepare = caps
        .get("renameProvider")
        .and_then(|v| v.get("prepareProvider"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    ServerCapabilitiesSummary {
        sync_kind,
        completion_triggers,
        signature_triggers,
        supports_folding_range: is_provider_enabled(caps.get("foldingRangeProvider")),
        supports_inlay_hints: is_provider_enabled(caps.get("inlayHintProvider")),
        supports_pull_diagnostics: is_provider_enabled(caps.get("diagnosticProvider")),
        supports_rename_prepare,
        supports_document_formatting: is_provider_enabled(caps.get("documentFormattingProvider")),
        supports_hover: is_provider_enabled(caps.get("hoverProvider")),
        supports_definition: is_provider_enabled(caps.get("definitionProvider")),
        supports_type_definition: is_provider_enabled(caps.get("typeDefinitionProvider")),
        supports_implementation: is_provider_enabled(caps.get("implementationProvider")),
        supports_references: is_provider_enabled(caps.get("referencesProvider")),
        supports_code_action: is_provider_enabled(caps.get("codeActionProvider")),
        supports_document_symbol: is_provider_enabled(caps.get("documentSymbolProvider")),
        supports_workspace_symbol: is_provider_enabled(caps.get("workspaceSymbolProvider")),
        supports_semantic_tokens: is_provider_enabled(caps.get("semanticTokensProvider")),
    }
}

/// Decision returned after a server transport crashes unexpectedly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrashDecision {
    /// Restart after `delay` (replaying all open `didOpen` documents).
    RetryAfter {
        /// 1-based attempt number (`1..=3`).
        attempt: usize,
        /// Exponential backoff duration (`1s`, `2s`, or `5s`).
        delay: Duration,
    },
    /// Maximum automatic restarts exhausted; transition to `Failed`.
    Exhausted,
}

/// Outcome returned when acquiring a pooled server entry through [`LspHub`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubAcquireOutcome {
    /// Server slot acquired or reused cleanly.
    Acquired(LspHubKey),
    /// Refused because the workspace is untrusted.
    BlockedUntrusted(LspTrustPrompt),
    /// Refused pending explicit per-binary user consent.
    NeedsConsent(LspTrustPrompt),
}

/// Pooled server entry metadata tracked inside [`LspHub`].
#[derive(Clone, Debug)]
pub struct HubEntry {
    /// Lifecycle state.
    pub state: LspLifecycleState,
    /// Active open document / window reference count.
    pub ref_count: usize,
    /// Timestamp when `ref_count` reached `0` (for `IDLE_SHUTDOWN_SECS` eviction).
    pub idle_since: Option<Instant>,
    /// Crash retry attempts consumed so far.
    pub crash_attempts: usize,
    /// Negotiated server capabilities once `Ready`.
    pub capabilities: Option<ServerCapabilitiesSummary>,
}

/// Cross-window shared pool managing server reuse, trust gating, backoff, and idle eviction.
#[derive(Debug, Default)]
pub struct LspHub {
    entries: HashMap<LspHubKey, HubEntry>,
    trust_gate: LspTrustGate,
}

impl LspHub {
    /// Creates an empty hub with a strict default-deny trust gate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a mutable reference to the hub's [`LspTrustGate`].
    pub fn trust_gate_mut(&mut self) -> &mut LspTrustGate {
        &mut self.trust_gate
    }

    /// Authorizes via trust gate and acquires/reuses a pooled server entry for `server`.
    pub fn acquire_with_trust(
        &mut self,
        server: &DiscoveredServer,
        workspace_root: &Path,
        trust: WorkspaceTrust,
        init_options_json: &str,
        env_pairs: &str,
    ) -> HubAcquireOutcome {
        self.trust_gate.set_trust(trust);
        match self.trust_gate.authorize_spawn(server, workspace_root) {
            LspLaunchDecision::WorkspaceUntrusted(prompt) => {
                HubAcquireOutcome::BlockedUntrusted(prompt)
            }
            LspLaunchDecision::NeedsConsent(prompt) => HubAcquireOutcome::NeedsConsent(prompt),
            LspLaunchDecision::Allowed(_) => {
                let key = LspHubKey::new(
                    workspace_root.to_path_buf(),
                    server.resolved_path.to_string_lossy().into_owned(),
                    server.args.clone(),
                    init_options_json,
                    env_pairs,
                );
                let entry = self.entries.entry(key.clone()).or_insert(HubEntry {
                    state: LspLifecycleState::Uninitialized,
                    ref_count: 0,
                    idle_since: None,
                    crash_attempts: 0,
                    capabilities: None,
                });
                entry.ref_count = entry.ref_count.saturating_add(1);
                entry.idle_since = None;
                HubAcquireOutcome::Acquired(key)
            }
        }
    }

    /// Releases one reference; marks the server idle when `ref_count` drops to zero.
    pub fn release(&mut self, key: &LspHubKey, now: Instant) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.ref_count = entry.ref_count.saturating_sub(1);
            if entry.ref_count == 0 {
                entry.idle_since = Some(now);
            }
        }
    }

    /// Returns keys that have been idle for at least `IDLE_SHUTDOWN_SECS` and removes them.
    pub fn evict_idle(&mut self, now: Instant) -> Vec<LspHubKey> {
        let limit = Duration::from_secs(IDLE_SHUTDOWN_SECS);
        let expired: Vec<LspHubKey> = self
            .entries
            .iter()
            .filter(|(_, e)| {
                e.ref_count == 0
                    && e.idle_since
                        .is_some_and(|since| now.saturating_duration_since(since) >= limit)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in &expired {
            self.entries.remove(key);
        }
        expired
    }

    /// Records a transport crash and returns the exponential backoff retry decision.
    pub fn record_crash(&mut self, key: &LspHubKey) -> CrashDecision {
        let Some(entry) = self.entries.get_mut(key) else {
            return CrashDecision::Exhausted;
        };
        if entry.crash_attempts >= MAX_CRASH_RETRIES {
            entry.state = LspLifecycleState::Failed {
                reason: String::from("LSP server exceeded maximum crash restarts"),
            };
            return CrashDecision::Exhausted;
        }
        let delay = Duration::from_millis(CRASH_BACKOFF_MS[entry.crash_attempts]);
        entry.crash_attempts += 1;
        entry.state = LspLifecycleState::Restarting {
            attempt: entry.crash_attempts,
        };
        CrashDecision::RetryAfter {
            attempt: entry.crash_attempts,
            delay,
        }
    }

    /// Borrows a pooled entry by key.
    #[must_use]
    pub fn entry(&self, key: &LspHubKey) -> Option<&HubEntry> {
        self.entries.get(key)
    }

    /// Returns the number of pooled server instances currently registered.
    #[must_use]
    pub fn instance_count(&self) -> usize {
        self.entries.len()
    }
}

/// Coalesces rapid `didChange` edits into `100ms` batches with a `> 500` edit `Full` fallback.
#[derive(Clone, Debug, Default)]
pub struct DidChangeCoalescer {
    first_dirty_at: Option<Instant>,
    pending_edit_count: usize,
}

/// Flush mode selected by [`DidChangeCoalescer::poll_flush`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncFlushMode {
    /// Emit batched incremental UTF-16 range edits.
    Incremental,
    /// Edit volume exceeded `DID_CHANGE_FULL_FALLBACK_EDITS`; send full text instead.
    FullFallback,
}

impl DidChangeCoalescer {
    /// Records `edit_count` pending edits arriving at `now`.
    pub fn record_edits(&mut self, now: Instant, edit_count: usize) {
        if self.first_dirty_at.is_none() {
            self.first_dirty_at = Some(now);
        }
        self.pending_edit_count = self.pending_edit_count.saturating_add(edit_count);
    }

    /// Returns the flush mode once `DID_CHANGE_DEBOUNCE_MS` (`100ms`) has elapsed.
    pub fn poll_flush(&mut self, now: Instant) -> Option<SyncFlushMode> {
        let since = self.first_dirty_at?;
        if now.saturating_duration_since(since) < Duration::from_millis(DID_CHANGE_DEBOUNCE_MS) {
            return None;
        }
        let mode = if self.pending_edit_count > DID_CHANGE_FULL_FALLBACK_EDITS {
            SyncFlushMode::FullFallback
        } else {
            SyncFlushMode::Incremental
        };
        self.first_dirty_at = None;
        self.pending_edit_count = 0;
        Some(mode)
    }
}

const fn sync_kind_from_u64(raw: u64) -> TextDocumentSyncKind {
    match raw {
        0 => TextDocumentSyncKind::None,
        2 => TextDocumentSyncKind::Incremental,
        _ => TextDocumentSyncKind::Full,
    }
}

fn is_provider_enabled(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(enabled)) => *enabled,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

fn parse_trigger_chars(value: &Value) -> Vec<char> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter_map(|s| s.chars().next())
                .collect()
        })
        .unwrap_or_default()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
