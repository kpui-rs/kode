// @author kongweiguang
#![deny(unsafe_code)]

//! Independent cancellable LSP interaction slots with wake-driven completion delivery.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use kode_lsp::{
    CancellationToken, LspDocumentSnapshot, LspFeatureClient, LspSession, NavLocation, Utf8Position,
};

use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::i18n::{tr, tr_args};
use kode_core::i18n::ArgValue;

use super::super::LspIntegration;
#[cfg(test)]
#[path = "async_navigation/tests.rs"]
mod tests;
use super::{format_lsp_error, location_link_to_nav};

const QUERY_TIMEOUT: Duration = Duration::from_secs(6);

/// Distinguishes pointer documentation from explicit navigation work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InteractionSlot {
    Hover,
    Navigation,
}

/// Selects the precise LSP navigation method, without fallback to another method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavigationKind {
    Definition,
    TypeDefinition,
    Implementation,
    References,
}

/// Keeps a session allocation alive so a replacement can never reuse its fence identity.
#[derive(Clone, Debug)]
pub(crate) struct SessionIdentity(pub(crate) Arc<LspSession>);

impl PartialEq for SessionIdentity {
    /// Compares session instances rather than their potentially reused generation numbers.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SessionIdentity {}

/// Live editor identity shared by all requests from one view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InteractionContext {
    pub(crate) workspace_gen: u64,
    pub(crate) server_gen: u64,
    pub(crate) session_identity: SessionIdentity,
    pub(crate) uri: String,
    pub(crate) doc_version: u64,
    pub(crate) editor_view_id: u64,
}

/// Every response carries the complete identity captured when its slot was dispatched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InteractionFence {
    pub(crate) request_id: u64,
    pub(crate) slot: InteractionSlot,
    pub(crate) context: InteractionContext,
    pub(crate) symbol_offset: u64,
    pub(crate) pointer_hover_gen: u64,
    pub(crate) anchor: Option<(i32, i32)>,
}

/// A navigation target and its bounded source preview, prepared on the worker.
#[derive(Clone, Debug)]
pub(crate) struct NavigationTarget {
    pub(crate) location: NavLocation,
    pub(crate) preview: String,
}

/// Maximum targets emitted in one streamed reference batch.
const REFERENCE_STREAM_BATCH: usize = 16;

/// A decoded response, produced entirely on the background worker.
#[derive(Debug)]
pub(crate) enum InteractionValue {
    Hover(Option<kode_lsp::HoverCardModel>),
    Navigation(NavigationKind, Vec<NavigationTarget>),
    /// Progressive reference targets; the final flag marks the last batch.
    NavigationStream(NavigationKind, Vec<NavigationTarget>, bool),
}

/// Cancellation and stale stamps are silent; other failures may be shown for explicit actions.
#[derive(Debug)]
pub(crate) enum QueryFailure {
    Stale,
    Failed(String),
}

/// A worker response and the fence that must be checked before applying it.
#[derive(Debug)]
pub(crate) struct InteractionCompletion {
    pub(crate) fence: InteractionFence,
    pub(crate) value: Result<InteractionValue, QueryFailure>,
}

#[derive(Debug)]
struct PendingSlot {
    fence: InteractionFence,
    cancellation: CancellationToken,
}

/// Tracks two slots independently; cancellation is a hint and the fence remains authoritative.
#[derive(Debug)]
pub(crate) struct AsyncNavigation {
    next_id: u64,
    hover: Option<PendingSlot>,
    nav: Option<PendingSlot>,
    sender: mpsc::Sender<InteractionCompletion>,
    receiver: mpsc::Receiver<InteractionCompletion>,
}

impl Default for AsyncNavigation {
    /// Creates independent slots sharing only the completion queue.
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            next_id: 1,
            hover: None,
            nav: None,
            sender,
            receiver,
        }
    }
}

