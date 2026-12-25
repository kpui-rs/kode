// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive breadcrumb parsing, middle-ellipsis collapsing, and generation-gated dir dropdown.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kpui::prelude::IconId;

use super::types::{BREADCRUMB_GAP_PX, BreadcrumbSegment, SegmentKind};

/// Approximate per-character width used solely for deterministic breadcrumb overflow budgets.
const CHAR_EST_PX: f32 = 7.0;
/// Horizontal padding inside each clickable breadcrumb pill (`4px * 2`).
const SEGMENT_PAD_X_PX: f32 = 8.0;
/// Estimated width of the clickable middle-collapse ellipsis segment (`…`).
const ELLIPSIS_SEGMENT_WIDTH_PX: f32 = 22.0;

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

/// Parses a path string plus optional symbol tail into typed breadcrumb segments.
pub(crate) fn parse_breadcrumb_segments(
    raw: &str,
    symbols: &[BreadcrumbSegment],
) -> Vec<BreadcrumbSegment> {
    let parts: Vec<&str> = raw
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
                IconId::File
            } else {
                IconId::Folder
            },
        });
    }
    for symbol in symbols.iter().take(2) {
        out.push(symbol.clone());
    }
    out
}

/// Collapses intermediate directory segments closest to root first when width overflows.
///
/// Always retains the filename segment and the last symbol segment (when present) so users
/// never lose track of the active document or enclosing function.
pub(crate) fn collapse_breadcrumb_segments(
    segments: &[BreadcrumbSegment],
    available_width_px: f32,
) -> Vec<CollapsedSegment> {
    if segments.is_empty() {
        return Vec::new();
    }
    let full_width = measure_segments(segments);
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
        .rposition(|seg| matches!(seg.kind, SegmentKind::File(_)))
        .unwrap_or_else(|| segments.len() - 1);

    let mut hidden_end = 0usize;
    let max_hidden_end = file_idx;
    while hidden_end < max_hidden_end {
        hidden_end += 1;
        let candidate = build_collapsed(segments, 1, hidden_end);
        if measure_collapsed(&candidate) <= available_width_px {
            return candidate;
        }
    }
    // Fall back to keeping root + ellipsis + file/symbol tail when still tight.
    if file_idx >= 1 {
        build_collapsed(segments, 0, file_idx)
    } else {
        vec![CollapsedSegment::Item {
            original_index: file_idx,
            segment: segments[file_idx].clone(),
        }]
    }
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

/// Estimates width of one raw segment slice including chevron separator gaps.
fn measure_segments(segments: &[BreadcrumbSegment]) -> f32 {
    if segments.is_empty() {
        return 0.0;
    }
    let items: f32 = segments.iter().map(estimate_segment_width).sum();
    let gaps = BREADCRUMB_GAP_PX * segments.len().saturating_sub(1) as f32;
    items + gaps
}

/// Estimates width of a collapsed segment list including chevron separator gaps.
fn measure_collapsed(segments: &[CollapsedSegment]) -> f32 {
    if segments.is_empty() {
        return 0.0;
    }
    let items: f32 = segments
        .iter()
        .map(|entry| match entry {
            CollapsedSegment::Item { segment, .. } => estimate_segment_width(segment),
            CollapsedSegment::Ellipsis { .. } => ELLIPSIS_SEGMENT_WIDTH_PX,
        })
        .sum();
    let gaps = BREADCRUMB_GAP_PX * segments.len().saturating_sub(1) as f32;
    items + gaps
}

/// Estimates horizontal span of a single breadcrumb label pill.
fn estimate_segment_width(segment: &BreadcrumbSegment) -> f32 {
    let chars = segment.label.chars().count().max(1) as f32;
    let icon_w = if matches!(segment.kind, SegmentKind::Symbol { .. }) {
        16.0
    } else {
        0.0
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
    dir_gen: u64,
    cancel_token: Option<Arc<AtomicBool>>,
}

impl BreadcrumbDropdownState {
    /// Returns the active monotonic generation token for validating async directory loads.
    #[cfg(test)]
    #[allow(dead_code, reason = "Inspected by async race tests and future IO workers.")]
    pub(crate) const fn dir_gen(&self) -> u64 {
        self.dir_gen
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
                self.entries = entries;
                self.error = None;
                self.selected = 0;
            }
            Err(message) => {
                self.entries.clear();
                self.error = Some(message);
                self.selected = 0;
            }
        }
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
    }

    /// Signals cancellation for the currently active IO task, if one exists.
    fn cancel_inflight(&mut self) {
        if let Some(token) = self.cancel_token.take() {
            token.store(true, Ordering::Release);
        }
    }
}

/// Reads directory siblings synchronously for background workers or headless tests.
///
/// Honors `cancel` between entries and sorts directories before files case-insensitively.
#[allow(
    dead_code,
    reason = "Used by Wave C breadcrumb IO worker and deterministic unit tests."
)]
pub(crate) fn list_dir_entries_sync(
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<BreadcrumbDropdownEntry>, String> {
    let reader = std::fs::read_dir(dir)
        .map_err(|error| format!("无法读取目录 {}: {error}", dir.display()))?;
    let mut entries = Vec::new();
    for item in reader {
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".to_owned());
        }
        let Ok(entry) = item else {
            continue;
        };
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
        let label = entry.file_name().to_string_lossy().into_owned();
        entries.push(BreadcrumbDropdownEntry {
            label,
            path,
            is_dir,
            line: None,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
    });
    Ok(entries)
}
