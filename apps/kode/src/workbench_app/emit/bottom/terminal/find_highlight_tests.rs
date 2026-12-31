// @author kongweiguang
#![deny(unsafe_code)]

//! Render, contrast, layering, and scroll-to-match tests for terminal `Ctrl+F` highlights.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, Color, HeadlessHost, NodeKey, Px, Size, SlotWriter, StyleId,
    TextHighlightKind, ValueState, WindowId,
};
use kpui::types::ScopeId;

use super::projection::{RowOverlays, project_row_decorations_with_overlays};
use crate::theme::KodeThemeId;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{REGION_BOTTOM, RegionEmitCounters, RegionScopes};
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::find::TerminalFindMatch;
use crate::workbench_app::terminal::palette::MIN_FIND_ACTIVE_CONTRAST_RATIO;
use crate::workbench_app::terminal::truecolor::wcag_contrast_ratio;
use crate::workbench_app::terminal::{AnsiPalette, AnsiStyleRun, TermPos, TerminalSelection, TerminalSlot};
use crate::workbench_app::theme::{UiTheme, theme_colors_for_preset};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

const MOD_SHIFT: u16 = 1;
const VK_ESCAPE: u32 = 0x1B;
const VK_F3: u32 = 0x72;

struct TermFindHlApp {
    inner: WorkbenchApp,
    theme: KodeThemeId,
}

impl Application for TermFindHlApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.bottom.open = true;
        state.0.shell.bottom.active = PanelId::Terminal;
        state.0.shell.active_input = ActiveInput::Terminal;
        state.0.shell.theme = if self.theme.is_dark() {
            UiTheme::Dark
        } else {
            UiTheme::Light
        };
        state.0.shell.settings.v5.selected_theme_id = self.theme.id().to_owned();
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

fn mount_themed_terminal(
    label: &str,
    theme: KodeThemeId,
    total_rows: usize,
    screen_rows: u16,
) -> (
    AppRuntime<TermFindHlApp, HeadlessHost>,
    Rc<RefCell<KodeWorkbench>>,
    ScopeId,
    std::path::PathBuf,
) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w53-tfind-{label}-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init: {e}")),
    ));
    let id = controller
        .borrow_mut()
        .terminal_slot_mut()
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open loopback: {e}"));
    seed_match_rows(&controller, id, total_rows, screen_rows);

    let settings = WorkbenchSettings::new();
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let scopes_cell = Rc::new(Cell::new(None));
    let app = TermFindHlApp {
        inner: WorkbenchApp::new(Rc::clone(&controller), &settings)
            .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default())),
        theme,
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
    let bottom = runtime.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    runtime
        .bind_region(REGION_BOTTOM, bottom)
        .unwrap_or_else(|e| panic!("bind bottom: {e}"));
    let invalid = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: invalid,
        topbar: invalid,
        left: invalid,
        editor: invalid,
        bottom,
        right: invalid,
        status: invalid,
        overlay: invalid,
    }));
    runtime.set_palette(crate::workbench_app::theme::palette_for_preset(theme));
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    (runtime, controller, bottom, dir)
}

fn seed_match_rows(
    controller: &Rc<RefCell<KodeWorkbench>>,
    id: kode_terminal::TerminalSessionId,
    total_rows: usize,
    screen_rows: u16,
) {
    let mut c = controller.borrow_mut();
    let slot = c.terminal_slot_mut();
    let mut prev = TerminalRevision::INITIAL;
    let steps = total_rows.saturating_sub(usize::from(screen_rows));
    for step in 0..=steps {
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut delta = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 36, screen_rows).with_scrollback_lines(step as u32),
        )
        .with_full_repaint(true);
        for r in 0..screen_rows {
            let mut cells = vec![TermCell::BLANK; 36];
            let abs = step + usize::from(r);
            let text = if abs % 2 == 0 {
                format!("row {abs:02} needle once needle")
            } else {
                format!("row {abs:02} clean output")
            };
            for (i, ch) in text.chars().enumerate() {
                cells[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
            }
            assert!(delta.push_dirty_row(r, &cells));
        }
        assert!(slot.apply_mirror_delta_for_test(id, true, &delta));
        prev = next;
    }
}

fn rebuild(runtime: &mut AppRuntime<TermFindHlApp, HeadlessHost>) {
    runtime.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
}

