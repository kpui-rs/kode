// @author kongweiguang
#![deny(unsafe_code)]

//! Domain B intelligence cache attached to [`super::LspBridge`].
//!
//! Stores decoded LSP inlay hints, hierarchical document symbols, and persistent Outline fold/filter
//! state so `emit/project/outline.rs` upgrades seamlessly from local AST symbols to live LSP trees.

use std::collections::BTreeSet;

use kode_lsp::{
    CompletionEditItem, CompletionPopupState, CompletionSuppressed, InlayHintItem, LspCommand,
    LspDocumentSymbol, completion_fuzzy_score, hints_for_line,
};

use crate::workbench_app::lsp::real_ops::{
    CodeActionEntry, PendingRenamePlan, WorkspaceSymbolEntry,
};
use crate::workbench_app::lsp::sync::json_diag::quick_fix::JsonQuickFix;

/// Quick-Fix / Code Actions popover state (`Ctrl+.` / `Alt+Enter`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CodeActionsPopupState {
    pub(crate) open: bool,
    pub(crate) selected: usize,
    pub(crate) items: Vec<CodeActionEntry>,
    commands: Vec<Option<LspCommand>>,
    builtin_fixes: Vec<Option<JsonQuickFix>>,
}

impl CodeActionsPopupState {
    /// Returns the optional `workspace/executeCommand` payload associated with row `index`.
    #[must_use]
    pub(crate) fn command_for(&self, index: usize) -> Option<&LspCommand> {
        self.commands.get(index).and_then(Option::as_ref)
    }

    /// Returns the built-in JSON/JSONC quick fix associated with row `index`, if any.
    #[must_use]
    pub(crate) fn builtin_fix_for(&self, index: usize) -> Option<JsonQuickFix> {
        self.builtin_fixes.get(index).and_then(Option::clone)
    }
}

/// Workspace Symbols picker state (`Ctrl+T`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkspaceSymbolsState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) selected: usize,
    pub(crate) items: Vec<WorkspaceSymbolEntry>,
}

/// Cached LSP intelligence projections retained across frames for the active document.
#[derive(Clone, Debug, Default)]
pub(crate) struct LspIntelligenceCache {
    pub(crate) inlay_hints: Vec<InlayHintItem>,
    pub(crate) inlay_doc_rev: u64,
    pub(crate) document_symbols: Vec<LspDocumentSymbol>,
    pub(crate) symbols_doc_rev: u64,
    pub(crate) outline_filter: String,
    pub(crate) outline_collapsed: BTreeSet<String>,
    pub(crate) pending_rename: Option<PendingRenamePlan>,
    pub(crate) active_rename_query_name: String,
    pub(crate) code_actions: CodeActionsPopupState,
    pub(crate) workspace_symbols: WorkspaceSymbolsState,
}

impl LspIntelligenceCache {
    /// Stores an in-memory rename plan awaiting explicit user confirmation.
    pub(crate) fn set_pending_rename(&mut self, plan: PendingRenamePlan) {
        self.pending_rename = Some(plan);
    }

    /// Consumes the pending rename plan on confirm or discard.
    pub(crate) fn take_pending_rename(&mut self) -> Option<PendingRenamePlan> {
        self.pending_rename.take()
    }

