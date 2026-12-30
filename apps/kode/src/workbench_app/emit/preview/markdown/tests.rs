// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the rich Markdown preview emitter (inline spans, syntax fences, and copy/TOC).

use kode_preview::{INLINE_BOLD, INLINE_CODE, INLINE_ITALIC, INLINE_LINK, parse_inline};

#[test]
fn inline_parser_preserves_formatting_and_badge_links_for_emission() {
    let badge = parse_inline("[![License](https://img.shields.io/a)](https://example.com)");
    assert_eq!(badge.text, "[License]");
    assert!(badge.spans.iter().any(|s| s.has(INLINE_LINK)));

    let mixed = parse_inline("See **bold** *italic* `code` [Docs](https://example.com/docs)");
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_BOLD)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_ITALIC)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_CODE)));
    assert!(mixed.spans.iter().any(|s| s.has(INLINE_LINK)));
    assert!(!mixed.text.contains("https://example.com/docs"));
}

#[test]
fn fenced_code_block_tokenizes_rust_with_multiple_syntax_spans() {
    let mut state = kode_editor::LexerState::INITIAL;
    let line = "pub fn demo(x: usize) -> usize { let y = 42; x + y }";
    let spans = crate::workbench_app::syntax::syntax_line("fence.rs", line, &mut state)
        .unwrap_or_else(|e| panic!("syntax_line failed: {e}"));
    assert!(
        spans.len() >= 4,
        "expected multiple syntax spans, got {spans:?}"
    );
    let bounds = kpui::types::text_span::compute_grapheme_boundaries(line);
    let mapped: Vec<kpui::prelude::TextPaintSpan> = spans
        .iter()
        .map(|s| {
            kpui::prelude::TextPaintSpan::new(s.start_byte, s.end_byte, kpui::prelude::StyleId(1))
        })
        .collect();
    assert!(kpui::prelude::validate_text_paint_spans(line, &mapped, &bounds).is_ok());
}

#[test]
fn tall_block_stays_visible_while_intersecting_viewport() {
    // Tall code block spanning y=100..900 must remain visible when viewport is 600..1800.
    assert!(super::block_intersects_viewport(100.0, 900.0, 480.0, 1800.0));
    assert!(!super::block_intersects_viewport(100.0, 470.0, 480.0, 1800.0));
    assert!(!super::block_intersects_viewport(1810.0, 2000.0, 480.0, 1800.0));
}

#[test]
fn relative_markdown_link_resolves_against_active_file_dir_and_blocks_escape() {
    let resolved = super::resolve_relative_link_target(
        "c:/workspace/repo",
        "docs/guide.md",
        "./sub/other.md#sec",
    );
    assert_eq!(resolved.as_deref(), Some("docs/sub/other.md"));
    let sibling = super::resolve_relative_link_target(
        "c:/workspace/repo",
        "docs/sub/guide.md",
        "../index.md",
    );
    assert_eq!(sibling.as_deref(), Some("docs/index.md"));
    assert_eq!(
        super::resolve_relative_link_target("c:/workspace/repo", "docs/guide.md", "../../etc.md"),
        None
    );
}

#[test]
fn compute_scroll_offset_y_translates_smoothly_and_handles_non_finite() {
    assert_eq!(super::compute_scroll_offset_y(16.0, 0.0), 0.0);
    assert_eq!(super::compute_scroll_offset_y(16.0, 36.0), -36.0);
    assert_eq!(super::compute_scroll_offset_y(16.0, 131.0), -131.0);
    assert_eq!(super::compute_scroll_offset_y(280.0, 500.0), -236.0);
    assert_eq!(super::compute_scroll_offset_y(f32::NAN, 100.0), -100.0);
    assert_eq!(super::compute_scroll_offset_y(16.0, f32::NAN), 0.0);
    assert_eq!(super::compute_scroll_offset_y(16.0, -50.0), 0.0);
}

