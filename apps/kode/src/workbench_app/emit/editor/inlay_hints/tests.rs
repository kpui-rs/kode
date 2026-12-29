// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for inline LSP inlay hint splitting, caret X, hit-test roundtrips, and safety.

use kode_editor::selection_gesture::{RowMetrics, RowXLayout};
use kode_lsp::{InlayHintItem, InlayHintKind};

use super::*;

fn make_hint(line: u64, col_1based: u64, label: &str, kind: InlayHintKind) -> InlayHintItem {
    InlayHintItem {
        line,
        col: col_1based,
        label: label.to_owned(),
        kind,
        padding_left: false,
        padding_right: false,
    }
}

#[test]
fn splits_summarize_items_line_in_exact_visual_order() {
    let line = "let total = summarize_items(&data);";
    // Mirror LSP decode order: unsorted server items (0-based 28 and 9 -> 1-based 29 and 10).
    let param_hint = InlayHintItem {
        line: 9,
        col: 29,
        label: "values:".to_owned(),
        kind: InlayHintKind::Parameter,
        padding_left: false,
        padding_right: true,
    };
    let type_hint = make_hint(9, 10, ":i32", InlayHintKind::Type);
    let refs = [&param_hint, &type_hint];

    let segs = split_line_with_inlay_hints(line, &refs, MAX_INLINE_INLAY_HINTS);
    assert_eq!(segs.len(), 5);
    assert!(matches!(&segs[0], InlineSegment::Text { text: "let total", byte_start: 0, byte_end: 9, .. }));
    assert!(matches!(&segs[1], InlineSegment::Hint { label, kind: InlayHintKind::Type, .. } if label == ": i32"));
    assert!(matches!(&segs[2], InlineSegment::Text { text: " = summarize_items(", byte_start: 9, byte_end: 28, .. }));
    assert!(matches!(&segs[3], InlineSegment::Hint { label, kind: InlayHintKind::Parameter, trail_gap: true, .. } if label == "values:"));
    assert!(matches!(&segs[4], InlineSegment::Text { text: "&data);", byte_start: 28, byte_end: 35, .. }));
}

#[test]
fn preserves_already_spaced_labels_and_rust_path_colons() {
    assert_eq!(format_inlay_hint_label(": i32", InlayHintKind::Type), ": i32");
    assert_eq!(format_inlay_hint_label(":i32", InlayHintKind::Type), ": i32");
    assert_eq!(format_inlay_hint_label("::Foo", InlayHintKind::Type), "::Foo");
    assert_eq!(format_inlay_hint_label("values:", InlayHintKind::Parameter), "values:");
}

#[test]
fn caret_x_and_mouse_x_roundtrip_before_between_and_after_multiple_hints() {
    let line = "let total = summarize_items(&data);";
    let metrics = RowMetrics::default();
    let h0 = make_hint(9, 10, ": i32", InlayHintKind::Type);
    let h1 = make_hint(9, 29, "values:", InlayHintKind::Parameter);
    let refs = [&h0, &h1];

    let h0_w = hint_total_width_px(": i32", HintPadding { lead: false, trail: false }, metrics);
    let h1_w = hint_total_width_px("values:", HintPadding { lead: false, trail: true }, metrics);

    // Every character offset must shift right by the exact sum of preceding hint pill widths.
    let plain = RowXLayout::build(line, metrics);
    for b in 0..=9 {
        let x = source_byte_to_visual_x(line, b, &refs, metrics);
        assert!((x - plain.position_at_byte(b).1).abs() < 1e-6, "before h0 byte {b}");
        assert_eq!(visual_x_to_source_byte(line, x, &refs, metrics), b, "roundtrip before h0 byte {b}");
    }
    for b in 10..28 {
        let x = source_byte_to_visual_x(line, b, &refs, metrics);
        assert!((x - (plain.position_at_byte(b).1 + h0_w)).abs() < 1e-6, "between hints byte {b}");
        assert_eq!(visual_x_to_source_byte(line, x, &refs, metrics), b, "roundtrip between byte {b}");
    }
    for b in 28..=line.len() {
        let x = source_byte_to_visual_x(line, b, &refs, metrics);
        assert!(
            (x - (plain.position_at_byte(b).1 + h0_w + h1_w)).abs() < 1e-6,
            "after h1 byte {b}"
        );
        assert_eq!(visual_x_to_source_byte(line, x, &refs, metrics), b, "roundtrip after h1 byte {b}");
    }

    // Clicking inside either hint pill snaps cleanly to that hint's anchor source byte.
    let mid_h0 = plain.position_at_byte(9).1 + h0_w * 0.5;
    assert_eq!(visual_x_to_source_byte(line, mid_h0, &refs, metrics), 9);
    let mid_h1 = plain.position_at_byte(28).1 + h0_w + h1_w * 0.5;
    assert_eq!(visual_x_to_source_byte(line, mid_h1, &refs, metrics), 28);
}

