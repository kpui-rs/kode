// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-source LSP+AST Outline state model, initialism fuzzy filter, and flash pulse timer.

use std::collections::BTreeSet;

use crate::theme::metrics::RIGHT_DOCK;

/// Default right-dock width for the standalone `Structure` tool window (`Alt+7`).
pub(crate) const OUTLINE_RIGHT_DOCK_W_PX: f32 = RIGHT_DOCK;
/// Default height when Outline is docked as a collapsible bottom section of `Project`.
#[allow(dead_code, reason = "Used by Project-bottom split layout toggle")]
pub(crate) const OUTLINE_PROJECT_BOTTOM_DEFAULT_H_PX: f32 = 240.0;
/// Minimum dragged height when Outline is docked beneath `Project`.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by Project-bottom split layout toggle"))]
pub(crate) const OUTLINE_PROJECT_BOTTOM_MIN_H_PX: f32 = 72.0;
/// Debounce delay before issuing LSP `textDocument/documentSymbol` after edits.
#[allow(dead_code, reason = "Consumed by LSP documentSymbol debounce scheduler")]
pub(crate) const OUTLINE_DEBOUNCE_MS: u64 = 180;
/// Duration of the highlight pulse after jumping to a symbol from Outline.
#[cfg_attr(not(test), allow(dead_code, reason = "Flash pulse state driven by editor click animations"))]
pub(crate) const OUTLINE_FLASH_DURATION_MS: u64 = 450;
/// Symbol kind icon edge size in logical pixels.
#[allow(dead_code, reason = "Symbol icon metric shared with Structure styling")]
pub(crate) const OUTLINE_ICON_PX: f32 = 14.0;

/// Active symbol provider surfaced as a compact `LSP` or `AST` badge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OutlineSourceKind {
    Lsp,
    #[default]
    Ast,
}

impl OutlineSourceKind {
    /// Returns the compact source badge label.
    #[must_use]
    pub(crate) const fn badge(self) -> &'static str {
        match self {
            Self::Lsp => "LSP",
            Self::Ast => "AST",
        }
    }
}

/// Supported Outline dock placements.
#[allow(dead_code, reason = "Supports toggling between right Structure dock and Project bottom")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OutlineDockPlacement {
    #[default]
    RightStructure,
    ProjectBottom,
}

/// Hierarchical symbol node unified across LSP `DocumentSymbol` and local lexical AST symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutlineNode {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) children: Vec<Self>,
}

/// Active `450ms` flash-line pulse triggered when clicking an Outline symbol.
#[cfg_attr(not(test), allow(dead_code, reason = "Flash pulse state driven by editor click animations"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OutlineFlashState {
    pub(crate) target_line: u64,
    pub(crate) started_ms: u64,
}

impl OutlineFlashState {
    /// Returns normalized fade intensity in `[0.0, 1.0]`, reaching `0.0` at `450ms`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Flash pulse state driven by editor click animations"))]
    #[must_use]
    pub(crate) fn intensity(self, now_ms: u64) -> f32 {
        let elapsed = now_ms.saturating_sub(self.started_ms);
        if elapsed >= OUTLINE_FLASH_DURATION_MS {
            return 0.0;
        }
        1.0 - (elapsed as f32 / OUTLINE_FLASH_DURATION_MS as f32)
    }
}

/// One flattened visible row produced by `OutlineState::flatten_visible`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlatOutlineRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) depth: usize,
    pub(crate) has_children: bool,
    pub(crate) collapsed: bool,
    pub(crate) active_cursor: bool,
}

/// Persistent dual-source Outline state preserving fold sets across LSP upgrades.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutlineState {
    pub(crate) source: OutlineSourceKind,
    pub(crate) doc_rev: u64,
    pub(crate) nodes: Vec<OutlineNode>,
    pub(crate) collapsed_ids: BTreeSet<String>,
    pub(crate) filter_query: String,
    pub(crate) follow_cursor: bool,
    pub(crate) placement: OutlineDockPlacement,
    pub(crate) project_bottom_height_px: f32,
    pub(crate) flash: Option<OutlineFlashState>,
}

impl Default for OutlineState {
    fn default() -> Self {
        Self {
            source: OutlineSourceKind::Ast,
            doc_rev: 0,
            nodes: Vec::new(),
            collapsed_ids: BTreeSet::new(),
            filter_query: String::new(),
            follow_cursor: true,
            placement: OutlineDockPlacement::RightStructure,
            project_bottom_height_px: OUTLINE_PROJECT_BOTTOM_DEFAULT_H_PX,
            flash: None,
        }
    }
}

impl OutlineState {
    /// Applies fallback local AST symbols when no newer LSP symbol tree is active.
    pub(crate) fn apply_local_symbols(&mut self, doc_rev: u64, nodes: Vec<OutlineNode>) {
        if self.source == OutlineSourceKind::Lsp && self.doc_rev >= doc_rev {
            return;
        }
        self.source = OutlineSourceKind::Ast;
        self.doc_rev = doc_rev;
        self.nodes = nodes;
        self.prune_collapsed();
    }

    /// Seamlessly upgrades to LSP nested `DocumentSymbol` nodes while keeping user fold state.
    #[cfg_attr(not(test), allow(dead_code, reason = "Ready entry point for WP-F1/F2 LSP documentSymbol stream"))]
    pub(crate) fn apply_lsp_symbols(&mut self, doc_rev: u64, nodes: Vec<OutlineNode>) {
        if doc_rev < self.doc_rev && self.source == OutlineSourceKind::Lsp {
            return;
        }
        self.source = OutlineSourceKind::Lsp;
        self.doc_rev = doc_rev;
        self.nodes = nodes;
        self.prune_collapsed();
    }

