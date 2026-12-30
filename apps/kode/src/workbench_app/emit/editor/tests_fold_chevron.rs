// @author kongweiguang
#![deny(unsafe_code)]

//! Regression test guaranteeing expanded fold chevrons use dimmed gutter ink, not guide lines.

use crate::icons::KodeIcon;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kode_editor::visual_row_node_key;
use kode_core::WorkbenchSettings;
use kpui::prelude::{ColorVal, HeadlessHost, NodeKey, Px, ResolvedStyle, Size, Slot, SlotKind, StateMask, WindowId};

use crate::theme::KodeThemeId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::{palette_for_preset, theme_colors_for_preset};

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-b7-fold-chevron-{tag}-{}-{nonce}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    dir
}

fn open_session(dir: &Path) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    fs::write(
        dir.join("main.rs"),
        "fn outer() {\n    let a = 1;\n    let b = 2;\n}\n",
    )
    .unwrap_or_else(|error| panic!("write failed: {error}"));
    let settings_state = SettingsState {
        font_size: 13,
        ..SettingsState::default()
    };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        settings_state,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime failed: {error}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|error| panic!("focus failed: {error}"));
    {
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"));
        let _ = state.0.controller.borrow_mut().flush_deferred_analysis();
    }
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("refresh failed: {error}"));
    session
}

/// Resolves the committed chevron icon slot for `line_number` (`1`-based).
fn chevron_slot(session: &crate::fixture::WorkbenchSession<HeadlessHost>, line_number: u64) -> Slot {
    let lines_root = NodeKey::from_str("kode/editor/surface").child(10);
    let row_node = visual_row_node_key(lines_root, line_number, 0);
    let key = row_node.child(8).child(1);
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .and_then(|slots| slots.iter().find(|slot| slot.key == key).copied())
        .unwrap_or_else(|| panic!("fold chevron icon slot missing for line {line_number}"))
}

fn resolve_style(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    slot: &Slot,
) -> ResolvedStyle {
    let palette = palette_for_preset(KodeThemeId::KodeDark);
    session
        .runtime
        .style_table()
        .resolve(slot.style, StateMask::NONE, &palette)
        .unwrap_or_else(|error| panic!("style resolve failed: {error}"))
}

#[test]
fn expanded_fold_chevron_uses_dimmed_gutter_ink_not_indent_guide_hairline() {
    let dir = make_temp_dir("expanded");
    let mut session = open_session(&dir);
    let palette = palette_for_preset(KodeThemeId::KodeDark);
    let colors = theme_colors_for_preset(KodeThemeId::KodeDark);

    let expanded = chevron_slot(&session, 1);
    assert_eq!(SlotKind::from_raw(expanded.kind), Some(SlotKind::Icon));
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_icon_source(session.scopes.editor, &expanded),
        Some(KodeIcon::ChevronDown.source())
    );
    let expanded_style = resolve_style(&session, &expanded);
    let gutter_dim = ColorVal::literal(colors.gutter_dim)
        .resolve(&palette)
        .unwrap_or_else(|error| panic!("gutter_dim resolve failed: {error}"));
    let guide_active_bg = ColorVal::literal(kpui::kit::with_alpha(colors.text_muted, 0.34))
        .resolve(&palette)
        .unwrap_or_else(|error| panic!("guide resolve failed: {error}"));
    assert_eq!(
        expanded_style.foreground(),
        gutter_dim,
        "expanded fold chevron must use the dimmed gutter ink style"
    );
    assert_ne!(
        expanded_style.background(),
        guide_active_bg,
        "expanded fold chevron must never reuse the indent_guide_active hairline style"
    );
    assert_eq!(
        expanded_style.background().to_rgba8_premul()[3],
        0,
        "expanded fold chevron ink style must not paint a hairline background"
    );
    assert_ne!(
        expanded_style.layout().width(),
        kpui::prelude::Sizing::Fixed(Px(1.0)),
        "expanded fold chevron must not inherit the 1px guide-line width"
    );

    {
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"));
        state.0.controller.borrow_mut().set_fold_anchor_collapsed(0, true);
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("fold refresh failed: {error}"));
    let collapsed = chevron_slot(&session, 1);
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_icon_source(session.scopes.editor, &collapsed),
        Some(KodeIcon::ChevronRight.source())
    );
    let collapsed_style = resolve_style(&session, &collapsed);
    let gutter_active = ColorVal::literal(colors.gutter_active)
        .resolve(&palette)
        .unwrap_or_else(|error| panic!("gutter_active resolve failed: {error}"));
    assert_eq!(
        collapsed_style.foreground(),
        gutter_active,
        "collapsed fold chevron must stay bright with active gutter ink"
    );
    let _ = fs::remove_dir_all(&dir);
}

