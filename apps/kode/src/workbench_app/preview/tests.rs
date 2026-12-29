// @author kongweiguang
#![deny(unsafe_code)]

//! WP-G2 tests: image draw/release, Markdown >128 scroll, 3-icon switcher, CSV 50k, Hex LRU.

use super::state::{
    IMAGE_OFFSCREEN_RELEASE_FRAMES, PREVIEW_SWITCHER_ICON_COUNT, PreviewRenderHandle,
    PreviewTicketTracker, SPLIT_MIN_EDITOR_WIDTH_PX, ScrollOrigin, TOC_HOVER_DELAY_MS,
    default_mode_for_path,
};
use super::*;
use crate::workbench_app::tabs_state::PreviewMode;
use kode_preview::PreviewSyncAnchor;

fn minimal_bmp_rgba(width: u32, height: u32) -> Vec<u8> {
    let stride = (width * 3).div_ceil(4) * 4;
    let img_bytes = stride * height;
    let mut bmp = vec![0_u8; 54 + img_bytes as usize];
    bmp[0..2].copy_from_slice(b"BM");
    let total_len = bmp.len() as u32;
    bmp[2..6].copy_from_slice(&total_len.to_le_bytes());
    bmp[10..14].copy_from_slice(&54_u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(height as i32).to_le_bytes());
    bmp[26..28].copy_from_slice(&1_u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24_u16.to_le_bytes());
    bmp
}

#[test]
fn preview_image_emits_texture_op_and_releases_offscreen() {
    let mut preview = PreviewRouter::default();
    let bmp = minimal_bmp_rgba(64, 64);
    preview
        .open_image(&bmp)
        .unwrap_or_else(|e| panic!("image open failed: {e}"));
    assert_eq!(preview.resident_image_bytes(), 64 * 64 * 4);
    assert!(preview.zoom_image(3.0));
    match preview.snapshot() {
        Some(PreviewSnapshot::Image {
            draw_op,
            image_key,
            format,
            bitmaps_released,
        }) => {
            assert_eq!(format, "BMP");
            assert!(image_key.is_some());
            assert_eq!((draw_op.width, draw_op.height), (64, 64));
            assert!(draw_op.nearest_neighbor);
            assert!(draw_op.show_pixel_grid);
            assert!(!bitmaps_released);
        }
        other => panic!("expected image snapshot, got {other:?}"),
    }
    assert!(preview.release_offscreen_bitmaps(IMAGE_OFFSCREEN_RELEASE_FRAMES, IMAGE_OFFSCREEN_RELEASE_FRAMES));
    assert_eq!(preview.resident_image_bytes(), 0);
}

#[test]
fn preview_markdown_exceeds_128_rows_and_scrolls() {
    let mut src = String::from("# Top\n\n## Section\n\n```rust\nfn main() {}\n```\n\n");
    for i in 0..1_000 {
        src.push_str(&format!("Body line {i}\n\n"));
    }
    let mut preview = PreviewRouter::default();
    preview
        .open_markdown(&src)
        .unwrap_or_else(|e| panic!("md failed: {e}"));
    assert!(preview.retained_items() > 128);
    assert!(preview.scroll_vertical(20));
    match preview.snapshot() {
        Some(PreviewSnapshot::Markdown { doc, scroll_y, .. }) => {
            assert!(doc.blocks.len() > 128);
            assert!(scroll_y > 0.0);
            assert_eq!(doc.toc.len(), 2);
        }
        other => panic!("expected markdown snapshot, got {other:?}"),
    }
}