fn row_highlights(
    runtime: &AppRuntime<TermFindHlApp, HeadlessHost>,
    scope: ScopeId,
    local_row: usize,
) -> (usize, Vec<kpui::prelude::TextHighlight>) {
    let key = NodeKey::from_str("kode/terminal/root")
        .child(2)
        .child(100 + local_row as u64)
        .child(2);
    let slots = runtime.kernel().committed_scope_slots(scope).unwrap_or_default();
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing terminal row {local_row}"));
    let hls = runtime
        .kernel()
        .committed_text_highlights(scope, idx as u32)
        .unwrap_or(&[])
        .to_vec();
    (idx, hls)
}

fn counter_text(runtime: &AppRuntime<TermFindHlApp, HeadlessHost>, scope: ScopeId) -> String {
    let key = NodeKey::from_str("kode/terminal/root").child(4).child(8);
    let slots = runtime.kernel().committed_scope_slots(scope).unwrap_or_default();
    let slot = slots
        .iter()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing terminal find counter slot"));
    runtime.kernel().committed_text(scope, slot).unwrap_or("").to_owned()
}

fn composite_over(fg: Color, bg: Color) -> u32 {
    let [fpr, fpg, fpb, fa] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let inv = 255_u16.saturating_sub(u16::from(fa));
    let r = (u16::from(fpr) + (u16::from(br) * inv + 127) / 255).min(255) as u32;
    let g = (u16::from(fpg) + (u16::from(bg_c) * inv + 127) / 255).min(255) as u32;
    let b = (u16::from(fpb) + (u16::from(bb) * inv + 127) / 255).min(255) as u32;
    (r << 24) | (g << 16) | (b << 8) | 0xFF
}

fn opaque_rgba(color: Color) -> u32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF
}