fn find_slot(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> Slot {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .and_then(|slots| slots.iter().find(|slot| slot.key == key).copied())
        .unwrap_or_else(|| panic!("slot missing for key {key:?}"))
}

fn slot_cursor(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    chain: &[NodeKey],
) -> kpui::prelude::CursorIcon {
    for &key in chain {
        let slot = find_slot(session, key);
        if let Ok(entry) = session.runtime.style_table().get(slot.style)
            && let Some(cursor) = entry.cursor()
        {
            return cursor;
        }
    }
    kpui::prelude::CursorIcon::Default
}

#[test]
fn gutter_orders_line_number_fold_chevron_git_bar_with_correct_cursors() {
    use kpui::prelude::CursorIcon;
    let dir = make_temp_dir("cursor-order");
    let session = open_session(&dir);
    let surface_key = NodeKey::from_str("kode/editor/surface");
    let lines_root = surface_key.child(10);
    let row1 = visual_row_node_key(lines_root, 1, 0);
    let row2 = visual_row_node_key(lines_root, 2, 0);

    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing committed slots"));
    let pos = |k: NodeKey| {
        slots
            .iter()
            .position(|slot| slot.key == k)
            .unwrap_or_else(|| panic!("missing slot {k:?}"))
    };
    assert!(pos(row1.child(2)) < pos(row1.child(8)), "line number must precede fold chevron");
    assert!(pos(row1.child(8)) < pos(row1.child(7)), "fold chevron must precede git bar slot");

    let fold_ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.editor, kpui::prelude::LocalNodeKey::semantic(row1.child(8)))
        .unwrap_or_else(|| panic!("active fold chevron must pin 16px width"));
    assert!((fold_ov.width_px() - 16.0).abs() < f32::EPSILON);

    let icon_ov = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.editor,
            kpui::prelude::LocalNodeKey::semantic(row1.child(8).child(1)),
        )
        .unwrap_or_else(|| panic!("fold chevron icon must pin crisp 11px size"));
    assert!((icon_ov.width_px() - 11.0).abs() < f32::EPSILON);
    assert!((icon_ov.height_px() - 11.0).abs() < f32::EPSILON);

    assert_eq!(
        slot_cursor(&session, &[row1.child(2), row1.child(1), row1, lines_root, surface_key]),
        CursorIcon::Default,
        "line number / gutter must resolve Default arrow cursor"
    );
    assert_eq!(
        slot_cursor(&session, &[row2.child(8), row2.child(1), row2, lines_root, surface_key]),
        CursorIcon::Default,
        "blank fold slot must resolve Default arrow cursor"
    );
    assert_eq!(
        slot_cursor(&session, &[row1.child(8), row1.child(1), row1, lines_root, surface_key]),
        CursorIcon::Pointer,
        "active clickable fold chevron must resolve Pointer cursor"
    );
    assert_eq!(
        slot_cursor(&session, &[row1.child(4), row1.child(3), row1, lines_root, surface_key]),
        CursorIcon::Text,
        "code layer must resolve Text I-beam cursor"
    );
    assert_eq!(
        slot_cursor(&session, &[surface_key]),
        CursorIcon::Default,
        "outer editor surface must resolve Default cursor"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sticky_scroll_gutter_matches_regular_row_order_and_caches_markdown_headers() {
    let dir = make_temp_dir("sticky-align");
    let mut md = String::from("# Top Heading\n\n");
    for i in 0..40 {
        md.push_str(&format!("Paragraph line {i}\n"));
    }
    fs::write(dir.join("notes.md"), &md).unwrap_or_else(|error| panic!("write failed: {error}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState {
            font_size: 13,
            ..SettingsState::default()
        },
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime failed: {error}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .0
        .paths
        .borrow_mut()
        .intern("notes.md");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    {
        let st = session.runtime.state().unwrap_or_else(|error| panic!("{error}"));
        let _ = st.0.controller.borrow_mut().scroll_active_by_lines(10.0, 20);
        let _ = st.0.controller.borrow_mut().scroll_active_by_lines(2.0, 20);
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("rebuild failed: {error}"));

    let sticky_row = NodeKey::from_str("kode/editor/surface")
        .child(10)
        .child(9)
        .child(1);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing committed slots"));
    let pos = |k: NodeKey| {
        slots
            .iter()
            .position(|slot| slot.key == k)
            .unwrap_or_else(|| panic!("missing sticky slot {k:?}"))
    };
    assert!(
        pos(sticky_row.child(2)) < pos(sticky_row.child(8)),
        "sticky line number must precede fold slot"
    );
    assert!(
        pos(sticky_row.child(8)) < pos(sticky_row.child(7)),
        "sticky fold slot must precede git slot"
    );
    let fold_ov = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.editor,
            kpui::prelude::LocalNodeKey::semantic(sticky_row.child(8)),
        )
        .unwrap_or_else(|| panic!("sticky fold slot must pin 16px width"));
    assert!((fold_ov.width_px() - 16.0).abs() < f32::EPSILON);
    let _ = fs::remove_dir_all(&dir);
}

fn assert_fold_pill_styled(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    row1: NodeKey,
    preset: KodeThemeId,
) {
    use kpui::prelude::{CursorIcon, Sizing};
    let pill_key = row1.child(5);
    let pill_text_key = pill_key.child(1);
    let palette = palette_for_preset(preset);
    let colors = theme_colors_for_preset(preset);
    let pill_slot = find_slot(session, pill_key);
    let pill_text_slot = find_slot(session, pill_text_key);
    assert_eq!(SlotKind::from_raw(pill_slot.kind), Some(SlotKind::Container));
    assert_eq!(session.runtime.kernel().committed_text(session.scopes.editor, &pill_text_slot), Some("..."));
    let pill_style = session.runtime.style_table().resolve(pill_slot.style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("pill: {e:?}"));
    let text_style = session.runtime.style_table().resolve(pill_text_slot.style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("text: {e:?}"));
    let is_dark = matches!(preset, KodeThemeId::KodeDark);
    let (expected_bg, expected_border) =
        super::highlight_styles::fold_pill_palette_for(colors, is_dark);
    assert_eq!(pill_style.background(), expected_bg, "{preset:?} fill");
    assert_eq!(pill_style.border_color(), expected_border, "{preset:?} border");
    if !is_dark {
        assert_ne!(
            pill_style.background(),
            colors.card,
            "{preset:?} light fold pill fill must be distinct from editor background"
        );
        assert_ne!(
            pill_style.border_color(),
            colors.divider,
            "{preset:?} light fold pill border must be stronger than divider"
        );
        assert!(
            kpui::kit::contrast_ratio(text_style.foreground(), pill_style.background()) >= 4.5,
            "{preset:?} light fold pill ink contrast must meet WCAG AA 4.5:1"
        );
        assert!(
            kpui::kit::contrast_ratio(pill_style.border_color(), colors.card) >= 3.0,
            "{preset:?} light fold pill border contrast must meet 3.0:1"
        );
    }
    assert!(pill_style.corner_radii().top_left.0 >= 3.0, "{preset:?} rounded pill");
    assert_eq!(pill_style.layout().height(), Sizing::Fixed(Px(16.0)));
    assert_eq!(text_style.foreground(), colors.text_muted, "{preset:?} muted ...");
    assert_eq!(slot_cursor(session, &[pill_key, row1.child(3), row1]), CursorIcon::Pointer, "{preset:?} cursor");
    let has_a11y = session.runtime.kernel().committed_scope_slots(session.scopes.editor).and_then(|slots| {
        let idx = slots.iter().position(|s| s.key == pill_key)?;
        session.runtime.kernel().committed_a11y(session.scopes.editor, idx as u32)
    }).is_some_and(|(role, label)| role == kpui::prelude::SemanticRole::Button && label.starts_with("... ("));
    assert!(has_a11y, "{preset:?} pill must expose descriptive Button a11y");
}

#[test]
fn fold_pill_palette_keeps_all_light_themes_distinct_and_readable() {
    for preset in KodeThemeId::for_polarity(false) {
        let colors = theme_colors_for_preset(preset);
        let (fill, border) = super::highlight_styles::fold_pill_palette_for(colors, false);
        assert_ne!(fill, colors.card, "{preset:?} fill must differ from editor canvas");
        assert!(
            kpui::kit::contrast_ratio(colors.text_muted, fill) >= 4.5,
            "{preset:?} text contrast < 4.5:1"
        );
        assert!(
            kpui::kit::contrast_ratio(border, colors.card) >= 3.0,
            "{preset:?} border contrast < 3.0:1"
        );
    }
    let dark = theme_colors_for_preset(KodeThemeId::KodeDark);
    let (dark_fill, dark_border) = super::highlight_styles::fold_pill_palette_for(dark, true);
    assert_eq!((dark_fill, dark_border), (dark.card_elevated, dark.divider));
}

#[test]
fn collapsed_fold_pill_renders_clickable_ellipsis_badge_in_dark_and_light_and_unfolds() {
    let dir = make_temp_dir("fold-pill");
    let mut session = open_session(&dir);
    let row1 = visual_row_node_key(NodeKey::from_str("kode/editor/surface").child(10), 1, 0);
    {
        let state = session.runtime.state().unwrap_or_else(|error| panic!("{error}"));
        state.0.controller.borrow_mut().set_fold_anchor_collapsed(0, true);
    }
    for (ui_theme, preset) in [
        (crate::workbench_app::theme::UiTheme::Dark, KodeThemeId::KodeDark),
        (crate::workbench_app::theme::UiTheme::Light, KodeThemeId::KodeLight),
    ] {
        session.dispatch_message(WorkbenchMsg::SetTheme(ui_theme)).unwrap_or_else(|e| panic!("{preset:?}: {e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild {preset:?}: {e}"));
        assert_fold_pill_styled(&session, row1, preset);
    }
    // One-click unfold via the pill's ToggleEditorFold route clears the pill immediately.
    let packed = (1_u64 << 32) | 4_u64;
    session.dispatch_message(WorkbenchMsg::W10(crate::workbench_app::messages::chrome_layout::W10Msg::ToggleEditorFold(packed))).unwrap_or_else(|e| panic!("unfold: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild unfold: {e}"));
    let has_pill = session.runtime.kernel().committed_scope_slots(session.scopes.editor).is_some_and(|slots| slots.iter().any(|s| s.key == row1.child(5)));
    assert!(!has_pill, "unfolding via pill click must remove the ... pill");
    let _ = fs::remove_dir_all(&dir);
}