impl Drop for AsyncNavigation {
    /// Signals outstanding workers when their owning workspace is discarded.
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl AsyncNavigation {
    /// Cancels only the requested slot, leaving the other slot untouched.
    pub(crate) fn cancel(&mut self, slot: InteractionSlot) {
        if let Some(pending) = self.slot_mut(slot).take() {
            pending.cancellation.cancel();
        }
    }

    /// Invalidates both slots when their shared server or workspace is discarded.
    pub(crate) fn cancel_all(&mut self) {
        self.cancel(InteractionSlot::Hover);
        self.cancel(InteractionSlot::Navigation);
    }

    /// Dispatches decoding and waiting to a worker and wakes the host after publishing a result.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "Request identity and worker inputs are independent; one worker dispatches both slots"
    )]
    pub(crate) fn start(
        &mut self,
        session: Arc<LspSession>,
        doc: LspDocumentSnapshot,
        context: InteractionContext,
        offset: u64,
        pointer_hover_gen: u64,
        anchor: Option<(i32, i32)>,
        position: Utf8Position,
        kind: Option<NavigationKind>,
        diags: Vec<kode_lsp::Diagnostic>,
        wake: Option<AsyncWakeHandle>,
    ) -> Result<InteractionFence, String> {
        let slot = if kind.is_some() {
            InteractionSlot::Navigation
        } else {
            InteractionSlot::Hover
        };
        self.cancel(slot);
        let request_id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| tr("dialog-lsp-request-id-exhausted"))?;
        let fence = InteractionFence {
            request_id,
            slot,
            context,
            symbol_offset: offset,
            pointer_hover_gen,
            anchor,
        };
        let cancellation = CancellationToken::default();
        let worker_token = cancellation.clone();
        let worker_fence = fence.clone();
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("kode-lsp-interaction".to_owned())
            .spawn(move || {
                let client = LspFeatureClient::new(session, QUERY_TIMEOUT);
                let request_token = worker_token.clone();
                let value = run_request(&client, &doc, position, kind, &diags, request_token);
                if let (
                    Ok(InteractionValue::Navigation(NavigationKind::References, targets)),
                    true,
                ) = (&value, targets_len(&value) > 1)
                {
                    let mut iter = targets.iter().cloned().peekable();
                    while !worker_token.is_cancelled() {
                        let chunk: Vec<NavigationTarget> =
                            iter.by_ref().take(REFERENCE_STREAM_BATCH).collect();
                        if chunk.is_empty() {
                            break;
                        }
                        let final_batch = iter.peek().is_none();
                        let _ = sender.send(InteractionCompletion {
                            fence: worker_fence.clone(),
                            value: Ok(InteractionValue::NavigationStream(
                                NavigationKind::References,
                                chunk,
                                final_batch,
                            )),
                        });
                        if let Some(wake) = &wake {
                            wake.notify();
                        }
                        if final_batch {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    return;
                }
                let _ = sender.send(InteractionCompletion {
                    fence: worker_fence,
                    value,
                });
                if let Some(wake) = wake {
                    wake.notify();
                }
            })
            .map_err(|error| {
                let detail = error.to_string();
                tr_args(
                    "dialog-lsp-worker-failed",
                    &[("detail", ArgValue::Str(&detail))],
                )
            })?;
        *self.slot_mut(slot) = Some(PendingSlot {
            fence: fence.clone(),
            cancellation,
        });
        Ok(fence)
    }

    /// Returns one completed response only if its complete slot fence is still current.
    pub(crate) fn next(&mut self) -> Option<InteractionCompletion> {
        while let Ok(completion) = self.receiver.try_recv() {
            let current = self.slot_mut(completion.fence.slot);
            if current
                .as_ref()
                .is_some_and(|pending| pending.fence == completion.fence)
            {
                let partial = matches!(
                    &completion.value,
                    Ok(InteractionValue::NavigationStream(_, _, false))
                );
                if !partial {
                    *current = None;
                }
                return Some(completion);
            }
        }
        None
    }

    /// Keeps hover and navigation cancellation domains physically separate.
    fn slot_mut(&mut self, slot: InteractionSlot) -> &mut Option<PendingSlot> {
        match slot {
            InteractionSlot::Hover => &mut self.hover,
            InteractionSlot::Navigation => &mut self.nav,
        }
    }
}

/// Builds interaction requests from the synchronized LSP session.
impl LspIntegration {
    /// Starts a fenced request using the active synchronized document snapshot.
    #[allow(
        clippy::too_many_arguments,
        reason = "The slot and captured editor identity are independent"
    )]
    pub(crate) fn start_interaction(
        &mut self,
        slots: &mut AsyncNavigation,
        workspace_gen: u64,
        editor_view_id: u64,
        symbol_offset: u64,
        pointer_hover_gen: u64,
        anchor: Option<(i32, i32)>,
        kind: Option<NavigationKind>,
    ) -> Result<InteractionFence, String> {
        if !self.is_external_running() {
            return Err(self
                .missing_server_hint()
                .unwrap_or_else(|| tr("dialog-lsp-no-server")));
        }
        self.flush_pending_sync()?;
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| tr("dialog-lsp-document-not-open"))?;
        let offset = usize::try_from(symbol_offset).map_err(|_| tr("dialog-lsp-invalid-offset"))?;
        if offset > doc.text().len() || !doc.text().is_char_boundary(offset) {
            return Err(tr("dialog-lsp-invalid-offset"));
        }
        let prefix = &doc.text()[..offset];
        let line = prefix.bytes().filter(|&byte| byte == b'\n').count();
        let col = prefix.rfind('\n').map_or(offset, |i| offset - i - 1);
        let context = InteractionContext {
            workspace_gen,
            server_gen: doc.stamp().server_generation,
            session_identity: SessionIdentity(Arc::clone(&self.session)),
            uri: doc.uri().to_owned(),
            doc_version: doc.stamp().revision,
            editor_view_id,
        };
        let diags = if kind.is_none() { self.active_raw_diagnostics() } else { Vec::new() };
        slots.start(
            Arc::clone(&self.session),
            doc,
            context,
            symbol_offset,
            pointer_hover_gen,
            anchor,
            Utf8Position::new(line, col),
            kind,
            diags,
            self.wake.clone(),
        )
    }

    /// Captures the session identity to compare with the current workbench view at delivery.
    pub(crate) fn interaction_context(
        &self,
        workspace_gen: u64,
        editor_view_id: u64,
        document_id: u64,
        document_version: u64,
    ) -> Option<InteractionContext> {
        let stamp = self.active_stamp?;
        if stamp.document_id.raw() != document_id || stamp.revision != document_version {
            return None;
        }
        let doc = self.tracked.get(&stamp.document_id)?;
        Some(InteractionContext {
            workspace_gen,
            server_gen: self.session.server_generation(),
            session_identity: SessionIdentity(Arc::clone(&self.session)),
            uri: doc.uri.clone(),
            doc_version: stamp.revision,
            editor_view_id,
        })
    }
}

