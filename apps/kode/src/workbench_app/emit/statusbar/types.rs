// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical Wave C statusbar geometry constants, snapshot model, and progressive collapse solver.

use std::path::PathBuf;

use kpui::prelude::IconId;

use crate::workbench_app::shell_state::{StatusItemId, StatusbarVisibility};

#[allow(unused_imports, reason = "Documented blueprint token referenced by breadcrumb styling and tests")]
pub(crate) use crate::workbench_app::chrome::tokens::{
    RADIUS_ROW as STATUS_PILL_RADIUS_PX, STATUS_BREADCRUMB_CHEVRON_PX as BREADCRUMB_CHEVRON_PX,
    STATUS_BREADCRUMB_GAP_PX as BREADCRUMB_GAP_PX, STATUS_CURSOR_PILL_W_PX as CURSOR_PILL_WIDTH_PX,
    STATUS_DIAG_PILL_W_PX as DIAG_PILL_WIDTH_PX,
    STATUS_ENCODING_PILL_W_PX as ENCODING_PILL_WIDTH_PX, STATUS_EOL_PILL_W_PX as EOL_PILL_WIDTH_PX,
    STATUS_FONT_SIZE_PILL_W_PX as FONT_SIZE_PILL_WIDTH_PX, STATUS_HEIGHT as STATUS_HEIGHT_PX,
    STATUS_INDENT_PILL_W_PX as INDENT_PILL_WIDTH_PX,
    STATUS_LANGUAGE_PILL_MAX_W_PX as LANGUAGE_PILL_MAX_WIDTH_PX,
    STATUS_LSP_PILL_W_PX as LSP_PILL_WIDTH_PX,
    STATUS_MIN_BREADCRUMB_W_PX as MIN_BREADCRUMB_WIDTH_PX,
    STATUS_NOTICE_PILL_MAX_W_PX as NOTICE_PILL_MAX_WIDTH_PX, STATUS_PAD_X_PX, STATUS_PILL_GAP_PX,
    STATUS_PILL_H as STATUS_PILL_HEIGHT_PX, STATUS_SELECTION_PILL_W_PX as SELECTION_PILL_WIDTH_PX,
};

/// Semantic kind of one interactive breadcrumb segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    Dir(PathBuf),
    File(PathBuf),
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Consumed by Wave F LSP documentSymbol breadcrumbs.")
    )]
    Symbol { line: u64, col: u64 },
}

/// One interactive breadcrumb segment (directory, file, or document symbol tail).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BreadcrumbSegment {
    pub(crate) label: String,
    pub(crate) kind: SegmentKind,
    pub(crate) icon: IconId,
}

/// Concise LSP status pill state surfaced on the right side of the statusbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LspBadgeState {
    #[default]
    Hidden,
    Ready,
    #[allow(dead_code, reason = "Consumed by Wave F LSP indexing status.")]
    Indexing,
    Error,
}

/// Optional non-blocking notice badge surfaced on the right side of the statusbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoticeBadge {
    pub(crate) label: String,
    pub(crate) is_error: bool,
}

/// Complete snapshot fed into the Wave C statusbar layout solver and emitter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatusSnapshot {
    pub(crate) errors: usize,
    pub(crate) warnings: usize,
    pub(crate) breadcrumbs: Vec<BreadcrumbSegment>,
    pub(crate) selection_summary: Option<String>,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_col: u64,
    pub(crate) indent_label: String,
    pub(crate) eol: &'static str,
    pub(crate) encoding: &'static str,
    pub(crate) language: &'static str,
    pub(crate) code_font_size_px: u8,
    pub(crate) lsp_state: LspBadgeState,
    pub(crate) notice: Option<NoticeBadge>,
    pub(crate) has_active_document: bool,
}

/// Graceful Wave C data source trait allowing Wave F LSP integration without blocking.
pub(crate) trait StatusDataSource {
    /// Returns `(errors, warnings)` counts for the active scope.
    #[allow(dead_code, reason = "Consumed by Wave F LSP diagnostics integration.")]
    fn diagnostic_counts(&self) -> (usize, usize) {
        (0, 0)
    }

    /// Returns up to 2 symbol breadcrumb segments representing the cursor enclosure.
    fn symbol_tail(&self) -> Vec<BreadcrumbSegment> {
        Vec::new()
    }
}

/// Default no-LSP data source used gracefully until Wave F attaches real document symbols.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EmptyStatusDataSource;

impl StatusDataSource for EmptyStatusDataSource {}

/// Computed horizontal geometry for one visible right-side statusbar pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StatusPillPlacement {
    pub(crate) item: StatusItemId,
    pub(crate) origin_x: f32,
    pub(crate) width: f32,
}

/// Complete deterministic layout output for one statusbar width and snapshot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StatusbarLayout {
    pub(crate) show_diagnostics: bool,
    pub(crate) diagnostics_x: f32,
    pub(crate) diagnostics_width: f32,
    pub(crate) show_breadcrumbs: bool,
    pub(crate) breadcrumb_x: f32,
    pub(crate) breadcrumb_width: f32,
    /// Ordered left-to-right for rendering; `origin_x` is anchored from the right edge.
    pub(crate) right_pills: Vec<StatusPillPlacement>,
    /// Right-side items suppressed purely due to narrow viewport width.
    pub(crate) dropped_items: Vec<StatusItemId>,
}