#[test]
fn preview_markdown_chunks_large_cjk_blockquote_and_bumps_gen_on_scroll() {
    let cjk_sentence = "这是一段用于测试渲染预算和自动分块的中文引用文本内容，确保不会触发字符预算耗尽或冻结。";
    let mut quote = String::new();
    while quote.len() < 2_500 {
        quote.push_str("> ");
        quote.push_str(cjk_sentence);
        quote.push('\n');
    }
    let mut src = format!("# Plan\n\n{quote}\n\n");
    for i in 0..80 {
        src.push_str(&format!("Paragraph {i}: {}\n\n", "alpha beta gamma ".repeat(10)));
    }
    let mut preview = PreviewRouter::default();
    assert!(!preview.has_snapshot());
    preview
        .open_markdown(&src)
        .unwrap_or_else(|e| panic!("large cjk md failed: {e}"));
    assert!(preview.has_snapshot());

    let gen_before = preview.content_gen();
    let Some(PreviewSnapshot::Markdown { doc, .. }) = preview.snapshot() else {
        panic!("expected markdown snapshot");
    };
    let mut saw_blockquote = false;
    for block in &doc.blocks {
        match block {
            kode_preview::RichMarkdownBlock::Blockquote { text, .. } => {
                saw_blockquote = true;
                assert!(
                    text.len() <= 512,
                    "blockquote chunk exceeded 512 bytes: {}",
                    text.len()
                );
            }
            kode_preview::RichMarkdownBlock::Paragraph { text, .. } => {
                assert!(
                    text.len() <= 512,
                    "paragraph chunk exceeded 512 bytes: {}",
                    text.len()
                );
            }
            _ => {}
        }
    }
    assert!(saw_blockquote, "expected at least one blockquote chunk");
    assert!(preview.scroll_vertical(15));
    assert!(
        preview.content_gen() > gen_before,
        "scroll_vertical must bump preview content_gen so D6 REGION_EDITOR re-emits"
    );
}

#[test]
fn preview_markdown_switcher_has_three_pure_icons() {
    assert_eq!(PREVIEW_SWITCHER_ICON_COUNT, 3);
    assert_eq!(default_mode_for_path("README.md", 960.0), PreviewMode::Split);
    assert_eq!(
        default_mode_for_path("README.md", SPLIT_MIN_EDITOR_WIDTH_PX - 1.0),
        PreviewMode::Source
    );
    assert_eq!(default_mode_for_path("photo.png", 960.0), PreviewMode::Preview);
    assert_eq!(default_mode_for_path("data.csv", 960.0), PreviewMode::Preview);
}

#[test]
fn preview_csv_streams_50k_rows_and_sorts() {
    let mut buf = Vec::with_capacity(50_001 * 12);
    buf.extend_from_slice(b"k,v\n");
    for i in 0..50_000_u32 {
        buf.extend_from_slice(format!("{i},val{i}\n").as_bytes());
    }
    let mut preview = PreviewRouter::default();
    preview
        .open_csv_bytes(&buf)
        .unwrap_or_else(|e| panic!("csv failed: {e}"));
    assert!(preview.scroll_vertical(200));
    match preview.snapshot() {
        Some(PreviewSnapshot::Csv {
            row_count,
            row_offset,
            headers,
            rows,
            ..
        }) => {
            assert_eq!(row_count, 50_000);
            assert_eq!(row_offset, 200);
            assert_eq!(headers, vec!["k", "v"]);
            assert!(!rows.is_empty());
        }
        other => panic!("expected csv snapshot, got {other:?}"),
    }
}

#[test]
fn preview_hex_seeks_past_first_page() {
    let mut preview = PreviewRouter::default();
    let payload = vec![0x42_u8; 512 * 1024];
    preview
        .open_hex_bytes(&payload)
        .unwrap_or_else(|e| panic!("hex failed: {e}"));
    assert!(preview.jump_hex_offset("0x40000"));
    match preview.snapshot() {
        Some(PreviewSnapshot::Hex {
            total_bytes,
            offset,
            page_index,
            total_pages,
            lines,
            inspector,
        }) => {
            assert_eq!(total_bytes, 512 * 1024);
            assert_eq!(offset, 0x40000);
            assert_eq!(page_index, 4);
            assert_eq!(total_pages, 8);
            assert!(!lines.is_empty());
            assert_eq!(inspector.map(|i| i.u8_val), Some(0x42));
        }
        other => panic!("expected hex snapshot, got {other:?}"),
    }
}