#[test]
fn cjk_and_emoji_lines_roundtrip_without_splitting_utf8() {
    let line = "let 总计 = 汇总(😀, &数据);";
    let metrics = RowMetrics::default();
    let type_u16 = line[..line.find(" =").unwrap_or(0)].encode_utf16().count() as u64 + 1;
    let param_u16 = line[..line.find("&数据").unwrap_or(0)].encode_utf16().count() as u64 + 1;
    let h0 = make_hint(1, type_u16, ": i32", InlayHintKind::Type);
    let h1 = make_hint(1, param_u16, "items:", InlayHintKind::Parameter);
    let refs = [&h0, &h1];

    for (byte_idx, _) in line.char_indices() {
        let x = source_byte_to_visual_x(line, byte_idx, &refs, metrics);
        let mapped = visual_x_to_source_byte(line, x, &refs, metrics);
        assert!(line.is_char_boundary(mapped), "mid-UTF-8 result {mapped}");
        assert_eq!(mapped, byte_idx, "CJK roundtrip failed at byte {byte_idx}");
    }

    // Mid-surrogate column must snap cleanly to the emoji start without panicking.
    let emoji_byte = line.find('😀').unwrap_or(0);
    let emoji_u16 = line[..emoji_byte].encode_utf16().count() as u64;
    let snapped = utf16_col_to_byte_offset(line, emoji_u16 + 2);
    assert_eq!(snapped, emoji_byte);
}

#[test]
fn stale_out_of_bounds_hints_and_empty_fast_path_never_panic() {
    let line = "let x = 1;";
    let metrics = RowMetrics::default();
    let far = make_hint(1, 9999, ": i32", InlayHintKind::Type);
    let zero = make_hint(1, 0, "/*a*/", InlayHintKind::Other);
    let refs = [&far, &zero];

    let segs = split_line_with_inlay_hints(line, &refs, MAX_INLINE_INLAY_HINTS);
    assert_eq!(segs.len(), 5);
    assert!(matches!(&segs[1], InlineSegment::Hint { anchor_byte: 0, .. }));
    assert!(matches!(&segs[3], InlineSegment::Hint { anchor_byte: 10, .. }));

    // Empty hint slice uses exact RowXLayout fast path with zero divergence.
    assert!(split_line_with_inlay_hints(line, &[], MAX_INLINE_INLAY_HINTS).is_empty());
    let plain = RowXLayout::build(line, metrics);
    for b in 0..=line.len() {
        let x = source_byte_to_visual_x(line, b, &[], metrics);
        assert!((x - plain.position_at_byte(b).1).abs() < f64::EPSILON);
        assert_eq!(visual_x_to_source_byte(line, x, &[], metrics), plain.byte_at_x(0, x));
    }

    // Empty line with stale hint stays safe.
    assert_eq!(utf16_col_to_byte_offset("", 50), 0);
    assert_eq!(visual_x_to_source_byte("", 120.0, &[&far], metrics), 0);
}

#[test]
fn horizontal_scroll_window_clips_hints_outside_slice() {
    let full = "let total = summarize_items(&data);";
    let h0 = make_hint(1, 10, ": i32", InlayHintKind::Type);
    let h1 = make_hint(1, 29, "values:", InlayHintKind::Parameter);
    let refs = [&h0, &h1];

    // Slice starts at col 12 ("summarize_items(&data);"): h0 is clipped out, h1 remaps to 16.
    let segs = split_slice_with_inlay_hints(full, &full[12..], 12, &refs, MAX_INLINE_INLAY_HINTS);
    assert_eq!(segs.len(), 3);
    assert!(matches!(&segs[0], InlineSegment::Text { text: "summarize_items(", byte_start: 0, byte_end: 16, .. }));
    assert!(matches!(&segs[1], InlineSegment::Hint { anchor_byte: 16, label, .. } if label == "values:"));
    assert!(matches!(&segs[2], InlineSegment::Text { text: "&data);", byte_start: 16, byte_end: 23, .. }));
}

