// @author kongweiguang
#![deny(unsafe_code)]

//! Initialize and close lifecycle requests for one LSP session.

use std::time::Duration;

use serde_json::{Map, Value};

use kode_core::services::CancellationToken;

use crate::error::LspError;
use crate::position::PositionEncodingKind;
use crate::protocol::{JsonRpcResponse, advertise_position_encodings};

use super::{LspRequest, LspSession, lock_recover};

impl LspSession {
    /// Builds standard LSP 3.17 client capabilities and sends `initialize` without exposing `serde_json`.
    pub fn initialize_workspace(
        &self,
        root_uri: Option<&str>,
        timeout: Duration,
        cancellation: CancellationToken,
    ) -> Result<LspRequest, LspError> {
        let params = serde_json::json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "workspaceFolders": root_uri.map(|uri| serde_json::json!([{ "uri": uri, "name": "workspace" }])),
            "capabilities": {
                "workspace": {
                    "configuration": true,
                    "workspaceFolders": true,
                    "symbol": {}
                },
                "window": {
                    "workDoneProgress": true
                },
                "textDocument": {
                    "synchronization": {
                        "dynamicRegistration": false,
                        "didSave": true
                    },
                    "completion": {
                        "completionItem": {
                            "snippetSupport": true,
                            "resolveSupport": {
                                "properties": ["documentation", "detail", "additionalTextEdits"]
                            }
                        }
                    },
                    "hover": {
                        "contentFormat": ["markdown", "plaintext"]
                    },
                    "signatureHelp": {
                        "signatureInformation": {
                            "documentationFormat": ["markdown", "plaintext"],
                            "parameterInformation": { "labelOffsetSupport": true }
                        }
                    },
                    "definition": { "linkSupport": true },
                    "typeDefinition": { "linkSupport": true },
                    "references": {},
                    "rename": { "prepareSupport": true },
                    "codeAction": {
                        "codeActionLiteralSupport": {
                            "codeActionKind": {
                                "valueSet": [
                                    "",
                                    "quickfix",
                                    "refactor",
                                    "refactor.extract",
                                    "refactor.inline",
                                    "refactor.rewrite",
                                    "source",
                                    "source.organizeImports"
                                ]
                            }
                        }
                    },
                    "formatting": {},
                    "rangeFormatting": {},
                    "documentSymbol": {
                        "hierarchicalDocumentSymbolSupport": true
                    },
                    "inlayHint": {},
                    "publishDiagnostics": {
                        "versionSupport": true
                    }
                }
            }
        });
        self.initialize(params, timeout, cancellation)
    }

    /// Starts initialization and advertises every losslessly supported position encoding.
    pub fn initialize(
        &self,
        params: Value,
        timeout: Duration,
        cancellation: CancellationToken,
    ) -> Result<LspRequest, LspError> {
        let params = advertise_position_encodings(params)?;
        self.request_with_cancellation("initialize", Some(params), None, timeout, cancellation)
    }

    /// Accepts capabilities, applies UTF-16 fallback, and emits the required initialized event.
    pub fn accept_initialize_response(
        &self,
        response: &JsonRpcResponse,
    ) -> Result<PositionEncodingKind, LspError> {
        if let Some(error) = &response.error {
            return Err(LspError::Protocol(format!(
                "initialize failed: {} ({})",
                error.message, error.code
            )));
        }
        let empty = Value::Object(Map::new());
        let capabilities = response
            .result
            .as_ref()
            .and_then(|result| result.get("capabilities"))
            .unwrap_or(&empty);
        let encoding = PositionEncodingKind::from_server_capabilities(capabilities)?;
        let mut summary = crate::hub::parse_capabilities_summary(capabilities);
        let sync_kind = if capabilities.get("textDocumentSync").is_none() {
            // Servers that omit the capability still accept full-document sync in practice.
            crate::hub::TextDocumentSyncKind::Full
        } else {
            summary.sync_kind
        };
        summary.sync_kind = sync_kind;
        let mut state = lock_recover(&self.inner.state);
        if state.initialized {
            return if state.position_encoding == encoding {
                Ok(encoding)
            } else {
                Err(LspError::Protocol(
                    "server changed position encoding after initialization".into(),
                ))
            };
        }
        if state.position_encoding != encoding {
            state.position_encoding = encoding;
            state.documents.clear();
        }
        state.sync_kind = sync_kind;
        state.capabilities = summary;
        self.inner
            .client
            .send_notification("initialized", Some(Value::Object(Map::new())))?;
        state.initialized = true;
        Ok(encoding)
    }

    /// Returns a cloned summary of the server capabilities advertised during `initialize`.
    #[must_use]
    pub fn capabilities(&self) -> crate::hub::ServerCapabilitiesSummary {
        lock_recover(&self.inner.state).capabilities.clone()
    }

    /// Returns the server-advertised completion trigger characters.
    #[must_use]
    pub fn completion_triggers(&self) -> Vec<char> {
        lock_recover(&self.inner.state)
            .capabilities
            .completion_triggers
            .clone()
    }

    /// Returns the server-advertised signature-help trigger characters.
    #[must_use]
    pub fn signature_triggers(&self) -> Vec<char> {
        lock_recover(&self.inner.state)
            .capabilities
            .signature_triggers
            .clone()
    }

    /// Returns whether the server supports `textDocument/prepareRename`.
    #[must_use]
    pub fn supports_prepare_rename(&self) -> bool {
        lock_recover(&self.inner.state)
            .capabilities
            .supports_rename_prepare
    }

    /// Returns whether the server supports `textDocument/typeDefinition`.
    #[must_use]
    pub fn supports_type_definition(&self) -> bool {
        lock_recover(&self.inner.state)
            .capabilities
            .supports_type_definition
    }

    /// Returns whether the server supports `workspace/executeCommand`.
    #[must_use]
    pub fn supports_execute_command(&self) -> bool {
        lock_recover(&self.inner.state)
            .capabilities
            .supports_execute_command
    }

    /// Returns the command identifiers advertised in `executeCommandProvider.commands`.
    #[must_use]
    pub fn execute_commands(&self) -> Vec<String> {
        lock_recover(&self.inner.state)
            .capabilities
            .execute_commands
            .clone()
    }

    /// Sends a graceful LSP shutdown request without document freshness metadata.
    pub fn shutdown_request(&self, timeout: Duration) -> Result<LspRequest, LspError> {
        self.request_with_cancellation(
            "shutdown",
            None,
            None,
            timeout,
            CancellationToken::default(),
        )
    }

    /// Sends `exit` after the caller consumes the shutdown response.
    pub fn exit_notification(&self) -> Result<(), LspError> {
        self.inner.client.send_notification("exit", None)
    }
}
