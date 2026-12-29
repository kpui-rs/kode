// @author kongweiguang

//! Redacted semantic snapshots and bounded v7 presentation projections.

mod region_adapters;
mod region_versions;
mod regions;

pub(crate) use self::region_versions::{
    BottomPanelVersion, EditorAreaVersion, LeftPanelVersion, OverlayVersion, RegionVersions,
    RightPanelVersion, StatusVersion, TopbarVersion,
};
#[cfg(test)]
pub(crate) use self::regions::RegionalViews;
pub(crate) use self::regions::{
    BottomPanelView, DockedToolView, EditorAreaView, LeftPanelView, OverlayView, RightPanelView,
    StatusView, TopbarView,
};

use std::collections::BTreeMap;
use std::sync::Arc;

use kode_buffer::{SavePhase, TextEncoding};
use kode_core::services::{CloseNegotiationReport, ViewId};
use kode_git::{BranchList, ChangeTreeEntry, FolderStateSummary, RepoOpState};

use crate::explorer::ExplorerRow;
use crate::search_panel::SearchPanelState;

/// Redacted state exposed to MCP and CLI automation without document bodies or local paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InspectSummary {
    pub(crate) panel_count: usize,
    pub(crate) active_tab: &'static str,
    pub(crate) dirty_tabs: usize,
    pub(crate) diagnostics_count: usize,
    pub(crate) command_count: usize,
    pub(crate) vim_enabled: bool,
    pub(crate) grammar_gen: u64,
    pub(crate) preview_tab: &'static str,
    pub(crate) terminal_open: bool,
    pub(crate) editor_ready: bool,
    pub(crate) quick_open_matches: usize,
    pub(crate) fold_regions: usize,
    pub(crate) outline_symbols: usize,
    pub(crate) preview_items: usize,
    pub(crate) save_phase: SavePhase,
    pub(crate) save_status: &'static str,
}

impl InspectSummary {
    /// Emits only bounded semantic counts and stable panel names for automation consumers.
    pub(crate) fn to_json(&self) -> String {
        format!(
            "{{\"mode\":\"inspect-summary\",\"panel_count\":{},\"active_tab\":\"{}\",\"dirty_tabs\":{},\"diagnostics_count\":{},\"command_count\":{},\"vim_enabled\":{},\"grammar_gen\":{},\"preview_tab\":\"{}\",\"terminal_open\":{},\"editor_ready\":{},\"quick_open_matches\":{},\"fold_regions\":{},\"outline_symbols\":{},\"preview_items\":{},\"save_phase\":\"{:?}\",\"save_status\":\"{}\"}}",
            self.panel_count,
            self.active_tab,
            self.dirty_tabs,
            self.diagnostics_count,
            self.command_count,
            self.vim_enabled,
            self.grammar_gen,
            self.preview_tab,
            self.terminal_open,
            self.editor_ready,
            self.quick_open_matches,
            self.fold_regions,
            self.outline_symbols,
            self.preview_items,
            self.save_phase,
            self.save_status,
        )
    }
}

/// One grapheme-safe syntax range; emission maps its semantic kind to a themed `StyleId`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyntaxSpanView {
    pub(crate) start_byte: u32,
    pub(crate) end_byte: u32,
    pub(crate) kind: SyntaxKind,
}

/// Semantic syntax colors shared by Dark and Light token tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyntaxKind {
    Body,
    Comment,
    Keyword,
    Type,
    Function,
    String,
    Number,
    Attribute,
    Tag,
    MarkdownCode,
}

/// One visible physical editor line read through `line_to_offset` and `read_range`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditorLineView {
    pub(crate) number: u64,
    pub(crate) text: String,
    pub(crate) spans: Vec<SyntaxSpanView>,
    /// True when the line exceeded `MAX_LINE_SLICE_BYTES` and was already horizontally windowed.
    pub(crate) slice_applied: bool,
    /// Absolute byte offset within the document where `text` starts.
    pub(crate) slice_start_byte: u64,
    /// Exact 0-based grapheme column within the line corresponding to `slice_start_byte`.
    pub(crate) slice_start_col: usize,
    /// Byte offset of the active caret relative to `text` when it lies inside this line slice.
    pub(crate) cursor_in_slice: Option<usize>,
}

/// One real registry view shown as a tab, with a display label unique among open tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabView {
    pub(crate) view_id: ViewId,
    pub(crate) label: String,
    pub(crate) path: String,
    pub(crate) active: bool,
    pub(crate) dirty: bool,
    pub(crate) markdown: bool,
}

/// One bounded global-search result row with worker-precomputed snippet (zero UI disk I/O).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchHitView {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) column: u64,
    pub(crate) matched_text: String,
    pub(crate) snippet: Arc<str>,
    pub(crate) snippet_match_bytes: std::ops::Range<usize>,
}

/// Search controller state projected without exposing worker or generation internals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchView {
    pub(crate) state: SearchPanelState,
    pub(crate) hits: Vec<SearchHitView>,
    pub(crate) total_hits: usize,
    pub(crate) files_scanned: usize,
    pub(crate) truncated: bool,
}

/// One live local declaration in the Outline dock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutlineRow {
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) line: u64,
}

/// Error and warning totals safe to show in the branchless statusbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiagnosticCounts {
    pub(crate) errors: usize,
    pub(crate) warnings: usize,
}

/// One of the four close-veto categories and its bounded human-readable details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseCategoryView {
    pub(crate) label: String,
    pub(crate) count: usize,
    pub(crate) details: Vec<String>,
}