fn open_inlay_test_session(
    content: &str,
) -> (
    std::path::PathBuf,
    crate::fixture::WorkbenchSession<crate::workbench_app::f1_single_editor_tests::harness::ShapedQueueHost>,
) {
    use kpui::platform::PlatformEvent;
    use kpui::prelude::{Px, Size, WindowId};

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-w12-inlay-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let _ = std::fs::write(root.join("main.rs"), content);
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let events = std::rc::Rc::new(std::cell::RefCell::new(std::collections::VecDeque::from([
        PlatformEvent::IdleTimeout,
        PlatformEvent::WindowDestroyed { window: WindowId::INVALID },
    ])));
    let host = crate::workbench_app::f1_single_editor_tests::harness::ShapedQueueHost::new(
        events,
        viewport,
        crate::workbench_app::f1_single_editor_tests::harness::CellTextBackend,
    );
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new().with_font_size_px(13.0),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("session init failed: {e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state failed: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("focus failed: {e}"));
    let _ = session.runtime.rebuild_frame();
    (root, session)
}

#[test]
fn live_headless_emit_places_inline_inlay_pills_between_source_segments() {
    use kpui::prelude::LocalNodeKey;

    let (root, mut session) = open_inlay_test_session("let total = summarize_items(&data);\n");
    let lines_root = NodeKey::from_str("kode/editor/surface").child(10);
    let row_key = kode_editor::visual_row_node_key(lines_root, 1, 0);
    let seg0 = LocalNodeKey::semantic(inlay_seg_node_key(row_key, 0));
    let hint0 = LocalNodeKey::semantic(inlay_hint_node_key(row_key, 0));
    let hint0_txt = LocalNodeKey::semantic(inlay_hint_node_key(row_key, 0).child(1));
    let seg1 = LocalNodeKey::semantic(inlay_seg_node_key(row_key, 1));
    let hint1 = LocalNodeKey::semantic(inlay_hint_node_key(row_key, 1));
    let hint1_txt = LocalNodeKey::semantic(inlay_hint_node_key(row_key, 1).child(1));
    let seg2 = LocalNodeKey::semantic(inlay_seg_node_key(row_key, 2));
    let inlay_root = LocalNodeKey::semantic(inlay_root_key(row_key));

    let kernel = session.runtime.kernel();
    let plain_slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing plain slots"));
    assert!(plain_slots.iter().any(|s| LocalNodeKey::semantic(s.key) == seg0));
    assert!(!plain_slots.iter().any(|s| LocalNodeKey::semantic(s.key) == inlay_root));

    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(crate::workbench_app::lsp::intel_worker::IntelBatch {
        rev: 1,
        hints: vec![
            make_hint(1, 10, ":i32", InlayHintKind::Type),
            InlayHintItem { line: 1, col: 29, label: "values:".to_owned(), kind: InlayHintKind::Parameter, padding_left: false, padding_right: true },
        ],
        symbols: Vec::new(),
    });
    session.controller.borrow_mut().set_pending_intel_for_test(rx);
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("loop failed: {e}"));

    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing inlay slots"));
    let idx = |key: LocalNodeKey| slots.iter().position(|s| LocalNodeKey::semantic(s.key) == key).unwrap_or_else(|| panic!("missing {key:?}"));
    let txt = |key: LocalNodeKey| kernel.committed_text(session.scopes.editor, &slots[idx(key)]).unwrap_or("");
    assert!(idx(seg0) < idx(hint0) && idx(hint0) < idx(seg1) && idx(seg1) < idx(hint1) && idx(hint1) < idx(seg2));
    assert_eq!((txt(seg0), txt(hint0_txt), txt(seg1), txt(hint1_txt), txt(seg2)), ("let total", ": i32", " = summarize_items(", "values:", "&data);"));

    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn tightened_pill_spacing_constants_match_width_calculation() {
    assert!((INLAY_PILL_PAD_X_PX - 2.0).abs() < f64::EPSILON);
    assert!((INLAY_PILL_BORDER_X_PX - 1.0).abs() < f64::EPSILON);
    assert!((INLAY_GAP_PX - 2.0).abs() < f64::EPSILON);

    let metrics = RowMetrics::default();
    let bare = hint_total_width_px(": i32", HintPadding { lead: false, trail: false }, metrics);
    let padded = hint_total_width_px("values:", HintPadding { lead: false, trail: true }, metrics);
    let text_w = RowXLayout::build(
        ": i32",
        RowMetrics {
            cell_width_px: metrics.cell_width_px * (12.0 / 13.0),
            ..metrics
        },
    )
    .position_at_byte(5)
    .1;
    assert!((bare - (text_w + (INLAY_PILL_PAD_X_PX + INLAY_PILL_BORDER_X_PX) * 2.0)).abs() < 1e-6);
    assert!(padded > bare);
}
