// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical Wave C statusbar geometry constants, snapshot model, and progressive collapse solver.

use crate::icons::KodeIcon;
use std::path::PathBuf;

use crate::workbench_app::shell_state::{StatusItemId, StatusbarVisibility};

#[allow(
    unused_imports,
    reason = "Shared statusbar geometry tokens are consumed by styles and tests"
)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    RADIUS_ROW as STATUS_PILL_RADIUS_PX, STATUS_BREADCRUMB_CHEVRON_PX as BREADCRUMB_CHEVRON_PX,
    STATUS_BREADCRUMB_GAP_PX as BREADCRUMB_GAP_PX, STATUS_HEIGHT as STATUS_HEIGHT_PX,
    STATUS_MIN_BREADCRUMB_W_PX as MIN_BREADCRUMB_WIDTH_PX, STATUS_PAD_X_PX, STATUS_PILL_GAP_PX,
    STATUS_PILL_HEIGHT_PX, STATUS_PILL_PAD_X_PX,
};

/// Semantic kind of one interactive breadcrumb segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    Dir(PathBuf),
    File(PathBuf),
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Consumed by Wave F LSP documentSymbol breadcrumbs."
        )
    )]
    Symbol {
        line: u64,
        col: u64,
    },
}

/// One interactive breadcrumb segment (directory, file, or document symbol tail).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BreadcrumbSegment {
    pub(crate) label: String,
    pub(crate) kind: SegmentKind,
    pub(crate) icon: KodeIcon,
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

/// Estimates compact right-side pill widths from their current labels and fixed six-pixel insets.
///
/// The solver uses the same intrinsic content sizing as emission, with conservative text advances
/// so localization or wide glyphs do not make the right cluster collide with compressed breadcrumbs.
pub(crate) fn reserved_pill_width(item: StatusItemId, snapshot: &StatusSnapshot) -> f32 {
    match item {
        StatusItemId::Diagnostics => diagnostics_pill_width(snapshot),
        StatusItemId::Breadcrumbs => MIN_BREADCRUMB_WIDTH_PX,
        StatusItemId::Notice => snapshot
            .notice
            .as_ref()
            .map_or(0.0, |notice| padded_text_width(&notice.label)),
        StatusItemId::Selection => 0.0,
        StatusItemId::LspStatus => match snapshot.lsp_state {
            LspBadgeState::Hidden => 0.0,
            LspBadgeState::Ready => icon_pill_width("Ready"),
            LspBadgeState::Indexing => icon_pill_width("Indexing"),
            LspBadgeState::Error => icon_pill_width("Error"),
        },
        StatusItemId::CodeFontSize => {
            padded_ascii_width(decimal_digit_count(u64::from(snapshot.code_font_size_px)) + 2)
        }
        StatusItemId::Language => {
            if snapshot.has_active_document {
                padded_text_width(snapshot.language)
            } else {
                0.0
            }
        }
        StatusItemId::Encoding => {
            if snapshot.has_active_document {
                padded_text_width(snapshot.encoding)
            } else {
                0.0
            }
        }
        StatusItemId::Eol => {
            if snapshot.has_active_document {
                padded_text_width(snapshot.eol)
            } else {
                0.0
            }
        }
        StatusItemId::Indent => {
            if snapshot.has_active_document {
                padded_text_width(&snapshot.indent_label)
            } else {
                0.0
            }
        }
        StatusItemId::CursorPos => {
            if snapshot.has_active_document {
                cursor_pill_width(snapshot)
            } else {
                0.0
            }
        }
    }
}

/// Estimates the diagnostics badge from its two icons, counts, inner gaps, and pill padding.
fn diagnostics_pill_width(snapshot: &StatusSnapshot) -> f32 {
    let count_chars =
        decimal_digit_count(snapshot.errors as u64) + decimal_digit_count(snapshot.warnings as u64);
    STATUS_PILL_PAD_X_PX * 2.0
        + 2.0 * (STATUS_ICON_WIDTH_PX + STATUS_CONTENT_GAP_PX)
        + STATUS_CONTENT_GAP_PX
        + STATUS_ASCII_ADVANCE_PX * count_chars as f32
}