    /// Toggles collapsed state for one node ID.
    #[cfg(test)]
    pub(crate) fn toggle_collapsed(&mut self, id: &str) {
        if !self.collapsed_ids.remove(id) {
            self.collapsed_ids.insert(id.to_owned());
        }
    }

    /// Clamps Project-bottom docked height to at least `72.0px`.
    #[cfg(test)]
    pub(crate) fn set_project_bottom_height(&mut self, height_px: f32) {
        let clamped = if height_px.is_finite() {
            height_px.max(OUTLINE_PROJECT_BOTTOM_MIN_H_PX)
        } else {
            OUTLINE_PROJECT_BOTTOM_DEFAULT_H_PX
        };
        self.project_bottom_height_px = clamped;
    }

    /// Starts the `450ms` highlight flash pulse on `line`.
    #[cfg(test)]
    pub(crate) fn trigger_flash(&mut self, line: u64, now_ms: u64) {
        self.flash = Some(OutlineFlashState {
            target_line: line.max(1),
            started_ms: now_ms,
        });
    }

    /// Produces visible rows with initialism fuzzy filtering and `follow-cursor` auto-expand.
    #[must_use]
    pub(crate) fn flatten_visible(&mut self, cursor_line: Option<u64>) -> Vec<FlatOutlineRow> {
        let active_id = if self.follow_cursor {
            cursor_line.and_then(|line| {
                let mut ancestors = Vec::new();
                let found = find_deepest_enclosing(&self.nodes, line, &mut ancestors);
                if found.is_some() {
                    for anc in ancestors {
                        self.collapsed_ids.remove(&anc);
                    }
                }
                found
            })
        } else {
            None
        };
        let query = self.filter_query.trim();
        let mut out = Vec::new();
        flatten_nodes(
            &self.nodes,
            0,
            query,
            &self.collapsed_ids,
            active_id.as_deref(),
            &mut out,
        );
        out
    }

    fn prune_collapsed(&mut self) {
        let mut live = BTreeSet::new();
        collect_ids(&self.nodes, &mut live);
        self.collapsed_ids.retain(|id| live.contains(id));
    }
}

/// Returns whether `name` matches `query` by substring, initialism (`wba -> WorkbenchApp`), or subsequence.
#[must_use]
pub(crate) fn matches_initialism_fuzzy(name: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let name_lower = name.to_ascii_lowercase();
    let q_lower = q.to_ascii_lowercase();
    if name_lower.contains(&q_lower) || extract_initials(name).contains(&q_lower) {
        return true;
    }
    let mut chars = name_lower.chars();
    for qc in q_lower.chars() {
        if !chars.any(|nc| nc == qc) {
            return false;
        }
    }
    true
}

fn collect_ids(nodes: &[OutlineNode], out: &mut BTreeSet<String>) {
    for node in nodes {
        out.insert(node.id.clone());
        collect_ids(&node.children, out);
    }
}

fn find_deepest_enclosing(
    nodes: &[OutlineNode],
    cursor_line: u64,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    let mut best: Option<(u64, String, Vec<String>)> = None;
    for node in nodes {
        if node.line <= cursor_line {
            let mut sub_anc = ancestors.clone();
            sub_anc.push(node.id.clone());
            if let Some(child_hit) = find_deepest_enclosing(&node.children, cursor_line, &mut sub_anc)
            {
                best = Some((cursor_line, child_hit, sub_anc));
            } else {
                best = match best {
                    Some((prev_line, prev_id, prev_anc)) if prev_line > node.line => {
                        Some((prev_line, prev_id, prev_anc))
                    }
                    _ => Some((node.line, node.id.clone(), ancestors.clone())),
                };
            }
        }
    }
    best.map(|(_, id, found_anc)| {
        *ancestors = found_anc;
        id
    })
}

fn flatten_nodes(
    nodes: &[OutlineNode],
    depth: usize,
    query: &str,
    collapsed: &BTreeSet<String>,
    active_id: Option<&str>,
    out: &mut Vec<FlatOutlineRow>,
) {
    for node in nodes {
        let self_match = matches_initialism_fuzzy(&node.name, query);
        let has_descendant_match = !query.is_empty() && any_descendant_matches(&node.children, query);
        if !query.is_empty() && !self_match && !has_descendant_match {
            continue;
        }
        let is_collapsed = query.is_empty() && collapsed.contains(&node.id);
        out.push(FlatOutlineRow {
            id: node.id.clone(),
            name: node.name.clone(),
            kind: node.kind.clone(),
            line: node.line,
            col: node.col,
            depth,
            has_children: !node.children.is_empty(),
            collapsed: is_collapsed,
            active_cursor: active_id == Some(node.id.as_str()),
        });
        if !is_collapsed && !node.children.is_empty() {
            flatten_nodes(&node.children, depth + 1, query, collapsed, active_id, out);
        }
    }
}

fn any_descendant_matches(nodes: &[OutlineNode], query: &str) -> bool {
    nodes.iter().any(|n| {
        matches_initialism_fuzzy(&n.name, query) || any_descendant_matches(&n.children, query)
    })
}

fn extract_initials(name: &str) -> String {
    let mut out = String::new();
    let mut prev_is_boundary = true;
    for ch in name.chars() {
        if !ch.is_alphanumeric() {
            prev_is_boundary = true;
            continue;
        }
        if prev_is_boundary || ch.is_ascii_uppercase() {
            out.push(ch.to_ascii_lowercase());
        }
        prev_is_boundary = false;
    }
    out
}