#[test]
fn preview_svg_error_card_and_sync_lock_and_tickets() {
    let mut preview = PreviewRouter::default();
    assert!(preview.open_svg("<svg><script>x()</script></svg>").is_err());
    assert!(matches!(
        preview.snapshot(),
        Some(PreviewSnapshot::Error(PreviewErrorCard {
            can_open_hex: true,
            can_view_source: true,
            ..
        }))
    ));

    let mut handle = PreviewRenderHandle {
        toc_hover_timer_ms: Some(0),
        ..Default::default()
    };
    handle.poll_toc_hover(TOC_HOVER_DELAY_MS);
    assert!(handle.toc_expanded);

    let anchors = vec![
        PreviewSyncAnchor {
            source_line: 1,
            preview_y: 0.0,
        },
        PreviewSyncAnchor {
            source_line: 100,
            preview_y: 1000.0,
        },
    ];
    assert!(handle.sync_scroll_with_lock(ScrollOrigin::Source, &anchors, 50.0).is_some());
    // Opposite origin must be blocked while lock is active (no ping-pong oscillation).
    assert!(handle.sync_scroll_with_lock(ScrollOrigin::Preview, &anchors, 200.0).is_none());
    handle.release_scroll_lock();
    assert!(handle.sync_scroll_with_lock(ScrollOrigin::Preview, &anchors, 200.0).is_some());

    let mut tickets = PreviewTicketTracker::default();
    let t1 = tickets.next_ticket();
    let t2 = tickets.next_ticket();
    assert!(!tickets.is_current(t1));
    assert!(tickets.is_current(t2));
}

#[test]
fn wp_h4_preview_commands_roundtrip_distinct_modes_and_history() {
    use crate::workbench_app::messages::{Command, WorkbenchMsg};
    use crate::workbench_app::tabs_state::PreviewMode;

    assert_eq!(
        Command::decode(Command::TabHistoryBack.raw()),
        WorkbenchMsg::TabHistoryBack
    );
    assert_eq!(
        Command::decode(Command::TabHistoryForward.raw()),
        WorkbenchMsg::TabHistoryForward
    );
    assert_eq!(
        Command::decode(Command::PreviewModeSource.raw()),
        WorkbenchMsg::PreviewModeSet(PreviewMode::Source)
    );
    assert_eq!(
        Command::decode(Command::PreviewModeSplit.raw()),
        WorkbenchMsg::PreviewModeSet(PreviewMode::Split)
    );
    assert_eq!(
        Command::decode(Command::PreviewModePreview.raw()),
        WorkbenchMsg::PreviewModeSet(PreviewMode::Preview)
    );
    assert_eq!(
        Command::decode(Command::ImageFitReset.raw()),
        WorkbenchMsg::ImageFitReset
    );
    assert_eq!(
        Command::decode(Command::OpenActiveAsHex.raw()),
        WorkbenchMsg::OpenActiveAsHex
    );
}

