// @author kongweiguang
#![deny(unsafe_code)]

//! Compact content sizing and progressive collapse regression coverage for the statusbar.

use super::super::types::reserved_pill_width;
use super::*;

/// Confirms the compact cursor pill stays tightly anchored to the right inset without huge gaps.
#[test]
fn cursor_pill_width_is_compact_and_right_anchored_across_digits() {
    let visibility = StatusbarVisibility::all_visible();
    let layouts = [9_u64, 10, 99, 100]
        .into_iter()
        .map(|line| compute_statusbar_layout(1280.0, visibility, &sample_snapshot(line, 4, 16)))
        .collect::<Vec<_>>();

    for layout in &layouts {
        let order: Vec<StatusItemId> = layout.right_pills.iter().map(|p| p.item).collect();
        assert_eq!(
            order,
            vec![
                StatusItemId::CursorPos,
                StatusItemId::Eol,
                StatusItemId::Encoding,
                StatusItemId::Indent,
                StatusItemId::Language,
                StatusItemId::LspStatus,
            ],
            "right-side pills must follow clean reference order without CodeFontSize"
        );
        let cursor = layout
            .right_pills
            .iter()
            .find(|pill| pill.item == StatusItemId::CursorPos)
            .unwrap_or_else(|| panic!("missing cursor pill"));
        assert!(
            cursor.width < 110.0,
            "cursor pill width must stay compact, got {}",
            cursor.width
        );
        let rightmost = layout
            .right_pills
            .last()
            .unwrap_or_else(|| panic!("missing rightmost pill"));
        assert!(
            (rightmost.origin_x + rightmost.width - 1272.0).abs() < f32::EPSILON,
            "rightmost pill must remain anchored at the right statusbar inset"
        );
    }
    let wide_cursor = layouts[3]
        .right_pills
        .iter()
        .find(|pill| pill.item == StatusItemId::CursorPos)
        .unwrap_or_else(|| panic!("missing cursor pill"));
    let narrow_cursor = layouts[0]
        .right_pills
        .iter()
        .find(|pill| pill.item == StatusItemId::CursorPos)
        .unwrap_or_else(|| panic!("missing cursor pill"));
    assert!(wide_cursor.width >= narrow_cursor.width);
}

/// Confirms intrinsic pill estimates follow short labels and omit the non-emitted selection slot.
#[test]
fn compact_pill_width_estimates_follow_rendered_content() {
    let snapshot = sample_snapshot(12, 4, 16);
    assert!(reserved_pill_width(StatusItemId::Diagnostics, &snapshot) < 68.0);
    assert_eq!(reserved_pill_width(StatusItemId::CodeFontSize, &snapshot), 0.0);
    assert!(reserved_pill_width(StatusItemId::Indent, &snapshot) < 74.0);
    assert!(reserved_pill_width(StatusItemId::Encoding, &snapshot) < 56.0);
    assert!(reserved_pill_width(StatusItemId::Eol, &snapshot) < 38.0);
    assert!(reserved_pill_width(StatusItemId::Language, &snapshot) < 96.0);
    assert!(reserved_pill_width(StatusItemId::CursorPos, &snapshot) < 130.0);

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

/// B4 requirement: the 420px minimum window renders with zero text overlap between clusters.
#[test]
fn min_window_420px_statusbar_clusters_never_overlap() {
    let visibility = StatusbarVisibility::all_visible();
    let snapshot = sample_snapshot(100, 99, 12);
    let layout = compute_statusbar_layout(420.0, visibility, &snapshot);

    let diag_end = layout.diagnostics_x + layout.diagnostics_width;
    assert!(layout.diagnostics_x >= 0.0);
    assert!(
        diag_end <= layout.breadcrumb_x + f32::EPSILON,
        "diagnostics must not overlap the breadcrumb region"
    );
    let crumb_end = layout.breadcrumb_x + layout.breadcrumb_width;

    let mut prev_right_edge: Option<f32> = None;
    for pill in &layout.right_pills {
        assert!(pill.width > 0.0, "{:?} must have positive width", pill.item);
        assert!(
            pill.origin_x >= -f32::EPSILON,
            "{:?} origin {} must be non-negative",
            pill.item,
            pill.origin_x
        );
        assert!(
            pill.origin_x + pill.width <= 420.0 + f32::EPSILON,
            "{:?} must stay inside the window",
            pill.item
        );
        assert!(
            pill.origin_x >= crumb_end - f32::EPSILON,
            "{:?} must not overlap the breadcrumb region",
            pill.item
        );
        if let Some(prev) = prev_right_edge {
            assert!(
                pill.origin_x >= prev - f32::EPSILON,
                "{:?} must not overlap the previous pill",
                pill.item
            );
        }
        prev_right_edge = Some(pill.origin_x + pill.width);
    }
    assert!(
        layout
            .right_pills
            .iter()
            .any(|pill| pill.item == StatusItemId::CursorPos),
        "cursor must survive at the minimum width"
    );
}

/// Confirms the narrow-window hide order drops Indent, Encoding, then EOL without `CodeFontSize`.
#[test]
fn narrow_window_drops_indent_encoding_then_eol_without_font_pill() {
    let visibility = StatusbarVisibility::all_visible();
    let snapshot = sample_snapshot(12, 4, 16);
    let at_520 = compute_statusbar_layout(520.0, visibility, &snapshot);
    let at_480 = compute_statusbar_layout(480.0, visibility, &snapshot);
    let at_380 = compute_statusbar_layout(380.0, visibility, &snapshot);
    let at_350 = compute_statusbar_layout(350.0, visibility, &snapshot);

    for layout in [&at_520, &at_480, &at_380, &at_350] {
        assert!(
            !layout
                .right_pills
                .iter()
                .any(|p| p.item == StatusItemId::CodeFontSize)
                && !layout.dropped_items.contains(&StatusItemId::CodeFontSize)
        );
    }
    assert_eq!(at_520.dropped_items.as_slice(), &[]);
    assert_eq!(at_480.dropped_items.as_slice(), &[StatusItemId::Indent]);
    assert_eq!(
        at_380.dropped_items.as_slice(),
        &[StatusItemId::Indent, StatusItemId::Encoding]
    );
    assert_eq!(
        at_350.dropped_items.as_slice(),
        &[
            StatusItemId::Indent,
            StatusItemId::Encoding,
            StatusItemId::Eol,
        ]
    );
    // Cursor and language always survive at the tightest simulated width.
    for retained in [StatusItemId::CursorPos, StatusItemId::Language] {
        assert!(at_350.right_pills.iter().any(|pill| pill.item == retained));
    }
}
