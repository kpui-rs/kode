// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive breadcrumb parsing, middle-ellipsis collapsing, and generation-gated dir dropdown.

use crate::icons::KodeIcon;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::types::{BREADCRUMB_GAP_PX, BreadcrumbSegment, SegmentKind};

use crate::workbench_app::chrome::tokens::{
    BREADCRUMB_CHAR_EST_PX as CHAR_EST_PX,
    BREADCRUMB_ELLIPSIS_W_PX as ELLIPSIS_SEGMENT_WIDTH_PX,
    BREADCRUMB_SEGMENT_PAD_X_PX as SEGMENT_PAD_X_PX,
};

/// Uniform square pixel dimension for file and symbol icons rendered inside breadcrumb pills.
pub(crate) const BREADCRUMB_ICON_PX: f32 = 13.0;

/// Horizontal footprint reserved in width estimates for a file, special, or symbol icon + gap.
const BREADCRUMB_ICON_ADVANCE_PX: f32 = 16.0;

/// One row displayed inside a breadcrumb directory or symbol dropdown menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BreadcrumbDropdownEntry {
    pub(crate) label: String,
    pub(crate) path: PathBuf,
    pub(crate) is_dir: bool,
    pub(crate) line: Option<u64>,
}

/// Display-ready breadcrumb strip after optional middle-directory collapse to `…`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CollapsedSegment {
    /// Concrete directory, file, or symbol segment referencing its index in the original slice.
    Item {
        original_index: usize,
        segment: BreadcrumbSegment,
    },
    /// Collapsed run of intermediate directories rendered as a clickable `…` button.
    Ellipsis {
        hidden_paths: Vec<String>,
    },
}

/// Returns whether a tab display path identifies an unsaved in-memory `Untitled-*` buffer.
#[must_use]
pub(crate) fn is_untitled_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "Untitled"
        || trimmed
            .strip_prefix("Untitled-")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Builds a single non-filesystem breadcrumb segment for `Welcome`, `Settings`, or `Untitled`.
#[must_use]
pub(crate) fn special_breadcrumb(
    label: String,
    icon: KodeIcon,
    symbols: &[BreadcrumbSegment],
) -> Vec<BreadcrumbSegment> {
    let mut out = Vec::with_capacity(1 + symbols.len().min(2));
    out.push(BreadcrumbSegment {
        label,
        kind: SegmentKind::Special,
        icon,
    });
    for symbol in symbols.iter().take(2) {
        out.push(symbol.clone());
    }
    out
}

/// Parses a path string plus optional symbol tail into typed breadcrumb segments.
///
/// Always strips Windows verbatim prefixes via `kode_core::format_display_path` so UI trails
/// never leak `\\?\` segments, and classifies `Welcome` / `Untitled-*` as `SegmentKind::Special`.
pub(crate) fn parse_breadcrumb_segments(
    raw: &str,
    symbols: &[BreadcrumbSegment],
) -> Vec<BreadcrumbSegment> {
    let cleaned = kode_core::format_display_path(Path::new(raw));
    let trimmed = cleaned.trim();
    if trimmed == "Welcome" {
        return special_breadcrumb(trimmed.to_owned(), KodeIcon::File, &[]);
    }
    if is_untitled_path(trimmed) {
        return special_breadcrumb(trimmed.to_owned(), KodeIcon::File, symbols);
    }
    let parts: Vec<&str> = cleaned
        .split(['/', '\\'])
        .flat_map(|seg| seg.split(" > "))
        .flat_map(|seg| seg.split(" › "))
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(parts.len() + symbols.len().min(2));
    let mut running = PathBuf::new();
    let last_idx = parts.len() - 1;
    for (idx, part) in parts.iter().enumerate() {
        running.push(part);
        let is_file = idx == last_idx;
        out.push(BreadcrumbSegment {
            label: (*part).to_owned(),
            kind: if is_file {
                SegmentKind::File(running.clone())
            } else {
                SegmentKind::Dir(running.clone())
            },
            icon: if is_file {
                KodeIcon::File
            } else {
                KodeIcon::Folder
            },
        });
    }
    for symbol in symbols.iter().take(2) {
        out.push(symbol.clone());
    }
    out
}