/// Returns the target count only when a reference result carries multiple locations.
fn targets_len(value: &Result<InteractionValue, QueryFailure>) -> usize {
    match value {
        Ok(InteractionValue::Navigation(NavigationKind::References, targets)) => targets.len(),
        _ => 0,
    }
}

/// Reads only a bounded prefix of an unopened target to prepare a concise picker preview.
fn target_preview(doc: &LspDocumentSnapshot, link: &kode_lsp::LocationLink) -> String {
    use std::io::{BufRead, Read};
    let line = link.target_selection_range().start().line();
    let source = doc
        .text_for_uri(link.target_uri())
        .map(str::to_owned)
        .or_else(|| {
            let path = super::uri_to_display_path(link.target_uri());
            let file = std::fs::File::open(path).ok()?;
            let mut source = String::new();
            file.take(kode_lsp::MAX_SYNC_BYTES as u64)
                .read_to_string(&mut source)
                .ok()?;
            Some(source)
        });
    source
        .and_then(|text| text.as_bytes().lines().nth(line).and_then(Result::ok))
        .map(|line| line.trim().chars().take(100).collect())
        .unwrap_or_default()
}

/// Keeps normal cancellation and stamp invalidation out of user-facing notices.
pub(super) fn query_failure(error: kode_lsp::LspError) -> QueryFailure {
    match error {
        kode_lsp::LspError::Cancelled
        | kode_lsp::LspError::StaleResponseDropped
        | kode_lsp::LspError::StampMismatch => QueryFailure::Stale,
        other => QueryFailure::Failed(format_lsp_error(&other)),
    }
}

const CONTENT_MODIFIED_CODE: i64 = -32801;
const CONTENT_MODIFIED_BACKOFF_MS: [u64; 6] = [120, 220, 350, 500, 700, 900];

/// Retries an LSP request transiently on JSON-RPC `-32801` (`content modified`).
pub(in crate::workbench_app::lsp) fn retry_on_content_modified<T>(
    cancellation: &CancellationToken,
    mut attempt: impl FnMut() -> Result<T, kode_lsp::LspError>,
) -> Result<T, kode_lsp::LspError> {
    let mut backoff = CONTENT_MODIFIED_BACKOFF_MS.iter().copied();
    loop {
        let result = attempt();
        match &result {
            Err(kode_lsp::LspError::ServerResponse {
                code: CONTENT_MODIFIED_CODE,
                ..
            }) => {
                let Some(delay_ms) = backoff.next() else {
                    return result;
                };
                if cancellation.is_cancelled() {
                    return Err(kode_lsp::LspError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(delay_ms));
            }
            _ => return result,
        }
    }
}

/// Performs one typed query away from the UI thread and checks its server/document stamp.
fn run_request(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    position: Utf8Position,
    kind: Option<NavigationKind>,
    diags: &[kode_lsp::Diagnostic],
    cancellation: CancellationToken,
) -> Result<InteractionValue, QueryFailure> {
    if let Some(kind) = kind {
        let links = retry_on_content_modified(&cancellation, || {
            let mut request = match kind {
                NavigationKind::Definition => client.definition(doc, position, cancellation.clone()),
                NavigationKind::TypeDefinition => {
                    client.type_definition(doc, position, cancellation.clone())
                }
                NavigationKind::Implementation => {
                    client.implementation(doc, position, cancellation.clone())
                }
                NavigationKind::References => {
                    client.references(doc, position, true, cancellation.clone())
                }
            }?;
            request
                .recv_timeout(QUERY_TIMEOUT)?
                .into_value_for(doc.stamp())
        })
        .map_err(query_failure)?;
        let targets = links
            .iter()
            .map(|link| NavigationTarget {
                location: location_link_to_nav(link),
                preview: target_preview(doc, link),
            })
            .collect();
        Ok(InteractionValue::Navigation(kind, targets))
    } else {
        let hover = retry_on_content_modified(&cancellation, || {
            client
                .hover(doc, position, cancellation.clone())?
                .recv_timeout(QUERY_TIMEOUT)?
                .into_value_for(doc.stamp())
        })
        .map_err(query_failure)?;
        let matching = crate::workbench_app::lsp::sync::hover_query::filter_lsp_diagnostics_at_pos(diags, position);
        let card = kode_lsp::format_hover_card(Some(&hover), &matching)
            .map(crate::workbench_app::lsp_bridge::intelligence::sanitize_hover_card)
            .filter(|model| !model.blocks.is_empty());
        Ok(InteractionValue::Hover(card))
    }
}
