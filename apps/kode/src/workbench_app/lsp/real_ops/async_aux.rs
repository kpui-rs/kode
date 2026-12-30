// @author kongweiguang
#![deny(unsafe_code)]

//! Background execution of completion, documentation, edits, and symbol queries.

use std::collections::BTreeMap;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use kode_lsp::{
    CancellationToken, CompletionEditItem, CompletionItem, LspCommand, LspDocumentSnapshot,
    LspFeatureClient, LspFeatureRequest, LspSession, SignatureHelpResult, TextEdit, Utf8Position,
    Utf8Range,
};

use super::super::LspIntegration;
use super::async_navigation::{InteractionContext, QueryFailure, SessionIdentity, query_failure};
use super::{
    CodeActionEntry, PendingRenamePlan, WorkspaceSymbolEntry, adapt_completion_item,
    uri_to_display_path,
};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::i18n::{tr, tr_args};
use kode_core::i18n::ArgValue;

const QUERY_TIMEOUT: Duration = Duration::from_secs(6);

/// Independent supersession domains for non-navigation editor requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AuxSlot {
    Completion,
    CompletionResolve,
    QuickHover,
    Signature,
    Rename,
    Formatting,
    CodeActions,
    ExecuteCommand,
    WorkspaceSymbols,
}

/// A requested operation and any user input that must remain bound to its response.
#[derive(Clone, Debug)]
pub(crate) enum AuxRequest {
    Completion,
    #[allow(dead_code, reason = "Gate 3 wiring: lazy completionItem/resolve on row move")]
    CompletionResolve {
        index: usize,
        item: Arc<CompletionItem>,
    },
    QuickHover,
    Signature,
    Rename {
        symbol: String,
        new_name: String,
        apply: bool,
    },
    Formatting { tab_size: u32, insert_spaces: bool },
    RangeFormatting { range: Utf8Range, tab_size: u32, insert_spaces: bool },
    CodeActions,
    ExecuteCommand(LspCommand),
    WorkspaceSymbols(String),
}

impl AuxRequest {
    /// Maps each operation to its own supersession domain.
    const fn slot(&self) -> AuxSlot {
        match self {
            Self::Completion => AuxSlot::Completion,
            Self::CompletionResolve { .. } => AuxSlot::CompletionResolve,
            Self::QuickHover => AuxSlot::QuickHover,
            Self::Signature => AuxSlot::Signature,
            Self::Rename { .. } => AuxSlot::Rename,
            Self::Formatting { .. } | Self::RangeFormatting { .. } => AuxSlot::Formatting,
            Self::CodeActions => AuxSlot::CodeActions,
            Self::ExecuteCommand(_) => AuxSlot::ExecuteCommand,
            Self::WorkspaceSymbols(_) => AuxSlot::WorkspaceSymbols,
        }
    }
}

/// Decoded worker results remain associated with the exact request that produced them.
#[derive(Debug)]
pub(crate) enum AuxValue {
    Completion(Vec<CompletionEditItem>),
    #[allow(dead_code, reason = "Gate 3 wiring: lazy completionItem/resolve on row move")]
    CompletionResolve {
        index: usize,
        documentation: Option<kode_lsp::HoverContent>,
    },
    QuickHover(Option<kode_lsp::HoverCardModel>),
    Signature(SignatureHelpResult),
    Rename {
        symbol: String,
        new_name: String,
        apply: bool,
        plan: PendingRenamePlan,
    },
    Formatting {
        revision: u64,
        edits: Vec<TextEdit>,
    },
    CodeActionsWithCommands {
        items: Vec<CodeActionEntry>,
        commands: Vec<Option<LspCommand>>,
    },
    CommandExecuted {
        title: String,
    },
    WorkspaceSymbols {
        query: String,
        items: Vec<WorkspaceSymbolEntry>,
    },
}

/// A completion is applied only after the workbench verifies its captured identity.
#[derive(Debug)]
pub(crate) struct AuxCompletion {
    pub(crate) context: InteractionContext,
    pub(crate) symbol_offset: u64,
    pub(crate) pointer_hover_gen: u64,
    pub(crate) value: Result<AuxValue, QueryFailure>,
    pub(crate) slot: AuxSlot,
    request_id: u64,
}

#[derive(Debug)]
struct Pending {
    id: u64,
    cancel: CancellationToken,
}

/// Owns independent cancellable auxiliary slots and a wake-driven completion queue.
#[derive(Debug)]
pub(crate) struct AsyncAux {
    next_id: u64,
    pending: BTreeMap<AuxSlot, Pending>,
    sender: mpsc::Sender<AuxCompletion>,
    receiver: mpsc::Receiver<AuxCompletion>,
}

impl Default for AsyncAux {
    /// Creates empty slots with a private completion channel.
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            next_id: 1,
            pending: BTreeMap::new(),
            sender,
            receiver,
        }
    }
}

