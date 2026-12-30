// @author kongweiguang

//! Unit and `AppRuntime` tests for Sticky Scroll computation, styling, and click-to-jump.

use kpui::prelude::{HeadlessHost, Px, Size, StateMask, WindowId};

use super::*;
use crate::workbench_app::messages::{WorkbenchMsg, chrome_layout::W10Msg};

fn make_buffer(text: &str) -> TextBuffer {
    TextBuffer::new(text).unwrap_or_else(|e| panic!("buffer build failed: {e:?}"))
}

fn open_scrolled_session(
    tag: &str,
    file_name: &str,
    src: &str,
    scroll_lines: i64,
) -> (std::path::PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-{tag}-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(dir.join(file_name), src).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState { font_size: 13, ..Default::default() },
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern(file_name);
    session.dispatch_message(WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.controller.borrow_mut().scroll_active_vertical(scroll_lines);
    session.dispatch_message(WorkbenchMsg::FocusEditor).unwrap_or_else(|e| panic!("{e}"));
    (dir, session)
}

fn order_sample_source() -> String {
    let mut src = String::new();
    for i in 1..=10 {
        src.push_str(&format!("// header {i}\n"));
    }
    src.push_str("impl Order {\n    pub fn is_paid(&self) -> bool {\n");
    for i in 0..80 {
        src.push_str(&format!("        let item_{i} = {i};\n"));
    }
    src.push_str("        true\n    }\n}\n");
    src
}

#[test]
fn sticky_limit_matches_40pct_and_max_5_cap() {
    assert_eq!(sticky_limit(0), 0);
    assert_eq!(sticky_limit(2), 0);
    assert_eq!(sticky_limit(5), 2);
    assert_eq!(sticky_limit(10), 4);
    assert_eq!(sticky_limit(40), 5);
}

#[test]
fn rust_nested_scopes_align_with_folding_map_outermost_to_innermost() {
    let src = "impl Engine {\n    pub fn run(&self) {\n        if self.ready {\n            let a = 1;\n            let b = 2;\n        }\n    }\n}\n";
    let buf = make_buffer(src);
    let folding = FoldingMap::from_lines(src.split('\n'));
    assert!(compute_sticky_headers(&buf, "src/lib.rs", &folding, 1, 20).is_empty());
    let headers = compute_sticky_headers(&buf, "src/lib.rs", &folding, 5, 20);
    assert_eq!(headers.len(), 3);
    assert_eq!(headers[0].line, 1);
    assert!(headers[0].text.contains("impl Engine"));
    assert_eq!(headers[1].line, 2);
    assert!(headers[1].text.contains("pub fn run"));
    assert_eq!(headers[2].line, 3);
    assert!(headers[2].text.contains("if self.ready"));
    assert_eq!(headers[2].depth, 2);
}

#[test]
fn clamp_keeps_outermost_headers_when_over_limit() {
    let headers = (1..=6_u64).map(|line| StickyHeaderView { line, text: format!("scope {line}"), depth: 0 }).collect();
    let clamped = clamp_to_outermost(headers, 3);
    assert_eq!(clamped.iter().map(|h| h.line).collect::<Vec<_>>(), vec![1, 2, 3]);
}

#[test]
fn markdown_headers_respect_nesting_and_ignore_fenced_code_comments() {
    let src = "# Top\nIntro line\n```bash\n# not a heading\n```\n## Sub\n### Leaf\nbody text\n";
    let buf = make_buffer(src);
    let headers = compute_sticky_headers(&buf, "README.md", &FoldingMap::new(1), 8, 20);
    assert_eq!(headers.iter().map(|h| h.line).collect::<Vec<_>>(), vec![1, 6, 7]);
    assert!(headers[0].text.starts_with("# Top"));
    assert!(headers[1].text.starts_with("## Sub"));
    assert!(headers[2].text.starts_with('#'));
}

#[test]
fn sticky_rows_emit_syntax_spans_divider_color_and_exact_non_overlapping_height() {
    let mut src = String::from("fn item_00032(x: u32) -> u32 {\n");
    for i in 0..80 {
        src.push_str(&format!("    let y_{i} = x.wrapping_add({i});\n"));
    }
    src.push_str("    y_0\n}\n");
    let (dir, session) = open_scrolled_session("w28-sticky", "perf_sample.rs", &src, 2);
    let colors = crate::workbench_app::theme::theme_colors_for_preset(crate::theme::KodeThemeId::KodeDark);
    let palette = crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeDark);
    let row_h = crate::theme::metrics::code_line_height_px(13.0);
    let sticky_root = NodeKey::from_str("kode/editor/surface").child(10).child(9);
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing editor slots"));
    let text_idx = slots.iter().position(|s| s.key == sticky_root.child(1).child(4)).unwrap_or_else(|| panic!("missing sticky text"));
    let paint_spans = kernel.committed_text_spans(session.scopes.editor, &slots[text_idx]).unwrap_or_else(|| panic!("missing sticky syntax spans"));
    let distinct: std::collections::HashSet<_> = paint_spans.iter().map(|s| s.style()).collect();
    assert!(distinct.len() >= 2, "expected multi-color syntax tokens, got {paint_spans:?}");
    let div_idx = slots.iter().position(|s| s.key == sticky_root.child(99)).unwrap_or_else(|| panic!("missing sticky divider"));
    let div_res = session.runtime.style_table().resolve(slots[div_idx].style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
    let white = kpui::types::Color::from_rgba8_unpremultiplied(0xFF, 0xFF, 0xFF, 0xFF);
    assert_eq!(div_res.background(), colors.divider);
    assert_ne!(div_res.background(), white);
    assert_ne!(div_res.border_color(), white);
    let content_top = crate::theme::metrics::TOP_BAR + crate::theme::metrics::TAB_HEIGHT;
    let sticky_b = session.runtime.frame_plan().quads().iter().find(|q| q.bg_color_a == colors.card_elevated.0 && q.bounds[1] >= content_top - 1.0 && q.bounds[2] >= 400.0).map(|q| q.bounds).unwrap_or_else(|| panic!("missing sticky quad"));
    assert!((sticky_b[3] - (row_h + 2.0)).abs() <= 0.5, "sticky height {} != {}", sticky_b[3], row_h + 2.0);
    if let Some(code_b) = session.runtime.frame_plan().quads().iter().find(|q| q.bg_color_a == colors.active_line.0).map(|q| q.bounds) {
        assert!(code_b[1] >= sticky_b[1] + sticky_b[3] - 0.5, "code row y={} overlaps sticky bottom={}", code_b[1], sticky_b[1] + sticky_b[3]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sticky_header_styles_use_pointer_cursor_and_hover_highlight_in_dark_and_light() {
    use crate::workbench_app::theme::UiTheme;
    use kpui::prelude::CursorIcon;
    let (dir, mut session) = open_scrolled_session("w44-sticky-style", "order.rs", &order_sample_source(), 39);
    let sticky_root = NodeKey::from_str("kode/editor/surface").child(10).child(9);
    for (ui_theme, preset) in [(UiTheme::Dark, crate::theme::KodeThemeId::KodeDark), (UiTheme::Light, crate::theme::KodeThemeId::KodeLight)] {
        session.dispatch_message(WorkbenchMsg::SetTheme(ui_theme)).unwrap_or_else(|e| panic!("{e}"));
        let palette = crate::workbench_app::theme::palette_for_preset(preset);
        let kernel = session.runtime.kernel();
        let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing editor slots"));
        let row_idx = slots.iter().position(|s| s.key == sticky_root.child(1)).unwrap_or_else(|| panic!("missing sticky row 1"));
        let gutter = slots.iter().find(|s| s.key == sticky_root.child(1).child(1)).unwrap_or_else(|| panic!("missing sticky gutter"));
        let code = slots.iter().find(|s| s.key == sticky_root.child(1).child(3)).unwrap_or_else(|| panic!("missing sticky code layer"));
        for (label, sid) in [("row", slots[row_idx].style), ("gutter", gutter.style), ("code_layer", code.style)] {
            let entry = session.runtime.style_table().get(sid).unwrap_or_else(|e| panic!("{label}: {e:?}"));
            assert_eq!(entry.cursor(), Some(CursorIcon::Pointer), "{preset:?} sticky {label} must use Pointer");
        }
        let table = session.runtime.style_table();
        let base_res = table.resolve(slots[row_idx].style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
        let hover_res = table.resolve(slots[row_idx].style, StateMask::HOVER, &palette).unwrap_or_else(|e| panic!("{e:?}"));
        let root_slot = slots.iter().find(|s| s.key == sticky_root).unwrap_or_else(|| panic!("missing sticky root"));
        let root_res = table.resolve(root_slot.style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
        assert_ne!(hover_res.background(), base_res.background(), "{preset:?} sticky hover must change bg");
        assert_ne!(hover_res.background(), root_res.background(), "{preset:?} sticky hover must differ from root bg");
        assert!(kernel.committed_action_binding(session.scopes.editor, row_idx, 0).is_some(), "sticky row must bind on_click");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clicking_sticky_header_jumps_declaration_to_viewport_top_and_updates_region_editor() {
    let (dir, mut session) = open_scrolled_session("w44-sticky-click", "order.rs", &order_sample_source(), 39);
    let sticky_root = NodeKey::from_str("kode/editor/surface").child(10).child(9);
    let (line1, line2) = {
        let kernel = session.runtime.kernel();
        let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing editor slots"));
        let r1 = slots.iter().position(|s| s.key == sticky_root.child(1)).unwrap_or_else(|| panic!("missing row 1"));
        let r2 = slots.iter().position(|s| s.key == sticky_root.child(2)).unwrap_or_else(|| panic!("missing row 2"));
        let p1 = kernel.committed_action_binding(session.scopes.editor, r1, 0).map(|(_, _, p)| p).unwrap_or_else(|| panic!("missing row 1 binding"));
        let p2 = kernel.committed_action_binding(session.scopes.editor, r2, 0).map(|(_, _, p)| p).unwrap_or_else(|| panic!("missing row 2 binding"));
        (p1, p2)
    };
    assert_eq!(line1, 11, "sticky row 1 must target `impl Order` on line 11");
    assert_eq!(line2, 12, "sticky row 2 must target `pub fn is_paid` on line 12");
    session.emit_counters.reset();
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::JumpToLineTop(line1))).unwrap_or_else(|e| panic!("{e}"));
    let counts = session.emit_counters.snapshot();
    assert!(counts.editor >= 1, "clicking sticky header must re-emit REGION_EDITOR, got {counts:?}");
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(st.0.shell.editor_scroll_line, 10);
    let ctrl = st.0.controller.borrow();
    assert_eq!(ctrl.active_view_state().scroll_line, 10);
    assert_eq!(ctrl.cursor_line_1based(), 11);
    let _ = std::fs::remove_dir_all(&dir);
}