fn build_split_markdown_session(
    dir: &std::path::Path,
) -> crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost> {
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::tabs_state::PreviewMode;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
    use std::num::NonZeroU32;

    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    let mut md = String::from(
        "# KPUI 开源生态 —— 全周期主实施计划、无环拓扑 DAG 与 Subagent 派单手册\n\n\
         本文档统领 `code/` 下三大独立开源仓库，并链接 [Docs](https://example.com/docs) 与 **`code/kpui`**。\n\n\
         - **`code/kpui` 核心框架仓**：Wave 0 基线 27 个 Cargo 包 = 24 个库 Crate + 2 个独立外部 CLI 工具。\n\n\
         > 最高演进策略：`Wave 0` 准备阶段 + `Wave 1 ~ Wave 14` 执行与总验收。\n\n",
    );
    for i in 0..80 {
        md.push_str(&format!(
            "## Section {i}\n\nParagraph {i} with `inline_code_{i}` and [Link](https://example.com/{i}).\n\n"
        ));
    }
    std::fs::write(dir.join("plan.md"), &md).unwrap_or_else(|e| panic!("{e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        dir,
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
        .unwrap_or_else(|e| panic!("Split failed: {e}"));
    session
}

fn current_preview_snapshot(
    session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>,
) -> Option<crate::workbench_app::preview::PreviewSnapshot> {
    use kpui::prelude::{Px, Size};
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let c = st.0.controller.borrow();
    let params = crate::workbench_app::region_frame::region_frame_params(
        &c,
        &st.0.shell,
        Size::new(Px(1280.0), Px(820.0)),
        crate::workbench_app::shell_state::SideDockVisibility {
            left: st.0.shell.left.open,
            right: st.0.shell.right.open,
        },
        &st.0.lsp_bridge,
    );
    c.build_editor_area_view(&params).preview_snapshot
}

fn preview_gen_of(session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>) -> u64 {
    session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .controller
        .borrow()
        .editor_area_version()
        .preview_gen
}

#[test]
fn markdown_preview_single_header_scroll_offset_toc_and_no_wedge() {
    use crate::workbench_app::messages::{WorkbenchMsg, preview_actions};
    use crate::workbench_app::preview::PreviewSnapshot;
    use kpui::prelude::{LocalNodeKey, NodeKey};

    let dir = std::env::temp_dir().join(format!("kode_md_overhaul_{}", std::process::id()));
    let mut session = build_split_markdown_session(&dir);

    let editor_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing editor slots"));
    let preview_header_key = NodeKey::from_str("kode/preview/surface").child(2).child(1);
    assert!(
        editor_slots.iter().all(|s| s.key != preview_header_key),
        "redundant Markdown Preview | TOC top sub-bar must be omitted so preview sits flush"
    );
    for slot in editor_slots {
        if let Some(txt) = session.runtime.kernel().committed_text(session.scopes.editor, slot) {
            assert!(!txt.contains("blocks ·"), "debug counter HUD must be removed, found: {txt}");
        }
    }

    let gen_before = preview_gen_of(&session);
    session
        .dispatch_message(WorkbenchMsg::PreviewAction(preview_actions::encode_toggle_toc()))
        .unwrap_or_else(|e| panic!("ToggleToc failed: {e}"));
    let toc_rail_key = NodeKey::from_str("kode/preview/surface").child(2).child(3);
    assert!(
        session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.editor)
            .unwrap_or_default()
            .iter()
            .any(|s| s.key == toc_rail_key),
        "TOC rail must mount after ToggleToc"
    );
    assert!(preview_gen_of(&session) > gen_before, "ToggleToc must bump preview_gen");

    let content_key = NodeKey::from_str("kode/preview/surface").child(2).child(2).child(1);
    let scrolled = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .controller
        .borrow_mut()
        .scroll_active_preview_vertical(5);
    assert!(scrolled);
    let _ = session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(content_key))
        .unwrap_or_else(|| panic!("expected LOCAL_OFFSET on stream_content"));
    assert!(ov.has_local_offset() && !ov.is_overlay() && ov.offset_y_px() < -10.0);

    let target_line = match current_preview_snapshot(&session) {
        Some(PreviewSnapshot::Markdown { doc, .. }) => doc.toc[20].source_line,
        other => panic!("expected markdown snapshot, got {other:?}"),
    };
    session
        .dispatch_message(WorkbenchMsg::PreviewAction(preview_actions::encode_jump_heading(target_line)))
        .unwrap_or_else(|e| panic!("JumpHeading failed: {e}"));
    let jump_y = match current_preview_snapshot(&session) {
        Some(PreviewSnapshot::Markdown { scroll_y, .. }) => scroll_y,
        other => panic!("expected markdown snapshot, got {other:?}"),
    };
    assert!(jump_y > 100.0, "JumpHeading must advance preview scroll_y, got {jump_y}");

    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("ToggleSettings failed: {e}"));
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.settings_open);
    assert!(!session.runtime.is_frame_circuit_open());
    assert!(session.runtime.recent_runtime_errors().next().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_code_inside_or_outside_links_never_emits_underline_highlight() {
    let inline = parse_inline("Use `code/kpui` and [`wrapped`](https://example.com) and [docs](https://example.com)");
    let code_flags: Vec<_> = inline
        .spans
        .iter()
        .filter(|s| s.has(INLINE_CODE))
        .collect();
    assert_eq!(code_flags.len(), 2);
    let link_only: Vec<_> = inline
        .spans
        .iter()
        .filter(|s| s.has(INLINE_LINK) && !s.has(INLINE_CODE))
        .collect();
    assert_eq!(link_only.len(), 1);
    assert_eq!(&inline.text[link_only[0].start..link_only[0].end], "docs");
}

#[test]
fn markdown_preview_mode_switches_in_place_without_duplicate_tab_and_toc_is_overlay() {
    use crate::workbench_app::messages::{WorkbenchMsg, preview_actions};
    use crate::workbench_app::tabs_state::PreviewMode;
    use kpui::prelude::{LocalNodeKey, NodeKey};

    let dir = std::env::temp_dir().join(format!("kode_md_w13_{}", std::process::id()));
    let mut session = build_split_markdown_session(&dir);

    // Assert localized accessible labels match the Wave 13 contract.
    assert_eq!(crate::workbench_app::i18n::tr("editor-preview-source"), "Markdown Code");
    assert_eq!(crate::workbench_app::i18n::tr("editor-preview-split"), "Markdown Split");
    assert_eq!(crate::workbench_app::i18n::tr("editor-preview-rendered"), "Markdown Preview");

    // Switch from Split -> Preview and verify ZERO duplicate auxiliary preview tab mounts.
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Preview))
        .unwrap_or_else(|e| panic!("Preview mode failed: {e}"));
    let aux_preview_tab_key = NodeKey::from_str("kode/editor/tabbar").child(1).child(997_000);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_default();
    assert!(
        slots.iter().all(|s| s.key != aux_preview_tab_key),
        "Markdown Preview mode must switch active tab in-place with zero duplicate tab"
    );

    // Toggle floating TOC and confirm it promotes to an elevated overlay above GFM tables.
    session
        .dispatch_message(WorkbenchMsg::PreviewAction(preview_actions::encode_toggle_toc()))
        .unwrap_or_else(|e| panic!("ToggleToc failed: {e}"));
    let toc_rail_key = NodeKey::from_str("kode/preview/surface").child(2).child(3);
    let toc_ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(toc_rail_key))
        .unwrap_or_else(|| panic!("expected overlay override on floating TOC"));
    assert!(toc_ov.is_overlay(), "floating TOC must be an Anchored overlay");

    // Verify floating TOC width and dynamic height never slice bottom items.
    let (float_w, _) = super::toc::floating_toc_width_and_x(640.0);
    assert!((240.0..=280.0).contains(&float_w), "unexpected float_w={float_w}");
    let (start, shown, est_h) = super::toc::floating_toc_window(12, Some(11), 600.0);
    assert_eq!(shown, 12);
    assert_eq!(start, 0);
    assert!(est_h <= 584.0);
    let (win_start, win_shown, _) = super::toc::floating_toc_window(40, Some(39), 300.0);
    assert_eq!(win_start + win_shown, 40);

    // Switch back to Code cleanly without stale preview tab artifacts.
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Source))
        .unwrap_or_else(|e| panic!("Source mode failed: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
}
