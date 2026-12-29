// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and committed-frame centering tests for the Quick Open modal emitter.

use super::*;

#[test]
fn unicode_truncation_never_splits_multibyte_chars() {
    let cjk = "crates/核心模块/文件索引/超级长的目录名称.rs";
    let end = truncate_end(cjk, 12);
    assert!(end.ends_with('…'));
    assert!(end.chars().count() <= 12);

    let mid = truncate_middle(cjk, 14);
    assert!(mid.contains('…'));
    assert!(mid.chars().count() <= 14);
}

#[test]
fn truncated_highlights_stay_within_valid_utf8_boundaries() {
    let title = "保存当前文件到磁盘非常长标题";
    let positions = vec![0_usize, 6, 30];
    let (display, highlights) = build_truncated_highlights(title, &positions, 8, StyleId(42));
    for hl in &highlights {
        let start = hl.start_byte() as usize;
        let end = hl.end_byte() as usize;
        assert!(start < end);
        assert!(end <= display.len());
        assert!(display.is_char_boundary(start));
        assert!(display.is_char_boundary(end));
        assert_eq!(hl.kind(), TextHighlightKind::Background);
    }
    assert_eq!(highlights.len(), 2);
}

#[test]
fn quick_open_width_clamps_for_narrow_and_wide_viewports() {
    assert_eq!(quick_open_width_for(1280.0), 620.0);
    assert_eq!(quick_open_width_for(500.0), 468.0);
    assert_eq!(quick_open_width_for(300.0), 320.0);
    assert_eq!(quick_open_width_for(f32::NAN), 620.0);
}

#[test]
fn quick_open_dialog_style_allows_620px_and_centers_dead_on() {
    let dir = std::env::temp_dir().join(format!("kode-qo-center-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let viewport_w = 1280.0_f32;
    let host = kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
        kpui::prelude::Px(viewport_w),
        kpui::prelude::Px(820.0),
    ));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        kpui::prelude::WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenQuickOpen(
            0,
        ))
        .unwrap_or_else(|e| panic!("open quick open: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let card_key = key("kode/quick_open/card");
    let card_slot = slots
        .iter()
        .find(|slot| slot.key == card_key)
        .unwrap_or_else(|| panic!("missing quick open card slot"));
    let style = session
        .runtime
        .style_table()
        .get(card_slot.style)
        .unwrap_or_else(|e| panic!("missing style: {e}"));
    let max_w = match style.layout().width() {
        kpui::prelude::Sizing::Grow { max: Some(max), .. }
        | kpui::prelude::Sizing::MinMax { max, .. } => max.0,
        other => panic!("expected bounded max width for quick_open_dialog, got {other:?}"),
    };
    assert!(
        max_w >= QUICK_OPEN_WIDTH_PX,
        "quick_open_dialog max width {max_w} must be >= {QUICK_OPEN_WIDTH_PX}"
    );
    let over = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.overlay,
            kpui::types::LocalNodeKey::semantic(card_key),
        )
        .unwrap_or_else(|| panic!("missing quick open layout override"));
    let width = over.width_px();
    assert!((width - QUICK_OPEN_WIDTH_PX).abs() < 0.01);
    let screen_left = SCRIM_PAD_PX + over.offset_x_px();
    assert!(
        (screen_left + width * 0.5 - viewport_w * 0.5).abs() < 0.01,
        "card center {} != viewport center {}",
        screen_left + width * 0.5,
        viewport_w * 0.5
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