impl Drop for AsyncAux {
    /// Signals outstanding workers when their owning workspace is discarded.
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl AsyncAux {
    /// Cancels outstanding work when its server or workspace is replaced.
    pub(crate) fn cancel_all(&mut self) {
        for (_, pending) in std::mem::take(&mut self.pending) {
            pending.cancel.cancel();
        }
    }

    /// Starts a worker and cancels only an older request from the same feature slot.
    #[allow(
        clippy::too_many_arguments,
        reason = "Worker context, snapshot, and operation are independent"
    )]
    fn start(
        &mut self,
        session: Arc<LspSession>,
        doc: LspDocumentSnapshot,
        context: InteractionContext,
        offset: u64,
        hover_gen: u64,
        position: Utf8Position,
        request: AuxRequest,
        diags: Vec<kode_lsp::Diagnostic>,
        wake: Option<AsyncWakeHandle>,
    ) -> Result<(), String> {
        let slot = request.slot();
        if let Some(old) = self.pending.remove(&slot) {
            old.cancel.cancel();
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| tr("dialog-lsp-request-id-exhausted"))?;
        let cancel = CancellationToken::default();
        let worker_cancel = cancel.clone();
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("kode-lsp-query".to_owned())
            .spawn(move || {
                let client = LspFeatureClient::new(session, QUERY_TIMEOUT);
                let value = run(&client, &doc, position, request, &diags, worker_cancel);
                let _ = sender.send(AuxCompletion {
                    context,
                    symbol_offset: offset,
                    pointer_hover_gen: hover_gen,
                    value,
                    slot,
                    request_id: id,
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
        self.pending.insert(slot, Pending { id, cancel });
        Ok(())
    }

    /// Discards superseded worker responses before exposing them to the UI.
    pub(crate) fn next(&mut self) -> Option<AuxCompletion> {
        while let Ok(value) = self.receiver.try_recv() {
            if self
                .pending
                .get(&value.slot)
                .is_some_and(|pending| pending.id == value.request_id)
            {
                self.pending.remove(&value.slot);
                return Some(value);
            }
        }
        None
    }
}

impl LspIntegration {
    /// Captures an immutable document snapshot before dispatching a background query.
    #[allow(
        clippy::too_many_arguments,
        reason = "The slot and captured editor identity are independent"
    )]
    pub(crate) fn start_aux(
        &mut self,
        slots: &mut AsyncAux,
        workspace_gen: u64,
        view_id: u64,
        offset: u64,
        hover_gen: u64,
        request: AuxRequest,
    ) -> Result<(), String> {
        if !self.is_external_running() {
            return Err(self
                .missing_server_hint()
                .unwrap_or_else(|| tr("dialog-lsp-no-server")));
        }
        self.flush_pending_sync()?;
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| tr("dialog-lsp-document-not-open"))?;
        let byte = usize::try_from(offset).map_err(|_| tr("dialog-lsp-invalid-offset"))?;
        if byte > doc.text().len() || !doc.text().is_char_boundary(byte) {
            return Err(tr("dialog-lsp-invalid-offset"));
        }
        let prefix = &doc.text()[..byte];
        let position = Utf8Position::new(
            prefix.bytes().filter(|&b| b == b'\n').count(),
            prefix.rfind('\n').map_or(byte, |i| byte - i - 1),
        );
        let context = InteractionContext {
            workspace_gen,
            server_gen: doc.stamp().server_generation,
            session_identity: SessionIdentity(Arc::clone(&self.session)),
            uri: doc.uri().to_owned(),
            doc_version: doc.stamp().revision,
            editor_view_id: view_id,
        };
        let diags = if matches!(request, AuxRequest::CodeActions) {
            self.active_diagnostics_at(position.line(), position.character())
        } else {
            Vec::new()
        };
        slots.start(
            Arc::clone(&self.session),
            doc,
            context,
            offset,
            hover_gen,
            position,
            request,
            diags,
            self.wake.clone(),
        )
    }
}

/// Waits for a typed request solely on a background worker and rechecks its analysis stamp.
fn receive<T>(
    mut request: LspFeatureRequest<T>,
    doc: &LspDocumentSnapshot,
) -> Result<T, QueryFailure> {
    request
        .recv_timeout(QUERY_TIMEOUT)
        .map_err(query_failure)?
        .into_value_for(doc.stamp())
        .map_err(query_failure)
}

/// Decodes bounded code actions (edits + optional `workspace/executeCommand`) on the worker.
fn query_code_actions(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    pos: Utf8Position,
    diags: &[kode_lsp::Diagnostic],
    cancel: CancellationToken,
) -> Result<AuxValue, QueryFailure> {
    let range = Utf8Range::new(pos, pos).map_err(query_failure)?;
    let refs: Vec<&kode_lsp::Diagnostic> = diags.iter().collect();
    let req = client
        .code_actions_for_diagnostics(doc, range, &refs, cancel)
        .map_err(query_failure)?;
    let mut items = Vec::new();
    let mut commands = Vec::new();
    for action in receive(req, doc)?.into_iter().take(24) {
        let plan = action.edit().map(|edit| PendingRenamePlan {
            files: edit
                .documents()
                .iter()
                .map(|d| (uri_to_display_path(d.uri()), d.edits().to_vec()))
                .collect(),
        });
        commands.push(action.command_value().cloned());
        items.push(CodeActionEntry {
            title: action.title().to_owned(),
            kind: action.kind().map(str::to_owned),
            plan,
        });
    }
    Ok(AuxValue::CodeActionsWithCommands { items, commands })
}