/// Estimates the cursor label using a stable reserved width independent of live cursor digits.
///
/// Tabular figures (`tnum`) make every digit the same advance, and reserving fixed line/column
/// digit slots keeps the emitted pill width invariant as the cursor moves `9 -> 10 -> 99 -> 100`,
/// so flex-laid-out sibling statusbar items never jitter. A wider fixed slot is reserved while a
/// selection is active so selection text never crowds neighbouring pills either.
fn cursor_pill_width(snapshot: &StatusSnapshot) -> f32 {
    if snapshot.selection_summary.is_some() {
        CURSOR_SELECTED_PILL_W_PX
    } else {
        CURSOR_RESERVED_PILL_W_PX
    }
}

/// Reserved line-number digit slots so the cursor pill never resizes for common files.
const CURSOR_LINE_SLOT_DIGITS: usize = 4;
/// Reserved column-number digit slots so the cursor pill never resizes for common files.
const CURSOR_COL_SLOT_DIGITS: usize = 3;
/// Extra reserved characters for the `(N selected)` suffix so selection never jitters siblings.
const CURSOR_SELECTION_SLOT_CHARS: usize = 14;

/// Fixed cursor pill width for the plain `Ln NNNN, Col NNN` label.
pub(crate) const CURSOR_RESERVED_PILL_W_PX: f32 = STATUS_PILL_PAD_X_PX * 2.0
    + STATUS_ASCII_ADVANCE_PX * (9 + CURSOR_LINE_SLOT_DIGITS + CURSOR_COL_SLOT_DIGITS) as f32;

/// Fixed cursor pill width when a selection count is shown beside the cursor position.
pub(crate) const CURSOR_SELECTED_PILL_W_PX: f32 = CURSOR_RESERVED_PILL_W_PX
    + STATUS_CONTENT_GAP_PX
    + STATUS_ASCII_ADVANCE_PX * CURSOR_SELECTION_SLOT_CHARS as f32;

/// Estimates padded label width using conservative ASCII and wide-glyph advances.
fn padded_text_width(text: &str) -> f32 {
    STATUS_PILL_PAD_X_PX * 2.0 + estimated_text_width(text)
}

/// Estimates a padded icon-and-label pill with the same compact content gap as statusbar styles.
fn icon_pill_width(text: &str) -> f32 {
    padded_text_width(text) + STATUS_ICON_WIDTH_PX + STATUS_CONTENT_GAP_PX
}

/// Estimates a content string without allocating a temporary formatted label.
fn estimated_text_width(text: &str) -> f32 {
    text.chars().fold(0.0, |width, character| {
        width
            + if character.is_ascii() {
                STATUS_ASCII_ADVANCE_PX
            } else {
                STATUS_WIDE_ADVANCE_PX
            }
    })
}

/// Estimates ASCII-only content such as line and column labels or the code font size.
fn padded_ascii_width(characters: usize) -> f32 {
    STATUS_PILL_PAD_X_PX * 2.0 + STATUS_ASCII_ADVANCE_PX * characters as f32
}

/// Returns the number of decimal digits needed to render an unsigned integer, including zero.
fn decimal_digit_count(mut value: u64) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

const STATUS_ASCII_ADVANCE_PX: f32 = 6.5;
const STATUS_WIDE_ADVANCE_PX: f32 = 11.5;
const STATUS_ICON_WIDTH_PX: f32 = 14.0;
const STATUS_CONTENT_GAP_PX: f32 = 3.0;

/// Solves statusbar pill retention and exact right-edge-anchored `origin_x` coordinates.
pub(crate) fn compute_statusbar_layout(
    viewport_width_px: f32,
    visibility: StatusbarVisibility,
    snapshot: &StatusSnapshot,
) -> StatusbarLayout {
    let inner_width = (viewport_width_px - 2.0 * STATUS_PAD_X_PX).max(0.0);
    let show_diagnostics = visibility.is_visible(StatusItemId::Diagnostics);
    let diagnostics_width = if show_diagnostics {
        reserved_pill_width(StatusItemId::Diagnostics, snapshot)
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