/// Collapses leading directory segments to `…` via `kpui::kit::BreadcrumbBar` when width overflows.
///
/// Reserves width for the active filename and enclosing symbol tail so narrow viewports never clip
/// or collide with right-side statusbar pills while preserving interactive segment actions.
pub(crate) fn collapse_breadcrumb_segments(
    segments: &[BreadcrumbSegment],
    available_width_px: f32,
) -> Vec<CollapsedSegment> {
    if segments.is_empty() {
        return Vec::new();
    }
    let full_bar = build_kit_breadcrumb_bar(segments, f32::INFINITY);
    let full_width = full_bar.layout_summary().estimated_width_px();
    if full_width <= available_width_px || segments.len() <= 2 {
        return segments
            .iter()
            .cloned()
            .enumerate()
            .map(|(original_index, segment)| CollapsedSegment::Item {
                original_index,
                segment,
            })
            .collect();
    }

    let file_idx = segments
        .iter()
        .rposition(|seg| matches!(seg.kind, SegmentKind::File(_) | SegmentKind::Special))
        .unwrap_or_else(|| segments.len() - 1);

    if file_idx == 0 {
        return segments
            .iter()
            .cloned()
            .enumerate()
            .map(|(original_index, segment)| CollapsedSegment::Item {
                original_index,
                segment,
            })
            .collect();
    }

    // Reserve the trailing symbol segments so `kpui::kit::BreadcrumbBar` compacts only leading dirs.
    let tail_segments = &segments[file_idx + 1..];
    let tail_width = if tail_segments.is_empty() {
        0.0
    } else {
        let tail_bar = build_kit_breadcrumb_bar(tail_segments, f32::INFINITY);
        tail_bar.layout_summary().estimated_width_px() + BREADCRUMB_GAP_PX
    };
    let prefix_budget = (available_width_px - tail_width).max(0.0);
    let prefix_bar = build_kit_breadcrumb_bar(&segments[..=file_idx], prefix_budget);
    let hidden_end = prefix_bar.layout_summary().collapsed_count().min(file_idx);
    if hidden_end == 0 {
        segments
            .iter()
            .cloned()
            .enumerate()
            .map(|(original_index, segment)| CollapsedSegment::Item {
                original_index,
                segment,
            })
            .collect()
    } else {
        build_collapsed(segments, 0, hidden_end)
    }
}

/// Adapts Kode breadcrumb segments with measured pill widths into a `kpui::kit::BreadcrumbBar`.
fn build_kit_breadcrumb_bar(
    segments: &[BreadcrumbSegment],
    max_width_px: f32,
) -> kpui::kit::BreadcrumbBar {
    let kit_segments = segments
        .iter()
        .map(|seg| {
            kpui::kit::BreadcrumbSegment::new(seg.label.clone())
                .with_width_px(estimate_segment_width(seg))
        })
        .collect();
    let config = kpui::kit::BreadcrumbBarConfig::new(kit_segments)
        .with_max_width_px(max_width_px)
        .with_ellipsis_width_px(ELLIPSIS_SEGMENT_WIDTH_PX)
        .with_separator_width_px(BREADCRUMB_GAP_PX);
    kpui::kit::BreadcrumbBar::new(config)
}

/// Builds a collapsed segment list replacing `start..end` with a single `…` button.
fn build_collapsed(
    segments: &[BreadcrumbSegment],
    start: usize,
    end: usize,
) -> Vec<CollapsedSegment> {
    let mut out = Vec::with_capacity(segments.len());
    for (idx, seg) in segments.iter().enumerate() {
        if idx == start && end > start {
            let hidden_paths = segments[start..end]
                .iter()
                .map(|s| s.label.clone())
                .collect();
            out.push(CollapsedSegment::Ellipsis { hidden_paths });
        }
        if idx >= start && idx < end {
            continue;
        }
        out.push(CollapsedSegment::Item {
            original_index: idx,
            segment: seg.clone(),
        });
    }
    out
}

