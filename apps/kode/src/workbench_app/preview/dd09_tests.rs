// @author kongweiguang
#![deny(unsafe_code)]

//! DD-09 regression tests: refresh scroll preservation, local Markdown asset resolution,
//! active TOC tracking, and split-mode scrollbar confinement.

use super::*;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::tabs_state::PreviewMode;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};
use std::num::NonZeroU32;

#[test]
fn open_markdown_refresh_preserves_scroll_position_and_tracks_active_toc() {
    let mut md = String::from("# Section One\n\n");
    for i in 0..80 {
        md.push_str(&format!("Paragraph {i}\n\n"));
    }
    md.push_str("## Section Two\n\nMore text.\n");

    let mut router = PreviewRouter::default();
    router.open_markdown(&md).unwrap_or_else(|e| panic!("{e}"));
    assert!(router.scroll_vertical(25));
    let scroll_before = match router.snapshot() {
        Some(PreviewSnapshot::Markdown { scroll_y, .. }) => scroll_y,
        other => panic!("expected markdown snapshot, got {other:?}"),
    };
    assert!(scroll_before > 100.0);

    // Refreshing the edited document must keep scroll anchored instead of resetting to 0.
    let edited = format!("{md}\nEdited tail line.\n");
    router.open_markdown(&edited).unwrap_or_else(|e| panic!("{e}"));
    let (scroll_after, active_toc) = match router.snapshot() {
        Some(PreviewSnapshot::Markdown {
            scroll_y,
            active_toc,
            ..
        }) => (scroll_y, active_toc),
        other => panic!("expected markdown snapshot, got {other:?}"),
    };
    assert!(
        scroll_after > 100.0,
        "refresh jumped scroll back to top: before={scroll_before}, after={scroll_after}"
    );
    assert!(active_toc.is_some());
}

#[test]
fn open_markdown_decodes_local_relative_svg_and_rejects_escape() {
    let dir = std::env::temp_dir().join(format!("kode_dd09_md_assets_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("img"));
    let md_path = dir.join("README.md");
    let _ = std::fs::write(
        dir.join("img/badge.svg"),
        "<svg><rect width=\"16\" height=\"16\"/></svg>",
    );
    let src = "# Demo\n\n![badge](./img/badge.svg)\n\n![escape](../../outside.svg)\n";
    let mut router = PreviewRouter::default();
    router.set_source_path(md_path);
    router.open_markdown(src).unwrap_or_else(|e| panic!("{e}"));
    match router.snapshot() {
        Some(PreviewSnapshot::Markdown { local_svgs, .. }) => {
            assert!(local_svgs.contains_key("./img/badge.svg"));
            assert!(!local_svgs.contains_key("../../outside.svg"));
        }
        other => panic!("expected markdown snapshot, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_mode_editor_scrollbar_stays_strictly_inside_left_pane() {
    let dir = std::env::temp_dir().join(format!("kode_dd09_split_sb_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let mut md = String::from("# Long Plan\n\n");
    for i in 0..120 {
        md.push_str(&format!("- Item {i}: **bold** `code` [ref](https://example.com)\n"));
    }
    let _ = std::fs::write(dir.join("plan.md"), &md);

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
        .intern("plan.md");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("OpenFile failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Split))
        .unwrap_or_else(|e| panic!("Split mode failed: {e}"));

    let editor_surface = NodeKey::from_str("kode/editor/surface");
    let preview_surface = NodeKey::from_str("kode/preview/surface");
    let sb_key = editor_surface.child(30);
    let tree = session.runtime.kernel();
    let slots = tree
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing editor slots"));
    assert!(slots.iter().any(|s| s.key == preview_surface));
    let sb_override = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.editor,
            kpui::prelude::LocalNodeKey::semantic(sb_key),
        )
        .unwrap_or_else(|| panic!("expected committed scrollbar override in split mode"));
    let full_editor_w = 1280.0 - 80.0 - 268.0; // approx viewport minus stripes and default left dock
    let sb_right = sb_override.offset_x_px() + sb_override.width_px();
    assert!(
        sb_right <= full_editor_w * 0.55,
        "left editor scrollbar offset ({sb_right}) escaped past half pane ({full_editor_w})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
