// @author kongweiguang

//! Redacted semantic and presentation snapshots for the workbench controller.

use kode_buffer::SavePhase;
use kode_buffer::TextEncoding;
use kpui::types::RowKey;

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

/// Workbench values needed by chrome emission; file contents are limited to visible editor lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkbenchView {
    pub(crate) title: String,
    pub(crate) explorer_rows: Vec<(RowKey, String, u16)>,
    pub(crate) editor_lines: Vec<String>,
    pub(crate) branch: String,
    pub(crate) changes: usize,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) encoding: &'static str,
    pub(crate) vim_badge: Option<&'static str>,
    pub(crate) preview_label: &'static str,
    pub(crate) terminal_label: &'static str,
}

/// Uses stable encoding labels in product chrome rather than implementation debug strings.
pub(crate) const fn encoding_label(encoding: TextEncoding) -> &'static str {
    match encoding {
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Utf16Le => "UTF-16 LE",
        TextEncoding::Utf16Be => "UTF-16 BE",
        TextEncoding::Gbk => "GBK",
        TextEncoding::Gb18030 => "GB18030",
        TextEncoding::ShiftJis => "Shift-JIS",
    }
}
