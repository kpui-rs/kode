// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 56 Track 4 tests: 550-line Markdown source highlighting & scroll non-freeze,
//! Split-mode `SplitScroll` sync with anti-oscillation latching, interactive `#anchor`/local/
//! external preview links, task toggle regression, and Dark/Light WCAG AA contrast audit.

use std::num::NonZeroU32;
use std::path::Path;

use kode_editor::LexerState;
use kode_preview::{RichMarkdownBlock, build_rich_markdown, parse_markdown};
use kpui::kit::contrast_ratio;
use kpui::platform::PlatformCommand;
use kpui::prelude::{Color, HeadlessHost, NodeKey, Px, Size, WindowId};

use crate::theme::KodeThemeId;
use crate::workbench_app::messages::{WorkbenchMsg, preview_actions};
use crate::workbench_app::model::SyntaxKind;
use crate::workbench_app::preview::PreviewSnapshot;
use crate::workbench_app::syntax::syntax_line;
use crate::workbench_app::tabs_state::PreviewMode;
use crate::workbench_app::theme::theme_colors_for_preset;

/// Alpha-composites straight/premul `fg` over opaque `bg`.
fn composite_over(fg: Color, bg: Color) -> Color {
    let [fr, fg_c, fb, fa] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let inv = 255_u32.saturating_sub(u32::from(fa));
    let mix = |f: u8, b: u8| -> u8 {
        (u32::from(f) + (u32::from(b) * inv + 127) / 255).min(255) as u8
    };
    Color::from_rgba8_unpremultiplied(mix(fr, br), mix(fg_c, bg_c), mix(fb, bb), 255)
}

fn build_rich_550_line_markdown() -> String {
    let mut md = String::from(
        "# Main Architecture Guide\n\n\
         Intro with **bold**, *italic*, ***both***, ~~old~~, `inline()`, **bold with `code`**, \
         [Jump Deep](#deep-target), [Guide](./docs/guide.md#install), and [Site](https://example.com/docs).\n\n\
         > Blockquote line with `quoted_code` and [ref](https://example.com/quote)\n\n\
         - [ ] Unchecked task item\n\
         - [x] Checked task item\n\
         1. Ordered item one\n\
         2. Ordered item two\n\n\
         ---\n\n\
         | Column | Value | Note |\n\
         | :--- | :---: | ---: |\n\
         | Alpha | `42` | **ok** |\n\
         | Beta | `99` | *live* |\n\n\
         ````markdown\n\
         # Example inside fence\n\
         ```rust\n\
         fn nested_example() {}\n\
         ```\n\
         Still inside outer markdown fence\n\
         ````\n\n",
    );
    for i in 0..120 {
        md.push_str(&format!(
            "## Section {i}\n\n\
             Paragraph {i} with **bold_{i}**, *ital_{i}*, `code_{i}`, and [link_{i}](https://example.com/{i}).\n\n\
             - Bullet {i} item\n\n"
        ));
    }
    md.push_str("#### Deep Target\n\nReached deep heading anchor.\n");
    md
}

fn init_session_with_files(
    dir: &Path,
    files: &[(&str, &str)],
    open_path: &str,
) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    for (rel, content) in files {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent failed: {e}"));
        }
        std::fs::write(&full, content).unwrap_or_else(|e| panic!("write {rel} failed: {e}"));
    }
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
        .intern(open_path);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("OpenFile failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Split))
        .unwrap_or_else(|e| panic!("Split failed: {e}"));
    session
}

fn active_markdown_doc(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
) -> (std::sync::Arc<kode_preview::RichMarkdownDoc>, f32) {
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
    match c.build_editor_area_view(&params).preview_snapshot {
        Some(PreviewSnapshot::Markdown { doc, scroll_y, .. }) => (doc, scroll_y),
        other => panic!("expected markdown snapshot, got {other:?}"),
    }
}