    /// Replaces cached inlay hints with a newer decoded batch.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Populated by async textDocument/inlayHint responses"
        )
    )]
    pub(crate) fn set_inlay_hints(&mut self, doc_rev: u64, hints: Vec<InlayHintItem>) {
        if doc_rev >= self.inlay_doc_rev {
            self.inlay_doc_rev = doc_rev;
            self.inlay_hints = hints;
        }
    }

    /// Returns inlay hints anchored on 1-based `line` without shifting caret offsets.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Consumed by editor inline ghost-hint emitter")
    )]
    #[must_use]
    pub(crate) fn inlay_hints_for_line(&self, line_1based: u64) -> Vec<&InlayHintItem> {
        hints_for_line(&self.inlay_hints, line_1based)
    }

    /// Replaces cached LSP `DocumentSymbol` nodes while preserving Outline fold state.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Populated by async textDocument/documentSymbol responses"
        )
    )]
    pub(crate) fn set_document_symbols(&mut self, doc_rev: u64, symbols: Vec<LspDocumentSymbol>) {
        if doc_rev >= self.symbols_doc_rev {
            self.symbols_doc_rev = doc_rev;
            self.document_symbols = symbols;
        }
    }

    /// Clears per-document caches when switching workspaces or closing the active document.
    pub(crate) fn clear_document(&mut self) {
        self.inlay_hints.clear();
        self.inlay_doc_rev = 0;
        self.document_symbols.clear();
        self.symbols_doc_rev = 0;
        self.pending_rename = None;
        self.active_rename_query_name.clear();
        self.code_actions.open = false;
        self.code_actions.items.clear();
        self.code_actions.commands.clear();
        self.code_actions.builtin_fixes.clear();
        self.workspace_symbols.open = false;
        self.workspace_symbols.items.clear();
    }

    /// Closes transient code-action and workspace-symbol overlays.
    pub(crate) fn close_extra_popups(&mut self) {
        self.code_actions.open = false;
        self.workspace_symbols.open = false;
        self.active_rename_query_name.clear();
    }

    /// Opens the Code Actions popover with decoded entries.
    #[cfg(test)]
    pub(crate) fn open_code_actions(&mut self, items: Vec<CodeActionEntry>) {
        let len = items.len();
        self.code_actions.open = !items.is_empty();
        self.code_actions.selected = 0;
        self.code_actions.items = items;
        self.code_actions.commands = vec![None; len];
        self.code_actions.builtin_fixes = vec![None; len];
    }

    /// Opens the Code Actions popover retaining parallel `workspace/executeCommand` payloads.
    pub(crate) fn open_code_actions_with_commands(
        &mut self,
        items: Vec<CodeActionEntry>,
        commands: Vec<Option<LspCommand>>,
    ) {
        let len = items.len();
        self.code_actions.open = !items.is_empty();
        self.code_actions.selected = 0;
        self.code_actions.items = items;
        self.code_actions.commands = commands;
        self.code_actions.builtin_fixes = vec![None; len];
    }

    /// Opens the anchored Quick Fix popover populated with built-in JSON/JSONC actions.
    pub(crate) fn open_builtin_code_actions(&mut self, fixes: Vec<JsonQuickFix>) {
        let items: Vec<CodeActionEntry> = fixes
            .iter()
            .map(|fix| CodeActionEntry {
                title: fix.title().to_owned(),
                kind: Some("quickfix".to_owned()),
                plan: None,
            })
            .collect();
        let len = items.len();
        self.code_actions.open = len > 0;
        self.code_actions.selected = 0;
        self.code_actions.items = items;
        self.code_actions.commands = vec![None; len];
        self.code_actions.builtin_fixes = fixes.into_iter().map(Some).collect();
    }

    /// Opens the Workspace Symbols picker pre-seeded with query and results.
    pub(crate) fn open_workspace_symbols(
        &mut self,
        query: String,
        items: Vec<WorkspaceSymbolEntry>,
    ) {
        self.workspace_symbols.open = true;
        self.workspace_symbols.query = query;
        self.workspace_symbols.selected = 0;
        self.workspace_symbols.items = items;
    }

    /// Replaces the live Workspace Symbols list after a query edit.
    pub(crate) fn set_workspace_symbol_items(&mut self, items: Vec<WorkspaceSymbolEntry>) {
        self.workspace_symbols.selected = 0;
        self.workspace_symbols.items = items;
    }

    /// Opens the inline Peek popup with decoded definition or reference locations.
    pub(crate) fn open_peek(
        peek: &mut super::PeekPopupState,
        title: String,
        locations: Vec<kode_lsp::NavLocation>,
    ) {
        peek.open = !locations.is_empty();
        peek.title = title;
        peek.locations = locations;
        peek.selected = 0;
        peek.origin = None;
        peek.anchor = None;
        peek.previews.clear();
    }

    /// Opens the Rename preview modal strictly without mutating any file on disk.
    #[cfg(test)]
    pub(crate) fn open_rename_preview(
        &mut self,
        preview: &mut super::RenamePreviewState,
        symbol: String,
        new_name: String,
        plan: PendingRenamePlan,
    ) {
        self.open_rename_preview_selected(preview, symbol, new_name.clone(), new_name, plan);
    }

    /// Opens the Rename preview modal with an editable initial draft distinct from the probe name.
    pub(crate) fn open_rename_preview_selected(
        &mut self,
        preview: &mut super::RenamePreviewState,
        symbol: String,
        initial_input: String,
        query_name: String,
        plan: PendingRenamePlan,
    ) {
        let rows = plan.summary_rows();
        self.active_rename_query_name = query_name;
        self.set_pending_rename(plan);
        preview.open = !rows.is_empty();
        preview.symbol = symbol;
        preview.set_text_selected(initial_input);
        preview.files = rows;
    }
}