fn key_evt(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

#[test]
fn terminal_find_renders_distinct_active_and_passive_highlights_wcag_aa_dark_and_light() {
    for theme in [KodeThemeId::KodeDark, KodeThemeId::KodeLight] {
        let label = if theme == KodeThemeId::KodeDark { "dark" } else { "light" };
        let (mut runtime, controller, bottom, dir) = mount_themed_terminal(label, theme, 20, 6);

        // With find closed, zero highlights are emitted across all visible rows.
        for r in 0..6 {
            assert!(row_highlights(&runtime, bottom, r).1.is_empty());
        }

        // Open find with empty query -> still zero highlights.
        controller.borrow_mut().terminal_slot_mut().open_find_with_query(String::new());
        rebuild(&mut runtime);
        for r in 0..6 {
            assert!(row_highlights(&runtime, bottom, r).1.is_empty());
        }

        // Search "needle" across 10 matching rows (2 hits per row => 20 total).
        controller.borrow_mut().terminal_slot_mut().open_find_with_query("needle".to_string());
        rebuild(&mut runtime);
        assert_eq!(counter_text(&runtime, bottom), "1 / 20");

        let view = controller.borrow().terminal_slot().screen_view(6);
        let active_local = 0_usize.saturating_sub(view.first_abs_row);
        let (active_slot_idx, active_hls) = row_highlights(&runtime, bottom, active_local);
        assert_eq!(active_hls.len(), 2, "{label}: expected passive + active highlight on row 0");
        assert_eq!(active_hls[0].kind(), TextHighlightKind::Background);
        assert_eq!(active_hls[1].kind(), TextHighlightKind::Background);
        // Passive sits at lower order (second hit on row 0); active sits on top (first hit).
        assert_eq!((active_hls[0].start_byte(), active_hls[0].end_byte()), (19, 25));
        assert_eq!((active_hls[1].start_byte(), active_hls[1].end_byte()), (7, 13));
        assert_ne!(active_hls[0].style(), active_hls[1].style());

        let palette = crate::workbench_app::theme::palette_for_preset(theme);
        let table = runtime.style_table();
        let resolve_bg = |style| {
            table
                .get(style)
                .unwrap_or_else(|e| panic!("style lookup: {e}"))
                .paint()
                .background()
                .resolve(&palette)
                .unwrap_or_else(|e| panic!("bg resolve: {e}"))
        };
        let passive_bg = resolve_bg(active_hls[0].style());
        let active_bg = resolve_bg(active_hls[1].style());
        assert!(active_bg.alpha() > passive_bg.alpha(), "{label}: active fill must pop over passive");

        let card = theme_colors_for_preset(theme).card;
        let active_comp = composite_over(active_bg, card);
        let passive_comp = composite_over(passive_bg, card);
        let active_slots = runtime
            .kernel()
            .committed_scope_slots(bottom)
            .unwrap_or_default();
        let active_fg_span = runtime
            .kernel()
            .committed_text_spans(bottom, &active_slots[active_slot_idx])
            .unwrap_or(&[])
            .iter()
            .find(|sp| (sp.start_byte(), sp.end_byte()) == (7, 13))
            .unwrap_or_else(|| panic!("{label}: missing high-contrast active match fg span"));
        let active_fg = table
            .get(active_fg_span.style())
            .unwrap_or_else(|e| panic!("fg style lookup: {e}"))
            .paint()
            .foreground()
            .resolve(&palette)
            .unwrap_or_else(|e| panic!("fg resolve: {e}"));
        let ratio = wcag_contrast_ratio(opaque_rgba(active_fg), active_comp);
        assert!(
            ratio >= MIN_FIND_ACTIVE_CONTRAST_RATIO,
            "{label}: active contrast {ratio:.2} < 4.5"
        );
        assert_ne!(active_comp, passive_comp);

        // Press Esc to close find and verify all match highlights clear immediately.
        let mut state = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
        let gen_before_esc = controller.borrow().terminal_slot().delta_gen();
        assert!(handle_platform_input(&mut state, &key_evt(VK_ESCAPE, 0)));
        assert!(!controller.borrow().terminal_slot().is_find_open());
        assert!(controller.borrow().terminal_slot().delta_gen() > gen_before_esc);
        rebuild(&mut runtime);
        for r in 0..6 {
            assert!(row_highlights(&runtime, bottom, r).1.is_empty(), "{label}: stale highlight on row {r}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn f3_and_shift_f3_scroll_offscreen_matches_and_update_counter_live() {
    let (mut runtime, controller, bottom, dir) =
        mount_themed_terminal("f3-scroll", KodeThemeId::KodeDark, 30, 6);
    let mut state = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();

    controller.borrow_mut().terminal_slot_mut().open_find_with_query("needle".to_string());
    rebuild(&mut runtime);
    assert_eq!(counter_text(&runtime, bottom), "1 / 30");
    let v0 = controller.borrow().terminal_slot().screen_view(6);
    assert_eq!(v0.first_abs_row, 0, "match 1 (row 0) must scroll into top of viewport");
    assert!(v0.scroll_offset > 0);

    // Step backward (Shift+F3) to wrap directly to match 30 on bottom row 28.
    let gen_before_prev = controller.borrow().terminal_slot().delta_gen();
    assert!(handle_platform_input(&mut state, &key_evt(VK_F3, MOD_SHIFT)));
    assert!(controller.borrow().terminal_slot().delta_gen() > gen_before_prev);
    rebuild(&mut runtime);
    assert_eq!(counter_text(&runtime, bottom), "30 / 30");
    let v_last = controller.borrow().terminal_slot().screen_view(6);
    assert!(
        28 >= v_last.first_abs_row && 28 < v_last.first_abs_row + v_last.lines.len(),
        "wrapped match row 28 must lie inside [{}..{})",
        v_last.first_abs_row,
        v_last.first_abs_row + v_last.lines.len()
    );
    assert_eq!(v_last.scroll_offset, 0);

    // Step forward (F3) to wrap back to row 0 and confirm highlight + counter follow.
    let gen_before_next = controller.borrow().terminal_slot().delta_gen();
    assert!(handle_platform_input(&mut state, &key_evt(VK_F3, 0)));
    assert!(controller.borrow().terminal_slot().delta_gen() > gen_before_next);
    rebuild(&mut runtime);
    assert_eq!(counter_text(&runtime, bottom), "1 / 30");
    assert_eq!(controller.borrow().terminal_slot().screen_view(6).first_abs_row, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scroll_to_find_match_respects_shorter_dock_desired_rows() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open loopback: {e}"));
    // PTY mirror is 24 rows tall with 36 total lines (12 scrollback), while docked UI shows 10.
    let mut prev = TerminalRevision::INITIAL;
    for step in 0..=12_u32 {
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut delta = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 24, 24).with_scrollback_lines(step),
        )
        .with_full_repaint(true);
        for r in 0..24_u16 {
            let abs = step as usize + usize::from(r);
            let text = if abs == 6 || abs == 30 {
                format!("TARGET_{abs:02}")
            } else {
                format!("filler_{abs:02}")
            };
            let mut cells = vec![TermCell::BLANK; 24];
            for (i, ch) in text.chars().enumerate() {
                cells[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
            }
            assert!(delta.push_dirty_row(r, &cells));
        }
        assert!(slot.apply_mirror_delta_for_test(id, true, &delta));
        prev = next;
    }
    slot.resize_active(24, 10);
    assert!(slot.scroll_active(-10, 10));
    let before_view = slot.screen_view(10);
    // Window currently shows [16..26); row 6 is off-screen above top edge.
    assert_eq!(before_view.first_abs_row, 16);

    let gen_before = slot.delta_gen();
    slot.open_find_with_query("TARGET_".to_string());
    assert!(slot.delta_gen() > gen_before);
    let after_view = slot.screen_view(10);
    assert!(
        6 >= after_view.first_abs_row && 6 < after_view.first_abs_row + 8,
        "row 6 must scroll inside visible docked window [{}..{})",
        after_view.first_abs_row,
        after_view.first_abs_row + 8
    );
}

#[test]
fn active_find_fg_splits_ansi_preserves_cursor_and_layers_with_selection() {
    let mut fg = [StyleId(0); 33];
    for (i, s) in fg.iter_mut().enumerate() {
        *s = StyleId(100 + i as u32);
    }
    let mut bg = [StyleId(0); 16];
    for (i, s) in bg.iter_mut().enumerate() {
        *s = StyleId(200 + i as u32);
    }
    let palette = AnsiPalette { fg, bg, find_styles: None };
    let runs = [AnsiStyleRun {
        start_byte: 0,
        end_byte: 12,
        fg_idx: 4,
        bg_idx: 1,
        fg_rgba: 0x2472_C8FF,
        bg_rgba: 0x5A23_26FF,
        hyperlink_tag: 0,
        flags: 0,
    }];
    let mut sel = TerminalSelection::new();
    let _ = sel.begin_drag(TermPos::new(2, 0));
    let _ = sel.end_drag(TermPos::new(2, 10));
    let matches = [
        (TerminalFindMatch { abs_row: 2, start_byte: 2, end_byte: 6 }, true),
        (TerminalFindMatch { abs_row: 2, start_byte: 7, end_byte: 11 }, false),
    ];
    let (spans, hls) = project_row_decorations_with_overlays(
        "aaHITbbhitcc",
        &runs,
        2,
        Some(((4, 5), StyleId(999))),
        Some(&palette),
        Some(&sel),
        RowOverlays {
            find_matches: &matches,
            link_ranges: &[],
            find_active_bg: Some(StyleId(777)),
            find_active_fg: Some(StyleId(888)),
            find_match_bg: Some(StyleId(776)),
        },
    );
    // Foreground precedence: ANSI [0..2), active fg [2..4), cursor [4..5), active fg [5..6), ANSI [6..12).
    assert_eq!(spans.len(), 5);
    assert_eq!((spans[0].start_byte(), spans[0].end_byte(), spans[0].style()), (0, 2, StyleId(104)));
    assert_eq!((spans[1].start_byte(), spans[1].end_byte(), spans[1].style()), (2, 4, StyleId(888)));
    assert_eq!((spans[2].start_byte(), spans[2].end_byte(), spans[2].style()), (4, 5, StyleId(999)));
    assert_eq!((spans[3].start_byte(), spans[3].end_byte(), spans[3].style()), (5, 6, StyleId(888)));
    assert_eq!((spans[4].start_byte(), spans[4].end_byte(), spans[4].style()), (6, 12, StyleId(104)));
    // Background order: ANSI bg -> selection -> passive find match -> active find match (topmost).
    assert_eq!(hls.len(), 4);
    assert_eq!(hls[0].style(), StyleId(201));
    assert_eq!(hls[1].style(), StyleId(204));
    assert_eq!(hls[2].style(), StyleId(776));
    assert_eq!(hls[3].style(), StyleId(777));

    // Empty find_matches performs zero find work.
    let (plain_spans, plain_hls) = project_row_decorations_with_overlays(
        "aaHITbbhitcc",
        &runs,
        2,
        None,
        Some(&palette),
        None,
        RowOverlays {
            find_matches: &[],
            link_ranges: &[],
            find_active_bg: Some(StyleId(777)),
            find_active_fg: Some(StyleId(888)),
            find_match_bg: Some(StyleId(776)),
        },
    );
    assert_eq!((plain_spans.len(), plain_hls.len()), (1, 1));
    assert_eq!(plain_spans[0].style(), StyleId(104));
    assert_eq!(plain_hls[0].style(), StyleId(201));
}