#[test]
fn markdown_550_line_source_highlighting_covers_all_constructs_and_fences() {
    let src = build_rich_550_line_markdown();
    let line_count = src.lines().count();
    assert!(line_count >= 500, "expected >= 500 lines, got {line_count}");

    let mut state = LexerState::INITIAL;
    let mut seen = Vec::new();
    for (idx, line) in src.lines().enumerate() {
        let spans = syntax_line("guide.md", line, &mut state)
            .unwrap_or_else(|e| panic!("line {} lex failed: {e}", idx + 1));
        let mut prev_end = 0_u32;
        for sp in &spans {
            assert!(
                sp.start_byte >= prev_end && sp.end_byte > sp.start_byte,
                "invalid span order on line {}: {spans:?}",
                idx + 1
            );
            assert!(sp.end_byte as usize <= line.len());
            prev_end = sp.end_byte;
            if !seen.contains(&sp.kind) {
                seen.push(sp.kind);
            }
        }
    }
    for expected in [
        SyntaxKind::MarkdownCode,
        SyntaxKind::Keyword,
        SyntaxKind::Comment,
        SyntaxKind::String,
        SyntaxKind::Attribute,
        SyntaxKind::Type,
        SyntaxKind::Number,
        SyntaxKind::Tag,
    ] {
        assert!(seen.contains(&expected), "missing markdown role {expected:?} in {seen:?}");
    }

    // Verify nested ```rust inside ````markdown does NOT close the outer fence early.
    let mut fence_state = LexerState::INITIAL;
    let _ = syntax_line("f.md", "````markdown", &mut fence_state);
    let _ = syntax_line("f.md", "```rust", &mut fence_state);
    let inside = syntax_line("f.md", "# still code comment", &mut fence_state)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(inside.iter().all(|s| s.kind == SyntaxKind::String));
    let _ = syntax_line("f.md", "```", &mut fence_state);
    let still_inside = syntax_line("f.md", "# also still code", &mut fence_state)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(still_inside.iter().all(|s| s.kind == SyntaxKind::String));
    let _ = syntax_line("f.md", "````", &mut fence_state);
    let after = syntax_line("f.md", "# Real Heading", &mut fence_state)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(after.iter().any(|s| s.kind == SyntaxKind::MarkdownCode));

    // Bold wrapping inline code preserves distinct inline code coloring.
    let mut em_state = LexerState::INITIAL;
    let nested = syntax_line("f.md", "**bold with `code` inside**", &mut em_state)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(nested.iter().any(|s| s.kind == SyntaxKind::Keyword));
    assert!(nested.iter().any(|s| s.kind == SyntaxKind::String));

    // HorizontalRule parses cleanly into RichMarkdownDoc.
    let parsed = parse_markdown(&src).unwrap_or_else(|e| panic!("{e}"));
    let doc = build_rich_markdown(&parsed);
    assert!(doc.blocks.iter().any(|b| matches!(b, RichMarkdownBlock::HorizontalRule { .. })));
    assert!(doc.heading_line_for_anchor("#deep-target").is_some());
}