/// Splits a callable signature into `(prefix, active_param, suffix)` respecting nested delimiters.
#[must_use]
pub(crate) fn split_signature_active_param(sig: &str, active_param: usize) -> (&str, &str, &str) {
    let Some(open) = sig.find('(') else {
        return (sig, "", "");
    };
    let Some(close) = sig.rfind(')') else {
        return (sig, "", "");
    };
    if close <= open + 1 {
        return (sig, "", "");
    }
    let inner = &sig[open + 1..close];
    let mut depth = 0_usize;
    let mut param_idx = 0_usize;
    let mut start = 0_usize;
    for (i, ch) in inner.char_indices() {
        match ch {
            '<' | '(' | '[' | '{' => depth = depth.saturating_add(1),
            '>' | ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                if param_idx == active_param {
                    let abs_s = open + 1 + start;
                    let abs_e = open + 1 + i;
                    return (&sig[..abs_s], sig[abs_s..abs_e].trim(), &sig[abs_e..]);
                }
                param_idx += 1;
                start = i + 1;
            }
            _ => {}
        }
    }
    if param_idx == active_param {
        let abs_s = open + 1 + start;
        let abs_e = close;
        let trimmed = sig[abs_s..abs_e].trim();
        let lead = sig[abs_s..abs_e].find(trimmed).map_or(0, |off| off);
        let p_start = abs_s + lead;
        let p_end = p_start + trimmed.len();
        return (&sig[..p_start], &sig[p_start..p_end], &sig[p_end..]);
    }
    (sig, "", "")
}

/// Fuzzy-ranks completion candidates while preserving the server's order on equal scores.
pub(crate) fn open_ranked_completion(
    popup: &mut CompletionPopupState,
    version: u64,
    mut items: Vec<CompletionEditItem>,
    prefix: &str,
    ime_composing: bool,
) -> Result<(), CompletionSuppressed> {
    if ime_composing {
        popup.close();
        return Err(CompletionSuppressed::ImeComposing);
    }
    rank_completion_server_and_local(&mut items, prefix);
    popup.open(version, items, false)
}

/// Combines the server-provided item order with local fuzzy scoring (server index breaks ties).
pub(crate) fn rank_completion_server_and_local(items: &mut Vec<CompletionEditItem>, prefix: &str) {
    let query = prefix.trim();
    if query.is_empty() {
        return;
    }
    let mut scored: Vec<(u32, usize, CompletionEditItem)> = items
        .drain(..)
        .enumerate()
        .filter_map(|(server_index, item)| {
            completion_fuzzy_score(&item.label, query).map(|score| (score, server_index, item))
        })
        .collect();
    scored.sort_by(|(sa, ia, _), (sb, ib, _)| sb.cmp(sa).then_with(|| ia.cmp(ib)));
    items.extend(scored.into_iter().map(|(_, _, item)| item));
}