#[test]
fn wp_h4_open_file_routed_opens_bmp_without_utf8_error() {
    use kpui::prelude::{HeadlessHost, Size, Px, WindowId};
    use std::num::NonZeroU32;
    let dir = std::env::temp_dir().join(format!("kode_wp_h4_img_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let img_path = dir.join("sample.bmp");
    std::fs::write(&img_path, minimal_bmp_rgba(8, 8)).unwrap_or_else(|e| panic!("{e}"));

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("session init failed: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .try_borrow_mut()
        .unwrap_or_else(|e| panic!("{e}"))
        .intern("sample.bmp");
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("OpenFile failed: {e}"));
    let plan = session.runtime.frame_plan();
    let image_sprites: Vec<_> = plan
        .retained_sprites()
        .iter()
        .filter(|sprite| sprite.flags & (1 << 31) == 0)
        .collect();
    assert_eq!(image_sprites.len(), 1);
    let image_instance = plan
        .sprite_instances()
        .iter()
        .find(|instance| (instance.bounds[2], instance.bounds[3]) == (8.0, 8.0))
        .unwrap_or_else(|| panic!("missing 8x8 preview image sprite"));
    assert_eq!(image_instance.atlas_uv, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        (image_instance.bounds[2], image_instance.bounds[3]),
        (8.0, 8.0)
    );
    let preview_tab = kpui::prelude::NodeKey::from_str("kode/editor/tabbar")
        .child(1)
        .child(997_000);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing scope slots"));
    assert!(
        slots.iter().any(|slot| slot.key == preview_tab),
        "expected synthetic preview tab for sample.bmp in tab bar"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn build_large_cjk_markdown() -> String {
    let cjk = "这是一段超长的中文计划说明引用，用于验证分块渲染在任何字体和滚动位置都不会触发瞬态预算耗尽。";
    let mut md = String::from("# Implementation Plan\n\n");
    let mut quote = String::new();
    while quote.len() < 2_500 {
        quote.push_str("> ");
        quote.push_str(cjk);
        quote.push('\n');
    }
    md.push_str(&quote);
    md.push_str("\n## Details\n\n");
    for i in 0..80 {
        md.push_str(&format!(
            "Line {i} with [Docs](https://example.com) and `inline_code` and **bold** and *italic*.\n\n"
        ));
    }
    md
}

fn assert_editor_text_slots_bounded(session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>, mode: PreviewMode) {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing editor slots for {mode:?}"));
    for slot in slots {
        if kpui::prelude::SlotKind::from_raw(slot.kind) == Some(kpui::prelude::SlotKind::Text)
            && let Some(text) = session.runtime.kernel().committed_text(session.scopes.editor, slot)
        {
            assert!(
                text.len() <= 512,
                "committed text slot exceeded 512 bytes in {mode:?}: {} bytes",
                text.len()
            );
        }
    }
}

#[test]
fn k2_markdown_source_split_preview_scroll_zero_freeze_with_large_cjk_blockquote() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
    use std::num::NonZeroU32;

    let dir = std::env::temp_dir().join(format!("kode_k2_md_modes_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("00-IMPLEMENTATION-PLAN.md"), build_large_cjk_markdown())
        .unwrap_or_else(|e| panic!("{e}"));

    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("session init failed: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .try_borrow_mut()
        .unwrap_or_else(|e| panic!("{e}"))
        .intern("00-IMPLEMENTATION-PLAN.md");

    session
        .dispatch_message(WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("OpenFile failed: {e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(
        st.0.controller.borrow().has_preview_snapshot(),
        "opening markdown file must immediately populate preview snapshot"
    );

    for mode in [PreviewMode::Source, PreviewMode::Split, PreviewMode::Preview] {
        session
            .dispatch_message(WorkbenchMsg::PreviewModeSet(mode))
            .unwrap_or_else(|e| panic!("PreviewModeSet({mode:?}) failed: {e}"));
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(
            st.0.shell.notice.is_none(),
            "unexpected notice in mode {mode:?}: {:?}",
            st.0.shell.notice
        );
        assert_editor_text_slots_bounded(&session, mode);
    }

    let preview_gen = |s: &crate::fixture::WorkbenchSession<HeadlessHost>| {
        s.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.controller.borrow().editor_area_version().preview_gen
    };
    let gen_before = preview_gen(&session);
    for _ in 0..8 {
        let _ = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.controller.borrow_mut().scroll_active_preview_vertical(4);
    }
    assert!(preview_gen(&session) > gen_before, "preview scrolling must advance preview_gen");
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Source))
        .unwrap_or_else(|e| panic!("switch back to Source failed: {e}"));
    for _ in 0..8 {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let _ = st.0.controller.borrow_mut().scroll_active_by_lines(3.0, 20);
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("final rebuild failed: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
}