/// Decodes structured documentation on the worker before presenting a quick documentation card.
fn query_quick_hover(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    pos: Utf8Position,
    diags: &[kode_lsp::Diagnostic],
    cancel: CancellationToken,
) -> Result<AuxValue, QueryFailure> {
    let hover = super::async_navigation::retry_on_content_modified(&cancel, || {
        client
            .hover(doc, pos, cancel.clone())?
            .recv_timeout(QUERY_TIMEOUT)?
            .into_value_for(doc.stamp())
    })
    .map_err(query_failure)?;
    let matching = crate::workbench_app::lsp::sync::hover_query::filter_lsp_diagnostics_at_pos(diags, pos);
    let card = kode_lsp::format_hover_card(Some(&hover), &matching)
        .map(crate::workbench_app::lsp_bridge::intelligence::sanitize_hover_card)
        .filter(|model| !model.blocks.is_empty());
    Ok(AuxValue::QuickHover(card))
}

/// Executes one auxiliary feature without holding the UI controller or workbench state.
fn run(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    pos: Utf8Position,
    request: AuxRequest,
    diags: &[kode_lsp::Diagnostic],
    cancel: CancellationToken,
) -> Result<AuxValue, QueryFailure> {
    match request {
        AuxRequest::Completion => {
            let req = client
                .completion_list(doc, pos, cancel)
                .map_err(query_failure)?;
            let list = receive(req, doc)?;
            Ok(AuxValue::Completion(
                list.into_items()
                    .into_iter()
                    .take(128)
                    .map(adapt_completion_item)
                    .collect(),
            ))
        }
        AuxRequest::CompletionResolve { index, item } => {
            let req = client
                .completion_item_resolve(doc, &item, cancel)
                .map_err(query_failure)?;
            let resolved = receive(req, doc)?;
            Ok(AuxValue::CompletionResolve {
                index,
                documentation: resolved.documentation().cloned(),
            })
        }
        AuxRequest::QuickHover => query_quick_hover(client, doc, pos, diags, cancel),
        AuxRequest::Signature => {
            let req = client
                .signature_help(doc, pos, cancel)
                .map_err(query_failure)?;
            Ok(AuxValue::Signature(receive(req, doc)?))
        }
        AuxRequest::ExecuteCommand(command) => {
            let req = client
                .execute_command(doc, command.command(), command.arguments().to_vec(), cancel)
                .map_err(query_failure)?;
            let _ = receive(req, doc)?;
            Ok(AuxValue::CommandExecuted {
                title: command.title().to_owned(),
            })
        }
        AuxRequest::Rename {
            symbol,
            new_name,
            apply,
        } => query_rename(client, doc, pos, symbol, new_name, apply, cancel),
        AuxRequest::Formatting { tab_size, insert_spaces } => {
            let req = client.formatting(doc, tab_size, insert_spaces, cancel).map_err(query_failure)?;
            Ok(AuxValue::Formatting { revision: doc.stamp().revision, edits: receive(req, doc)? })
        }
        AuxRequest::RangeFormatting { range, tab_size, insert_spaces } => {
            let req = client
                .range_formatting(doc, range, tab_size, insert_spaces, cancel)
                .map_err(query_failure)?;
            Ok(AuxValue::Formatting { revision: doc.stamp().revision, edits: receive(req, doc)? })
        }
        AuxRequest::CodeActions => query_code_actions(client, doc, pos, diags, cancel),
        AuxRequest::WorkspaceSymbols(query) => query_workspace_symbols(client, doc, query, cancel),
    }
}

fn query_rename(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    pos: Utf8Position,
    symbol: String,
    new_name: String,
    apply: bool,
    cancel: CancellationToken,
) -> Result<AuxValue, QueryFailure> {
    let edit = super::async_navigation::retry_on_content_modified(&cancel, || {
        client
            .rename(doc, pos, &new_name, cancel.clone())?
            .recv_timeout(QUERY_TIMEOUT)?
            .into_value_for(doc.stamp())
    })
    .map_err(query_failure)?;
    let files = edit
        .documents()
        .iter()
        .map(|d| (uri_to_display_path(d.uri()), d.edits().to_vec()))
        .collect();
    Ok(AuxValue::Rename {
        symbol,
        new_name,
        apply,
        plan: PendingRenamePlan { files },
    })
}

fn query_workspace_symbols(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    query: String,
    cancel: CancellationToken,
) -> Result<AuxValue, QueryFailure> {
    let req = client
        .workspace_symbols(doc, &query, cancel)
        .map_err(query_failure)?;
    let items = receive(req, doc)?
        .into_iter()
        .take(40)
        .map(|sym| WorkspaceSymbolEntry {
            name: sym.name,
            kind_label: kode_lsp::symbol_kind_label(u64::from(sym.kind)),
            path: uri_to_display_path(&sym.uri),
            line: sym.line,
            col: sym.col,
        })
        .collect();
    Ok(AuxValue::WorkspaceSymbols { query, items })
}