/// Returns the fixed or maximum reserved pixel width for one right-side statusbar pill.
///
/// Fixed widths ensure moving the cursor (`Ln 1, Col 1 -> Ln 12345, Col 88`) or cycling code
/// font sizes (`14px..24px`) never shifts neighboring pills horizontally.
pub(crate) fn reserved_pill_width(item: StatusItemId, snapshot: &StatusSnapshot) -> f32 {
    match item {
        StatusItemId::Diagnostics => DIAG_PILL_WIDTH_PX,
        StatusItemId::Breadcrumbs => MIN_BREADCRUMB_WIDTH_PX,
        StatusItemId::Notice => snapshot
            .notice
            .as_ref()
            .map_or(0.0, |_| NOTICE_PILL_MAX_WIDTH_PX),
        StatusItemId::Selection => snapshot
            .selection_summary
            .as_ref()
            .map_or(0.0, |_| SELECTION_PILL_WIDTH_PX),
        StatusItemId::LspStatus => match snapshot.lsp_state {
            LspBadgeState::Hidden => 0.0,
            LspBadgeState::Ready | LspBadgeState::Indexing | LspBadgeState::Error => {
                LSP_PILL_WIDTH_PX
            }
        },
        StatusItemId::CodeFontSize => FONT_SIZE_PILL_WIDTH_PX,
        StatusItemId::Language => {
            if snapshot.has_active_document {
                LANGUAGE_PILL_MAX_WIDTH_PX
            } else {
                0.0
            }
        }
        StatusItemId::Encoding => {
            if snapshot.has_active_document {
                ENCODING_PILL_WIDTH_PX
            } else {
                0.0
            }
        }
        StatusItemId::Eol => {
            if snapshot.has_active_document {
                EOL_PILL_WIDTH_PX
            } else {
                0.0
            }
        }
        StatusItemId::Indent => {
            if snapshot.has_active_document {
                INDENT_PILL_WIDTH_PX
            } else {
                0.0
            }
        }
        StatusItemId::CursorPos => {
            if snapshot.has_active_document {
                CURSOR_PILL_WIDTH_PX
            } else {
                0.0
            }
        }
    }
}

/// Solves statusbar pill retention and exact right-edge-anchored `origin_x` coordinates.
pub(crate) fn compute_statusbar_layout(
    viewport_width_px: f32,
    visibility: StatusbarVisibility,
    snapshot: &StatusSnapshot,
) -> StatusbarLayout {
    let inner_width = (viewport_width_px - 2.0 * STATUS_PAD_X_PX).max(0.0);
    let show_diagnostics = visibility.is_visible(StatusItemId::Diagnostics);
    let diagnostics_width = if show_diagnostics {
        DIAG_PILL_WIDTH_PX
    } else {
        0.0
    };
    let show_breadcrumbs = visibility.is_visible(StatusItemId::Breadcrumbs);
    let min_crumb = if show_breadcrumbs {
        MIN_BREADCRUMB_WIDTH_PX
    } else {
        0.0
    };

    // Keep candidates ordered lowest-priority-first so dropping from index 0 matches §4.3.
    let mut active: Vec<(StatusItemId, f32)> = StatusItemId::RIGHT_PRIORITY_ORDER
        .into_iter()
        .filter(|&item| visibility.is_visible(item))
        .filter_map(|item| {
            let width = reserved_pill_width(item, snapshot);
            (width > 0.0).then_some((item, width))
        })
        .collect();
    let mut dropped_items = Vec::new();

    while active.len() > 1 {
        let right_total = total_right_width(&active);
        if diagnostics_width + right_total + min_crumb <= inner_width {
            break;
        }
        if active[0].0 == StatusItemId::CursorPos {
            break;
        }
        let (dropped, _) = active.remove(0);
        dropped_items.push(dropped);
    }

    let right_total = total_right_width(&active);
    let breadcrumb_x = STATUS_PAD_X_PX + diagnostics_width;
    let breadcrumb_width = (inner_width - diagnostics_width - right_total).max(0.0);

    // Anchor each right pill backward from the right edge so widths stay 100% invariant.
    let mut right_edge = (viewport_width_px - STATUS_PAD_X_PX).max(STATUS_PAD_X_PX);
    let mut right_pills = Vec::with_capacity(active.len());
    for &(item, width) in active.iter().rev() {
        let origin_x = right_edge - width;
        right_pills.push(StatusPillPlacement {
            item,
            origin_x,
            width,
        });
        right_edge = origin_x - STATUS_PILL_GAP_PX;
    }
    right_pills.reverse();

    StatusbarLayout {
        show_diagnostics,
        diagnostics_x: STATUS_PAD_X_PX,
        diagnostics_width,
        show_breadcrumbs,
        breadcrumb_x,
        breadcrumb_width,
        right_pills,
        dropped_items,
    }
}

/// Sums pill widths plus inter-pill gaps for one ordered right-side pill list.
fn total_right_width(items: &[(StatusItemId, f32)]) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let widths: f32 = items.iter().map(|&(_, width)| width).sum();
    let gaps = STATUS_PILL_GAP_PX * items.len().saturating_sub(1) as f32;
    widths + gaps
}
