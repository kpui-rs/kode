// @author kongweiguang
#![deny(unsafe_code)]

//! Compact content sizing and progressive collapse regression coverage for the statusbar.

use super::*;
use super::super::types::reserved_pill_width;

/// Confirms cursor content sizing can grow while the last pill stays anchored to the right edge.
#[test]
fn cursor_content_width_tracks_label_and_preserves_right_edge_anchor() {
    let visibility = StatusbarVisibility::all_visible();
    let baseline = compute_statusbar_layout(1280.0, visibility, &sample_snapshot(1, 1, 16));
    let longer = compute_statusbar_layout(1280.0, visibility, &sample_snapshot(12_345, 88, 16));
    let baseline_cursor = baseline
        .right_pills
        .iter()
        .find(|pill| pill.item == StatusItemId::CursorPos)
        .unwrap_or_else(|| panic!("missing cursor pill in baseline layout"));
    let longer_cursor = longer
        .right_pills
        .iter()
        .find(|pill| pill.item == StatusItemId::CursorPos)
        .unwrap_or_else(|| panic!("missing cursor pill in long-label layout"));
    assert!(longer_cursor.width > baseline_cursor.width);
    assert!(
        (longer_cursor.origin_x + longer_cursor.width - 1272.0).abs() < f32::EPSILON,
        "cursor pill must remain anchored at the right statusbar inset"
    );
}

/// Confirms intrinsic pill estimates follow short labels and omit the non-emitted selection slot.
#[test]
fn compact_pill_width_estimates_follow_rendered_content() {
    let snapshot = sample_snapshot(12, 4, 16);
    assert!(reserved_pill_width(StatusItemId::Diagnostics, &snapshot) < 68.0);
    assert!(reserved_pill_width(StatusItemId::CodeFontSize, &snapshot) < 44.0);
    assert!(reserved_pill_width(StatusItemId::Indent, &snapshot) < 74.0);
    assert!(reserved_pill_width(StatusItemId::Encoding, &snapshot) < 56.0);
    assert!(reserved_pill_width(StatusItemId::Eol, &snapshot) < 38.0);
    assert!(reserved_pill_width(StatusItemId::Language, &snapshot) < 96.0);
    assert!(reserved_pill_width(StatusItemId::CursorPos, &snapshot) < 112.0);

    let mut selected = snapshot;
    selected.selection_summary = Some("3 chars selected".to_owned());
    assert_eq!(reserved_pill_width(StatusItemId::Selection, &selected), 0.0);
}

/// Confirms the breadcrumb trail gets an ellipsis while every right-side pill still fits.
#[test]
fn breadcrumbs_compress_before_right_pills_are_dropped() {
    let visibility = StatusbarVisibility::all_visible();
    let snapshot = sample_snapshot(12, 4, 16);
    let wide = compute_statusbar_layout(1280.0, visibility, &snapshot);
    let compressed = compute_statusbar_layout(560.0, visibility, &snapshot);

    assert!(compressed.dropped_items.is_empty());
    assert!(compressed.breadcrumb_width < wide.breadcrumb_width);
    assert!(
        collapse_breadcrumb_segments(&snapshot.breadcrumbs, compressed.breadcrumb_width)
            .iter()
            .any(|segment| matches!(segment, CollapsedSegment::Ellipsis { .. }))
    );
}

/// Confirms the narrow-window hide order and keeps the three longest status values visible.
#[test]
fn narrow_window_drops_font_indent_encoding_then_eol() {
    let visibility = StatusbarVisibility::all_visible();
    let snapshot = sample_snapshot(12, 4, 16);
    let at_520 = compute_statusbar_layout(520.0, visibility, &snapshot);
    let at_480 = compute_statusbar_layout(480.0, visibility, &snapshot);
    let at_380 = compute_statusbar_layout(380.0, visibility, &snapshot);
    let at_350 = compute_statusbar_layout(350.0, visibility, &snapshot);

    assert_eq!(
        at_520.dropped_items.as_slice(),
        &[StatusItemId::CodeFontSize]
    );
    assert_eq!(
        at_480.dropped_items.as_slice(),
        &[StatusItemId::CodeFontSize, StatusItemId::Indent]
    );
    assert_eq!(
        at_380.dropped_items.as_slice(),
        &[
            StatusItemId::CodeFontSize,
            StatusItemId::Indent,
            StatusItemId::Encoding,
        ]
    );
    assert_eq!(
        at_350.dropped_items.as_slice(),
        &[
            StatusItemId::CodeFontSize,
            StatusItemId::Indent,
            StatusItemId::Encoding,
            StatusItemId::Eol,
        ]
    );
    for retained in [
        StatusItemId::CursorPos,
        StatusItemId::Language,
        StatusItemId::LspStatus,
    ] {
        assert!(at_350.right_pills.iter().any(|pill| pill.item == retained));
    }
}
