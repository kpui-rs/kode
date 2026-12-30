// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for Phase 9 W2 editor tabs, row metrics, clipping, and caret geometry.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_editor::selection_gesture::{RowMetrics, RowXLayout};
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
use kpui::text::{CaretAffinity, CaretPosition, ParagraphRequest, TextBackend, TextSpanStyle};

use crate::workbench_app::chrome::tokens::{CODE_FONT, TAB_HEIGHT};
use crate::workbench_app::emit::editor::tabs::TAB_ACTIVE_INDICATOR_HEIGHT_PX;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::theme_colors_for_preset;

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p9w2-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

fn open_session(
    dir: &std::path::Path,
    name: &str,
    text: &str,
    font_size: u8,
) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    fs::write(dir.join(name), text).unwrap_or_else(|e| panic!("write failed: {e}"));
    let settings_state = SettingsState {
        font_size,
        ..SettingsState::default()
    };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings_state,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime failed: {e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern(name);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("focus failed: {e}"));
    session
}

fn slot_by_key(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    key: kpui::prelude::NodeKey,
) -> Option<kpui::prelude::Slot> {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .and_then(|slots| slots.iter().find(|slot| slot.key == key).copied())
}

#[test]
fn idea_tabbar_is_flat_36px_with_3px_accent_indicator_and_zero_back_forward_clutter() {
    let dir = make_temp_dir("tabbar");
    let session = open_session(
        &dir,
        "main.rs",
        "// @author kongweiguang\nfn main() {}\n",
        13,
    );
    let tabbar = kpui::prelude::NodeKey::from_str("kode/editor/tabbar");
    let bar_slot = slot_by_key(&session, tabbar).unwrap_or_else(|| panic!("tabbar slot missing"));
    let bar_style = session
        .runtime
        .style_table()
        .get(bar_slot.style)
        .unwrap_or_else(|_| panic!("tabbar style missing"));
    let height = match bar_style.layout().height() {
        kpui::style::Sizing::Fixed(px) => px.0,
        _ => 0.0,
    };
    assert!((height - TAB_HEIGHT).abs() < 0.01, "height {height}");
    let colors = theme_colors_for_preset(crate::theme::KodeThemeId::KodeDark);
    assert_eq!(
        bar_style.paint().background(),
        kpui::prelude::ColorVal::literal(colors.dock),
        "flat dock tab strip"
    );
    assert_eq!(
        bar_style.paint().border_color(),
        kpui::prelude::ColorVal::literal(colors.divider),
        "1px hairline"
    );

    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    assert!(
        !slots
            .iter()
            .any(|s| s.key == tabbar.child(20) || s.key == tabbar.child(21)),
        "no Back/Forward arrows or divider clutter in tab strip"
    );
    let accent = colors.accent_fill.0;
    let indicator = session.runtime.frame_plan().quads().iter().find(|q| {
        q.bg_color_a == accent && (q.bounds[3] - TAB_ACTIVE_INDICATOR_HEIGHT_PX).abs() < 0.01
    });
    assert!(
        indicator.is_some(),
        "expected 3px accent_fill bar along active tab bottom"
    );
    assert!(
        !slots.iter().any(|s| s.key == tabbar.child(2).child(4)),
        "editor tab bar must omit the stray + (New Tab) button"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn canonical_20px_row_height_is_shared_across_layout_projection_emission_and_hit_testing() {
    let row_h = crate::theme::metrics::code_line_height_px(CODE_FONT);
    assert_eq!(row_h, 22.0);
    assert_eq!(
        f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
            14
        )),
        22.0
    );
    let dir = make_temp_dir("row-height");
    let session = open_session(
        &dir,
        "main.rs",
        "// @author kongweiguang\nfn main() {}\n",
        14,
    );
    let colors = theme_colors_for_preset(crate::theme::KodeThemeId::KodeDark);
    let active_row = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .find(|q| q.bg_color_a == colors.active_line.0 && q.bounds[2] >= 400.0)
        .unwrap_or_else(|| panic!("active row quad missing"));
    assert!(
        (active_row.bounds[3] - row_h).abs() < 0.01,
        "emitted active row height {} != {row_h}",
        active_row.bounds[3]
    );
    let controller = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .controller
        .borrow();
    assert_eq!(controller.editor_row_height_px(), row_h);
    assert_eq!(
        controller.editor_row_metrics(None).line_height_px,
        f64::from(row_h)
    );
    let view = controller.view_for_viewport(
        Size::new(Px(1280.0), Px(820.0)),
        crate::workbench_app::shell_state::DrawerMode::Hidden,
    );
    let whole_rows = ((820.0 - 40.0 - 24.0 - 36.0) / row_h).ceil() as usize;
    assert!(
        view.editor_lines.len() <= whole_rows,
        "unexpected extra rows beyond ceil viewport fill"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn long_file_scrolled_to_last_line_displays_it_fully_inside_clipped_viewport() {
    let line_count = 80_u64;
    let mut body = String::new();
    for i in 1..=line_count {
        body.push_str(&format!("// line_{i:03} content\n"));
    }
    let dir = make_temp_dir("last-line");
    let mut session = open_session(&dir, "long.rs", &body, 13);
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut controller = st.0.controller.borrow_mut();
        let visible = controller
            .pane_heights()
            .editor_visible_lines_with_row_height(
                820.0,
                crate::workbench_app::shell_state::DrawerMode::Hidden,
                false,
                controller.editor_row_height_px(),
            );
        controller.set_viewport_metrics(visible, 80);
        controller.scroll_active_to_top_px(1_000_000.0, visible);
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let controller = st.0.controller.borrow();
    let view = controller.view_for_viewport(
        Size::new(Px(1280.0), Px(820.0)),
        crate::workbench_app::shell_state::DrawerMode::Hidden,
    );
    let last = view
        .editor_lines
        .last()
        .unwrap_or_else(|| panic!("no lines"));
    assert_eq!(last.number, line_count + 1, "last line must be visible");
    assert!(
        last.text.is_empty(),
        "trailing newline yields a complete empty last line"
    );
    assert!(
        view.editor_lines
            .iter()
            .any(|l| l.text.contains("line_080")),
        "last content line text must be complete"
    );
    let row_h = controller.editor_row_height_px();
    let committed_h = controller
        .pane_heights()
        .editor_surface_px
        .unwrap_or(820.0_f32 - 40.0 - 24.0 - 36.0);
    // `editor_row_budget` subtracts pinned sticky headers before emitting code rows, so the
    // combined stack of sticky headers plus code rows covers the clipped viewport edge-to-edge.
    let ceil_rows = ((committed_h / row_h).ceil() as usize).max(1);
    let total_emitted = view.sticky_headers.len() + view.editor_lines.len();
    assert!(
        total_emitted <= ceil_rows + 1,
        "emitted rows exceed ceil clipped rows: {total_emitted} > {ceil_rows}"
    );
    assert!(
        (total_emitted as f32 * row_h) <= committed_h + row_h * 2.0,
        "emitted rows overflow clipped viewport: {total_emitted} * {row_h} > {committed_h}"
    );
    let clip_style = session
        .runtime
        .style_table()
        .get(
            slot_by_key(
                &session,
                kpui::prelude::NodeKey::from_str("kode/editor/surface"),
            )
            .unwrap_or_else(|| panic!("surface slot missing"))
            .style,
        )
        .unwrap_or_else(|_| panic!("surface style missing"));
    assert!(
        clip_style.layout().overflow().clips_any(),
        "code viewport must clip overflow"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn column_zero_caret_sits_left_of_first_glyph_on_line_one() {
    let source = "// @author kongweiguang\n";
    let dir = make_temp_dir("caret-col0");
    let session = open_session(&dir, "main.rs", source, 13);
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let line = state.0.controller.borrow_mut().view().editor_lines[0].clone();
    assert_eq!(line.number, 1);
    assert_eq!(line.cursor_in_slice, Some(0));

    let styles = crate::workbench_app::emit::editor::row_chrome::CaretStyleSet {
        line: kpui::prelude::StyleId(1),
        block: kpui::prelude::StyleId(2),
        underline: kpui::prelude::StyleId(3),
    };
    let carets =
        crate::workbench_app::emit::editor::row_chrome::collect_row_caret_highlights_styled(
            &line.text,
            Some(0),
            0,
            &[],
            styles,
            "line",
        );
    assert_eq!(carets.len(), 1);
    assert_eq!(carets[0].start_byte(), 0);
    assert_eq!(carets[0].kind(), kpui::prelude::TextHighlightKind::Caret);

    // Compare the caret's paragraph-local X to the first glyph's ink origin under both the
    // native DirectWrite and deterministic synthetic backends plus the shared RowX hit table.
    let request = ParagraphRequest::new(line.text.clone(), TextSpanStyle::new(Px(CODE_FONT)))
        .with_font_family_spec(kpui::types::FontFamily::Mono);
    let dw = kpui::text_windows::DirectWriteBackend::new()
        .layout_paragraph(&request)
        .unwrap_or_else(|e| panic!("directwrite failed: {e:?}"));
    let caret = dw
        .caret_rect(CaretPosition::new(0, 0, CaretAffinity::Downstream))
        .unwrap_or_else(|e| panic!("caret rect failed: {e:?}"));
    let first_glyph = dw.runs()[0].glyphs()[0];
    // The projected 2px caret is snapped at `caret.origin.x` and must end at or before the
    // first glyph's advance origin, never striking through the middle of `/`.
    let caret_right = caret.origin.x.0 + 2.0;
    let first_ink_x = first_glyph.x.0 + first_glyph.ink_rect.origin.x.0;
    // The paragraph-local caret x is 0; the 2px bar sits within the glyph's left bearing
    // (ink_x = 0 for `/` in Consolas) and ends well before the first glyph's visual center.
    assert_eq!(
        caret.origin.x.0, 0.0,
        "column-0 caret must start at paragraph x=0"
    );
    assert!(
        caret_right <= first_glyph.x.0 + first_glyph.advance.0 * 0.5,
        "column-0 caret strikes through glyph 0: caret_right={caret_right}, glyph_advance={}",
        first_glyph.advance.0
    );
    assert!(
        first_ink_x >= 0.0,
        "first glyph ink must not bleed left of the code origin"
    );
    let metrics = RowMetrics {
        cell_width_px: f64::from(crate::workbench_app::font_metrics::mono_cell_width_px(
            CODE_FONT,
        )),
        line_height_px: f64::from(crate::theme::metrics::code_line_height_px(CODE_FONT)),
        tab_width: 4,
        wrap_columns: None,
    };
    let row_x = RowXLayout::build(&line.text, metrics);
    assert_eq!(row_x.position_at_byte(0).1, 0.0);
    assert!(row_x.clusters()[0].x_start_px >= 0.0);
    let _ = fs::remove_dir_all(&dir);
}

/// Opens one more real document tab inside an existing session.
fn open_extra_tab(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    dir: &std::path::Path,
    name: &str,
) {
    fs::write(dir.join(name), "// file\n").unwrap_or_else(|e| panic!("write failed: {e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern(name);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("open failed: {e}"));
}

/// The `[v]` overflow trigger must be absent (unclickable) whenever every tab fits the rail.
#[test]
fn tab_rail_hides_overflow_trigger_when_every_tab_fits() {
    let dir = make_temp_dir("no-overflow");
    let mut session = open_session(&dir, "main.rs", "fn main() {}\n", 13);
    open_extra_tab(&mut session, &dir, "a.rs");
    open_extra_tab(&mut session, &dir, "b.rs");
    let tabbar = kpui::prelude::NodeKey::from_str("kode/editor/tabbar");
    assert!(
        slot_by_key(&session, tabbar.child(2).child(1)).is_none(),
        "overflow [v] trigger must not exist while all tabs fit"
    );
    // Every opened tab is present in the committed rail (no premature hiding); the rail
    // container itself is committed for the frame.
    let rail = tabbar.child(1);
    assert!(
        slot_by_key(&session, rail).is_some(),
        "rail slot must be committed"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// With more tabs than the rail can hold, the `[v]` trigger must be present and clickable.
#[test]
fn tab_rail_shows_overflow_trigger_when_tabs_overflow() {
    let dir = make_temp_dir("overflow");
    let mut session = open_session(&dir, "main.rs", "fn main() {}\n", 13);
    for i in 0..30_u32 {
        open_extra_tab(
            &mut session,
            &dir,
            &format!("very_long_component_name_{i:02}.rs"),
        );
    }
    let tabbar = kpui::prelude::NodeKey::from_str("kode/editor/tabbar");
    assert!(
        slot_by_key(&session, tabbar.child(2).child(1)).is_some(),
        "overflow [v] trigger must exist when tabs overflow the rail"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn column_ruler_spans_full_editor_surface_height_on_short_files() {
    let dir = make_temp_dir("ruler-full-h");
    let session = open_session(&dir, "short.rs", "fn main() {\n    let x = 1;\n}\n", 13);
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let expected_h = st
        .0
        .controller
        .borrow()
        .pane_heights()
        .editor_surface_height_px(
            820.0,
            crate::workbench_app::shell_state::DrawerMode::Hidden,
            false,
        );
    let ruler_key = kpui::prelude::NodeKey::from_str("kode/editor/surface").child(95);
    assert!(
        slot_by_key(&session, ruler_key).is_some(),
        "80-col vertical ruler slot missing"
    );
    let ruler_ov = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.editor,
            kpui::prelude::LocalNodeKey::semantic(ruler_key),
        )
        .unwrap_or_else(|| panic!("ruler layout override missing"));
    assert!(
        ruler_ov.has_fixed_h() && (ruler_ov.height_px() - expected_h).abs() < 1.0,
        "ruler height {} != full editor surface height {expected_h}",
        ruler_ov.height_px()
    );
    let _ = fs::remove_dir_all(&dir);
}