/// Neutralizes Markdown inline links so hover content is always rendered as inert text.
fn sanitize_markdown_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0_usize;
    while i < chars.len() {
        if chars[i] == '['
            && let Some(close) = chars[i + 1..].iter().position(|&ch| ch == ']')
        {
            let label_end = i + 1 + close;
            if chars.get(label_end + 1) == Some(&'(')
                && let Some(paren) = chars[label_end + 2..].iter().position(|&ch| ch == ')')
            {
                for &ch in &chars[i + 1..label_end] {
                    out.push(ch);
                }
                i = label_end + 2 + paren + 1;
                continue;
            }
        }
        if chars[i] == '<'
            && let Some(close) = chars[i + 1..].iter().position(|&ch| ch == '>')
        {
            i += 1 + close + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Returns true for standalone Markdown horizontal rule lines (`---`, `***`, `___`).
fn is_markdown_rule(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'-' | b'*' | b'_')
        && bytes.iter().all(|&b| b == bytes[0] || b == b' ')
        && bytes.iter().filter(|&&b| b == bytes[0]).count() >= 3
}

/// Sanitizes every block of a `HoverCardModel` so fences, rules, and links never leak raw markup.
pub(crate) fn sanitize_hover_card(mut card: kode_lsp::HoverCardModel) -> kode_lsp::HoverCardModel {
    let mut cleaned = Vec::with_capacity(card.blocks.len());
    for block in card.blocks.drain(..) {
        match block {
            kode_lsp::HoverBlock::DiagnosticBanner { .. } => cleaned.push(block),
            kode_lsp::HoverBlock::CodeBlock { language, code } => {
                let stripped = code.trim_matches(|c| c == '\n' || c == '\r');
                if !stripped.trim().is_empty() {
                    cleaned.push(kode_lsp::HoverBlock::CodeBlock {
                        language,
                        code: stripped.to_owned(),
                    });
                }
            }
            kode_lsp::HoverBlock::TextLine(text) => {
                for parsed in parse_hover_markdown_blocks(&text) {
                    cleaned.push(parsed);
                }
            }
            _ => cleaned.push(block),
        }
    }
    card.blocks = cleaned;
    card
}

/// Splits Markdown hover documentation into styled fenced code blocks and prose lines.
pub(super) fn parse_hover_markdown_blocks(input: &str) -> Vec<kode_lsp::HoverBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut lang: Option<String> = None;
    let mut code_lines = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                let code = code_lines.join("\n");
                if !code.trim().is_empty() {
                    blocks.push(kode_lsp::HoverBlock::CodeBlock {
                        language: lang.take(),
                        code,
                    });
                }
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
                let tag = rest.trim();
                lang = (!tag.is_empty()).then(|| tag.to_owned());
            }
            continue;
        }
        if in_code {
            code_lines.push(line.to_owned());
        } else if !trimmed.is_empty() && !is_markdown_rule(trimmed) {
            let sanitized = sanitize_markdown_line(trimmed);
            if !sanitized.trim().is_empty() {
                blocks.push(kode_lsp::HoverBlock::TextLine(sanitized));
            }
        }
    }
    if in_code && !code_lines.is_empty() {
        blocks.push(kode_lsp::HoverBlock::CodeBlock {
            language: lang,
            code: code_lines.join("\n"),
        });
    }
    if blocks.is_empty() && !input.trim().is_empty() && !is_markdown_rule(input.trim()) {
        blocks.push(kode_lsp::HoverBlock::TextLine(sanitize_markdown_line(
            input.trim(),
        )));
    }
    blocks
}