/// Complete native in-window close confirmation projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseView {
    pub(crate) categories: [CloseCategoryView; 4],
    pub(crate) has_dirty_documents: bool,
    pub(crate) has_unsavable_dirty: bool,
}

impl CloseView {
    /// Projects all four categories, including empty ones, so approval never hides a blocker class.
    pub(crate) fn from_report(report: &CloseNegotiationReport, has_unsavable_dirty: bool) -> Self {
        Self {
            categories: [
                category(
                    crate::workbench_app::i18n::tr("common-close-cat-dirty-docs"),
                    report.dirty_documents(),
                ),
                category(
                    crate::workbench_app::i18n::tr("common-close-cat-pending-saves"),
                    report.pending_publications(),
                ),
                category(
                    crate::workbench_app::i18n::tr("common-close-cat-active-terminals"),
                    report.active_terminals(),
                ),
                category(
                    crate::workbench_app::i18n::tr("common-close-cat-pending-wal"),
                    report.pending_wal_writes(),
                ),
            ],
            has_dirty_documents: !report.dirty_documents().is_empty(),
            has_unsavable_dirty,
        }
    }
}

/// Pinned structural/heading header shown at the top of the scrolling editor viewport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StickyHeaderView {
    pub(crate) line: u64,
    pub(crate) text: String,
    pub(crate) depth: usize,
}

/// Workbench values needed by chrome emission; contents are limited to visible viewports.
#[derive(Clone, Debug)]
pub(crate) struct WorkbenchView {
    pub(crate) title: String,
    pub(crate) explorer_rows: Vec<ExplorerRow>,
    pub(crate) explorer_total_rows: usize,
    pub(crate) explorer_scroll_offset: usize,
    pub(crate) explorer_intra_row_offset_px: f32,
    pub(crate) editor_lines: Vec<EditorLineView>,
    pub(crate) sticky_headers: Vec<StickyHeaderView>,
    pub(crate) editor_total_lines: u64,
    /// Visible display rows after collapsed folds are removed (drives scrollbar height).
    pub(crate) editor_display_rows: u64,
    /// Per-view structural fold projection; the single source of truth for fold markers and
    /// hidden ranges consumed by emission (never re-scanned from source text).
    pub(crate) folding: kode_editor::FoldingMap,
    pub(crate) editor_error: Option<String>,
    #[cfg(test)]
    pub(crate) editor_scroll_line: u64,
    pub(crate) editor_scroll_col: usize,
    pub(crate) tabs: Vec<TabView>,
    pub(crate) active_path: String,
    pub(crate) breadcrumb: String,
    pub(crate) diff_path: Option<String>,
    pub(crate) has_active_document: bool,
    pub(crate) branch: String,
    #[cfg(test)]
    pub(crate) changes: usize,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) selected_chars: usize,
    pub(crate) encoding: &'static str,
    pub(crate) eol: &'static str,
    pub(crate) language: &'static str,
    pub(crate) vim_badge: Option<&'static str>,
    pub(crate) vim_pending: String,
    pub(crate) vim_ex_line: Option<String>,
    pub(crate) preview_label: &'static str,
    pub(crate) preview_tab_label: Option<String>,
    pub(crate) preview_snapshot: Option<crate::workbench_app::preview::PreviewSnapshot>,
    pub(crate) terminal: crate::workbench_app::terminal::TerminalScreenView,
    pub(crate) search: SearchView,
    pub(crate) outline: Vec<OutlineRow>,
    pub(crate) outline_total: usize,
    pub(crate) commit_entries: Arc<[ChangeTreeEntry]>,
    pub(crate) commit_folders: Arc<BTreeMap<String, FolderStateSummary>>,
    pub(crate) branches: Arc<BranchList>,
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) diagnostics: DiagnosticCounts,
    pub(crate) project_diagnostics: DiagnosticCounts,
    pub(crate) problems_current: Vec<crate::workbench_app::lsp::ProblemItemView>,
    pub(crate) problems_project: Vec<crate::workbench_app::lsp::ProblemItemView>,
    pub(crate) close: Option<CloseView>,
    pub(crate) diff: Option<crate::workbench_app::controller::DiffViewData>,
    pub(crate) git_log: crate::workbench_app::controller::GitLogViewData,
    pub(crate) pane_heights: crate::workbench_app::controller::CommittedPaneHeights,
}

/// Uses stable encoding labels in product chrome rather than implementation debug strings.
pub(crate) const fn encoding_label(encoding: TextEncoding, has_bom: bool) -> &'static str {
    match (encoding, has_bom) {
        (TextEncoding::Utf8, true) => "UTF-8 BOM",
        (TextEncoding::Utf8, false) => "UTF-8",
        (TextEncoding::Utf16Le, _) => "UTF-16 LE",
        (TextEncoding::Utf16Be, _) => "UTF-16 BE",
        (TextEncoding::Gbk, _) => "GBK",
        (TextEncoding::Gb18030, _) => "GB18030",
        (TextEncoding::ShiftJis, _) => "Shift-JIS",
    }
}

/// Converts one close category while bounding detail text to the first four blockers.
fn category(
    label: String,
    blockers: &[kode_core::services::CloseBlocker],
) -> CloseCategoryView {
    CloseCategoryView {
        label,
        count: blockers.len(),
        details: blockers
            .iter()
            .take(4)
            .map(|blocker| blocker.detail().to_string())
            .collect(),
    }
}