/// Estimates horizontal span of a single breadcrumb label pill including icon width when shown.
fn estimate_segment_width(segment: &BreadcrumbSegment) -> f32 {
    let chars = segment.label.chars().count().max(1) as f32;
    let icon_w = match segment.kind {
        SegmentKind::Dir(_) => 0.0,
        SegmentKind::File(_) | SegmentKind::Special | SegmentKind::Symbol { .. } => {
            BREADCRUMB_ICON_ADVANCE_PX
        }
    };
    SEGMENT_PAD_X_PX + icon_w + chars * CHAR_EST_PX
}

/// Asynchronous breadcrumb dropdown state guarded by a monotonic `dir_gen` race token.
#[derive(Clone, Debug, Default)]
pub(crate) struct BreadcrumbDropdownState {
    pub(crate) open: bool,
    pub(crate) focused_index: Option<usize>,
    pub(crate) target_dir: Option<PathBuf>,
    pub(crate) loading: bool,
    pub(crate) entries: Vec<BreadcrumbDropdownEntry>,
    pub(crate) error: Option<String>,
    pub(crate) filter: String,
    pub(crate) selected: usize,
    preselect_label: Option<String>,
    dir_gen: u64,
    cancel_token: Option<Arc<AtomicBool>>,
}

impl BreadcrumbDropdownState {
    /// Returns the active monotonic generation token for validating async directory loads.
    #[cfg(test)]
    #[allow(dead_code, reason = "Inspected by async breadcrumb race unit tests.")]
    pub(crate) const fn dir_gen(&self) -> u64 {
        self.dir_gen
    }

    /// Records the child/sibling label to highlight once the next directory listing completes.
    pub(crate) fn set_preselect_label(&mut self, label: Option<String>) {
        self.preselect_label = label;
    }

    /// Cancels any previous directory scan and starts a new generation-tagged load request.
    pub(crate) fn begin_load(&mut self, segment_index: usize, dir: PathBuf) -> (u64, Arc<AtomicBool>) {
        self.cancel_inflight();
        self.dir_gen = self.dir_gen.wrapping_add(1).max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_token = Some(Arc::clone(&cancel));
        self.open = true;
        self.focused_index = Some(segment_index);
        self.target_dir = Some(dir);
        self.loading = true;
        self.entries.clear();
        self.error = None;
        self.filter.clear();
        self.selected = 0;
        self.preselect_label = None;
        (self.dir_gen, cancel)
    }

    /// Applies an async directory listing only if `response_gen` matches the latest request.
    ///
    /// Returns `true` when accepted and `false` when rejected as stale/out-of-order.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Invoked by async breadcrumb IO worker completion path.")
    )]
    pub(crate) fn apply_load_result(
        &mut self,
        response_gen: u64,
        result: Result<Vec<BreadcrumbDropdownEntry>, String>,
    ) -> bool {
        if response_gen != self.dir_gen || !self.open {
            return false;
        }
        self.loading = false;
        self.cancel_token = None;
        match result {
            Ok(entries) => {
                self.selected = find_preselected_index(&entries, self.preselect_label.as_deref());
                self.entries = entries;
                self.error = None;
            }
            Err(message) => {
                self.entries.clear();
                self.error = Some(message);
                self.selected = 0;
            }
        }
        self.preselect_label = None;
        true
    }

    /// Closes the dropdown and signals cancellation to any in-flight worker scan.
    pub(crate) fn close(&mut self) {
        self.cancel_inflight();
        self.open = false;
        self.loading = false;
        self.error = None;
        self.focused_index = None;
        self.target_dir = None;
        self.filter.clear();
        self.selected = 0;
        self.preselect_label = None;
    }

    /// Signals cancellation for the currently active IO task, if one exists.
    fn cancel_inflight(&mut self) {
        if let Some(token) = self.cancel_token.take() {
            token.store(true, Ordering::Release);
        }
    }
}

/// Resolves the initial highlighted row matching `target` (exact first, then ASCII-insensitive).
fn find_preselected_index(entries: &[BreadcrumbDropdownEntry], target: Option<&str>) -> usize {
    let Some(target) = target else {
        return 0;
    };
    entries
        .iter()
        .position(|entry| entry.label == target)
        .or_else(|| {
            entries
                .iter()
                .position(|entry| entry.label.eq_ignore_ascii_case(target))
        })
        .unwrap_or(0)
}