#[test]
fn split_mode_scroll_sync_aligns_without_oscillation_on_550_line_doc() {
    let dir = std::env::temp_dir().join(format!("kode_w56_md_sync_{}", std::process::id()));
    let md = build_rich_550_line_markdown();
    let mut session = init_session_with_files(&dir, &[("guide.md", &md)], "guide.md");

    let mut last_y = -1.0_f32;
    for scroll_line in [0_u64, 40, 120, 260, 420, 520] {
        let echo_source = {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
            let mut c = st.0.controller.borrow_mut();
            c.jump_to_line_col(scroll_line, 0);
            let _ = c.sync_preview_from_source();
            // Immediate reverse echo must be suppressed by the quantized SyncLatch.
            c.sync_source_from_preview()
        };
        assert_eq!(
            echo_source, None,
            "reverse sync bounced back at source line {scroll_line}"
        );
        let (_, y) = active_markdown_doc(&session);
        assert!(
            y >= last_y,
            "preview scroll regressed: {y} < {last_y} at line {scroll_line}"
        );
        last_y = y;
        let _ = session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(last_y > 500.0, "expected deep preview scroll_y, got {last_y}");
    assert!(!session.runtime.is_frame_circuit_open());
    assert!(session.runtime.recent_runtime_errors().next().is_none());

    // Toggle task checkbox regression check (previously passed line 0 and silently failed).
    let task_line = md
        .lines()
        .position(|l| l.trim_start().starts_with("- [ ] "))
        .map(|i| i as u64 + 1)
        .unwrap_or_else(|| panic!("expected unchecked task line"));
    session
        .dispatch_message(WorkbenchMsg::PreviewAction(preview_actions::encode_toggle_task(task_line)))
        .unwrap_or_else(|e| panic!("toggle task failed: {e}"));
    let updated_text = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .controller
        .borrow()
        .active_buffer()
        .unwrap_or_else(|| panic!("missing buffer"))
        .read_text()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        updated_text.contains("- [x] Unchecked task item"),
        "task checkbox toggle must update source buffer"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn click_preview_link(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    block_idx: usize,
    link_idx: usize,
) {
    session
        .dispatch_message(WorkbenchMsg::PreviewAction(
            preview_actions::encode_activate_link(block_idx, link_idx),
        ))
        .unwrap_or_else(|e| panic!("link ({block_idx}, {link_idx}) failed: {e}"));
}

fn notice_contains(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    needle: &str,
) -> bool {
    session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .shell
        .notice
        .as_deref()
        .is_some_and(|n| n.contains(needle))
}

fn active_cursor_line_1based(session: &crate::fixture::WorkbenchSession<HeadlessHost>) -> usize {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let c = st.0.controller.borrow();
    let offset = c.active_view_state().offset;
    let buf = c.active_buffer().unwrap_or_else(|| panic!("missing buffer"));
    let prefix = buf
        .read_range(kode_buffer::ByteOffset(0), kode_buffer::ByteOffset(offset))
        .unwrap_or_else(|e| panic!("{e}"));
    prefix.iter().filter(|b| **b == b'\n').count() + 1
}

#[test]
fn interactive_preview_links_handle_anchor_relative_traversal_and_external_urls() {
    let dir = std::env::temp_dir().join(format!("kode_w56_md_links_{}", std::process::id()));
    let main_md = concat!(
        "# Top\n\n",
        "Links: [Deep](#deep-h4) [Guide](./docs/guide.md) [Escape](../../secret.md) ",
        "[Missing](./nope.md) [External](https://example.com/safe) [BadAnchor](#missing-anchor)\n\n",
        "Filler one.\n\nFiller two.\n\n",
        "#### Deep H4\n\nAnchor destination.\n",
    );
    let mut session = init_session_with_files(
        &dir,
        &[("index.md", main_md), ("docs/guide.md", "# Guide\n\nOpened.\n")],
        "index.md",
    );
    let (doc, _) = active_markdown_doc(&session);
    let idx = doc
        .blocks
        .iter()
        .position(|b| matches!(b, RichMarkdownBlock::Paragraph { inline, .. } if inline.links.len() == 6))
        .unwrap_or_else(|| panic!("expected multi-link paragraph"));
    let chip_key = NodeKey::from_str("kode/preview/surface")
        .child(2).child(2).child(1).child(10 + idx as u64).child(2).child(1);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or_default();
    assert!(slots.iter().any(|s| s.key == chip_key), "expected clickable chip for first link");

    click_preview_link(&mut session, idx, 0);
    assert_eq!(active_cursor_line_1based(&session), 9);

    click_preview_link(&mut session, idx, 4);
    assert!(notice_contains(&session, "https://example.com/safe"));
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::SetClipboardText { text } if text == "https://example.com/safe")
    }));

    click_preview_link(&mut session, idx, 2);
    assert!(notice_contains(&session, "../../secret.md"));

    click_preview_link(&mut session, idx, 3);
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.controller.borrow().active_tab().is_some_and(|t| t.display_path().ends_with("index.md")));

    click_preview_link(&mut session, idx, 5);
    assert!(notice_contains(&session, "#missing-anchor"));

    click_preview_link(&mut session, idx, 1);
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.controller.borrow().active_tab().is_some_and(|t| t.display_path().replace('\\', "/").ends_with("docs/guide.md")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn all_twelve_themes_meet_wcag_aa_contrast_on_markdown_preview_and_switcher() {
    use crate::workbench_app::chrome::layout::compute_preview_palette;
    let mut failures = Vec::new();
    for id in KodeThemeId::ALL {
        let name = id.variant_name();
        let c = theme_colors_for_preset(id);
        let pal = compute_preview_palette(c);
        let code_pill_bg = composite_over(pal.code_pill_bg, c.card);
        let code_pill_bq = composite_over(pal.code_pill_bg, c.active_line);
        let table_header_bg = composite_over(pal.table_header_bg, c.card);
        let table_odd_bg = composite_over(pal.table_odd_bg, c.card);
        let strike_bg = composite_over(pal.strike_bg, c.card);
        let link_chip_bg = composite_over(pal.link_chip_bg, c.card);

        let pairs = [
            ("heading1_4/card", c.text_body, c.card, 4.5),
            ("heading5/card", c.text_muted, c.card, 4.5),
            ("heading6/card", c.text_dim, c.card, 4.5),
            ("paragraph/card", c.text_body, c.card, 4.5),
            ("blockquote/active_line", c.text_muted, c.active_line, 4.5),
            ("inline_code/code_pill_card", c.text_body, code_pill_bg, 4.5),
            ("inline_code/code_pill_bq", c.text_body, code_pill_bq, 4.5),
            ("code_header/code_card", c.text_dim, pal.code_card_bg, 4.5),
            ("code_body/code_card", c.text_body, pal.code_card_bg, 4.5),
            ("code_kw/code_card", c.syn_keyword, pal.code_card_bg, 4.5),
            ("code_str/code_card", c.syn_string, pal.code_card_bg, 4.5),
            ("code_fn/code_card", c.syn_fn, pal.code_card_bg, 4.5),
            ("code_cmt/code_card", c.syn_comment, pal.code_card_bg, 4.5),
            ("code_type/code_card", c.syn_type, pal.code_card_bg, 4.5),
            ("code_num/code_card", c.syn_num, pal.code_card_bg, 4.5),
            ("table_header/header_bg", c.text_body, table_header_bg, 4.5),
            ("table_even/card", c.text_body, c.card, 4.5),
            ("table_odd/odd_bg", c.text_body, table_odd_bg, 4.5),
            ("link/card", pal.link_fg, c.card, 4.5),
            ("link/active_line", pal.link_fg, c.active_line, 4.5),
            ("link/table_header_bg", pal.link_fg, table_header_bg, 4.5),
            ("link/table_odd_bg", pal.link_fg, table_odd_bg, 4.5),
            ("link_chip/chip_bg", pal.link_fg, link_chip_bg, 4.5),
            ("strike/strike_bg", pal.strike_fg, strike_bg, 4.5),
            ("src_heading/card", c.syn_fn, c.card, 4.5),
            ("src_bold/card", c.syn_keyword, c.card, 4.5),
            ("src_code/card", c.syn_string, c.card, 4.5),
            ("src_italic/card", c.syn_comment, c.card, 4.5),
            ("src_quote/card", c.syn_type, c.card, 4.5),
            ("src_list/card", c.syn_num, c.card, 4.5),
            ("src_hr/card", c.syn_tag, c.card, 4.5),
            ("switcher_inactive/input_bg", c.text_muted, c.input_bg, 4.5),
            ("switcher_active/accent_fill", Color::WHITE, c.accent_fill, 4.5),
            ("hr_divider/card", pal.hr_color, c.card, 1.25),
        ];
        for (label, fg, bg, min_ratio) in pairs {
            let ratio = contrast_ratio(fg, bg);
            if ratio < min_ratio {
                failures.push(format!("{name}: {label} = {ratio:.2}:1 (< {min_ratio:.2}:1)"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "WCAG AA contrast failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
