// @author kongweiguang
#![deny(unsafe_code)]

//! Core UI state structs for LSP hover anchors, completion origin, signature help, and popups.

use std::time::{Duration, Instant};

use kode_lsp::{HoverCardModel, HoverContent, NavLocation, SignatureHelpResult, SignatureInformation};

/// Typing debounce before auto-triggering identifier completion (matches `ref/winc`).
pub(crate) const COMPLETION_DEBOUNCE: Duration = Duration::from_millis(120);
/// Typing debounce before auto-triggering signature help on `(` / `,` (matches `ref/winc`).
pub(crate) const SIGNATURE_DEBOUNCE: Duration = Duration::from_millis(90);

/// Runtime status transition published into the clickable statusbar LSP pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspRuntimeStatus {
    Idle,
    Running(String),
    Failed(String),
}

/// Explicit positioning mode for hover tooltips (replaces the old `< 100` pixel heuristic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoverAnchor {
    /// Absolute screen-space pixel coordinates (for example pointer dwell hover).
    Pixel(i32, i32),
    /// Caret-relative anchor (for example `Ctrl+Q` on any line, including line `>= 100`).
    Caret,
}

/// Active hover popup state pinned to an explicit anchor and dwell generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveHoverPopup {
    pub(crate) card: HoverCardModel,
    pub(crate) anchor: HoverAnchor,
    pub(crate) anchor_x: i32,
    pub(crate) anchor_y: i32,
    pub(crate) generation: u64,
}

/// Symbol span and anchor captured from the current pointer hit test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PointerHover {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) anchor_x: i32,
    pub(crate) anchor_y: i32,
}

/// Snapshot captured when a completion request was initiated for zero-`VersionMismatch` filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompletionOrigin {
    /// Document revision that produced the server's completion items.
    pub(crate) doc_version: u64,
    /// Prefix start column in UTF-8 bytes on the line where completion was triggered.
    pub(crate) prefix_start_col: usize,
    /// Number of characters typed since the completion list was fetched.
    pub(crate) extra_typed_chars: usize,
    /// Optional trigger character (for example `'.'` or `':'`) that opened the list.
    pub(crate) trigger_char: Option<char>,
}

/// Lazy documentation preview cache for the currently highlighted completion item.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompletionRuntimeState {
    pub(crate) origin: Option<CompletionOrigin>,
    pub(crate) due: Option<(Instant, Option<char>)>,
    pub(crate) scroll_offset: usize,
    pub(crate) resolved_docs: std::collections::BTreeMap<usize, HoverContent>,
    pub(crate) pending_resolve_index: Option<usize>,
    pub(crate) trigger_chars: Vec<char>,
}

/// Signature Help popup state shown above the caret on `(` / `,` / `Ctrl+P`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SignatureHelpState {
    pub(crate) open: bool,
    pub(crate) signatures: Vec<String>,
    pub(crate) signature_details: Vec<SignatureInformation>,
    pub(crate) active_signature: usize,
    pub(crate) active_parameter: usize,
    pub(crate) call_open_col: Option<usize>,
    pub(crate) trigger_chars: Vec<char>,
    pub(crate) due_at: Option<Instant>,
}

impl SignatureHelpState {
    /// Opens signature help above the caret with one or more overloaded signatures.
    pub(crate) fn open(&mut self, signatures: Vec<String>, active_parameter: usize) {
        self.open = !signatures.is_empty();
        self.signatures = signatures;
        self.signature_details.clear();
        self.active_signature = 0;
        self.active_parameter = active_parameter;
        self.due_at = None;
    }

    /// Opens signature help preserving full overload and parameter documentation.
    pub(crate) fn open_with_result(&mut self, result: SignatureHelpResult) {
        self.open = !result.signatures.is_empty();
        self.active_signature = result
            .active_signature
            .min(result.signatures.len().saturating_sub(1));
        self.active_parameter = result.active_parameter;
        self.signatures = result.signatures;
        self.signature_details = result.signature_details;
        self.due_at = None;
    }

    /// Cycles forward to the next overload (wrapping around).
    pub(crate) fn cycle_next_overload(&mut self) -> bool {
        if self.signatures.len() <= 1 {
            return false;
        }
        self.active_signature = (self.active_signature + 1) % self.signatures.len();
        if let Some(param) = self
            .signature_details
            .get(self.active_signature)
            .and_then(|s| s.active_parameter)
        {
            self.active_parameter = param;
        }
        true
    }

    /// Cycles backward to the previous overload (wrapping around).
    pub(crate) fn cycle_prev_overload(&mut self) -> bool {
        if self.signatures.len() <= 1 {
            return false;
        }
        self.active_signature = self
            .active_signature
            .checked_sub(1)
            .unwrap_or(self.signatures.len() - 1);
        if let Some(param) = self
            .signature_details
            .get(self.active_signature)
            .and_then(|s| s.active_parameter)
        {
            self.active_parameter = param;
        }
        true
    }

    /// Returns the active signature's documentation text, if provided by the server.
    #[must_use]
    pub(crate) fn active_signature_doc(&self) -> Option<&str> {
        self.signature_details
            .get(self.active_signature)
            .and_then(|s| s.documentation.as_ref())
            .map(|doc| doc.value().trim())
            .filter(|s| !s.is_empty())
    }

    /// Returns the active parameter's documentation text, if provided by the server.
    #[must_use]
    pub(crate) fn active_parameter_doc(&self) -> Option<(&str, &str)> {
        let param = self
            .signature_details
            .get(self.active_signature)?
            .parameters
            .get(self.active_parameter)?;
        let doc = param.documentation.as_ref()?.value().trim();
        (!doc.is_empty()).then_some((param.label.as_str(), doc))
    }

    /// Schedules a debounced (`90 ms`) signature-help query without flickering the open card.
    pub(crate) fn schedule_trigger(&mut self, now: Instant, call_open_col: Option<usize>) {
        self.call_open_col = call_open_col;
        self.due_at = Some(now + SIGNATURE_DEBOUNCE);
    }

    /// Returns true once when the debounced signature-help request is ready to dispatch.
    pub(crate) fn poll_due(&mut self, now: Instant) -> bool {
        let Some(due) = self.due_at else {
            return false;
        };
        if now >= due {
            self.due_at = None;
            true
        } else {
            false
        }
    }

    /// Returns whether `ch` should trigger signature help given server capabilities.
    #[must_use]
    pub(crate) fn is_trigger_char(&self, ch: char) -> bool {
        ch == '(' || ch == ',' || self.trigger_chars.contains(&ch)
    }

    /// Closes the signature help popup and cancels any pending debounced trigger.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.call_open_col = None;
        self.due_at = None;
    }
}

/// Inline Peek Definition / References popup (`260.0px` height).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PeekPopupState {
    pub(crate) open: bool,
    pub(crate) title: String,
    pub(crate) locations: Vec<NavLocation>,
    pub(crate) selected: usize,
    pub(crate) origin: Option<NavLocation>,
    pub(crate) anchor: Option<(i32, i32)>,
    pub(crate) previews: Vec<String>,
}

/// Multi-file Rename preview state opening `DiffPreviewDialog` when `>= 2` files change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenamePreviewState {
    pub(crate) open: bool,
    pub(crate) symbol: String,
    pub(crate) new_name: String,
    pub(crate) files: Vec<(String, usize)>,
}

impl RenamePreviewState {
    /// Opens the preview dialog strictly when two or more files are affected.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called by multi-file rename workflow")
    )]
    pub(crate) fn should_open_dialog(affected_file_count: usize) -> bool {
        affected_file_count >= 2
    }
}
