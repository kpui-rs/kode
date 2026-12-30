// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for live split-pane dock geometry, focus bar, OSC-133 gutter, and IME preedit.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    GridDelta, Osc133Event, Osc133Record, TermCell, TerminalRevision, TerminalSnapshotMeta,
};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, Size, SlotWriter, ValueState,
    WindowId,
};
use kpui::types::{Color, ImeComposition, ScopeId};

use super::split::{MIN_PANE_PX, compute_first_pane_extent_px};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::layout_state::SplitAxis;
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

/// Minimal wrapper seeding an active split terminal with live IME composition on frame 0.
struct SplitParityApp {
    inner: WorkbenchApp,
    ime: ImeComposition,
}

impl Application for SplitParityApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.bottom.open = true;
        state.0.shell.bottom.active = PanelId::Terminal;
        state.0.shell.active_input = ActiveInput::Terminal;
        state.0.ime_composing = true;
        state.0.ime_composition = Some(self.ime.clone());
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

#[test]
fn compute_first_pane_extent_tracks_live_dock_resize_and_clamps_safely() {
    let gap = crate::workbench_app::chrome::tokens::PANEL_GAP.max(4.0);
    // Vertical split scales with live dock width rather than viewport - 96.
    let narrow = compute_first_pane_extent_px(SplitAxis::Vertical, 404.0, 200.0, 2, 0.5);
    let wide = compute_first_pane_extent_px(SplitAxis::Vertical, 1004.0, 200.0, 2, 0.5);
    assert_eq!(narrow, Some((404.0 - gap) * 0.5));
    assert_eq!(wide, Some((1004.0 - gap) * 0.5));

    // Horizontal split scales with live dock height rather than hardcoded 240.0.
    let short = compute_first_pane_extent_px(SplitAxis::Horizontal, 800.0, 204.0, 2, 0.5);
    let tall = compute_first_pane_extent_px(SplitAxis::Horizontal, 800.0, 504.0, 2, 0.5);
    assert_eq!(short, Some((204.0 - gap) * 0.5));
    assert_eq!(tall, Some((504.0 - gap) * 0.5));

    // Ratio clamps to MIN_PANE_PX and rejects tiny/non-finite/multi-pane counts.
    assert_eq!(
        compute_first_pane_extent_px(SplitAxis::Horizontal, 800.0, 304.0, 2, 0.01),
        Some(MIN_PANE_PX)
    );
    assert_eq!(
        compute_first_pane_extent_px(SplitAxis::Vertical, 120.0, 300.0, 2, 0.5),
        None
    );
    assert_eq!(
        compute_first_pane_extent_px(SplitAxis::Vertical, f32::NAN, 300.0, 2, 0.5),
        None
    );
    assert_eq!(
        compute_first_pane_extent_px(SplitAxis::Vertical, 800.0, 300.0, 3, 0.5),
        None
    );
}

/// Seeds two vertical split loopback panes with an OSC-133 command block on the active leaf.
fn seed_split_parity_panes(controller: &Rc<RefCell<KodeWorkbench>>) {
    let mut c = controller.borrow_mut();
    let slot = c.terminal_slot_mut();
    let pane_a = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open A failed: {e}"));
    let pane_b = slot
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split B failed: {e}"));
    assert!(slot.switch_session(pane_a));

    let mut delta_a = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 24, 6).with_cursor(5, 0),
    )
    .with_full_repaint(true);
    let mut cells_a = vec![TermCell::BLANK; 24];
    for (i, ch) in "echo ".chars().enumerate() {
        cells_a[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
    }
    assert!(delta_a.push_dirty_row(0, &cells_a));
    delta_a.push_osc_133(Osc133Record {
        event: Osc133Event::PromptStart,
        screen_row: 0,
        timestamp_ms: 10,
    });
    delta_a.push_osc_133(Osc133Record {
        event: Osc133Event::CommandFinished { exit_code: Some(0) },
        screen_row: 3,
        timestamp_ms: 42,
    });
    assert!(slot.apply_mirror_delta_for_test(pane_a, true, &delta_a));

    let mut delta_b = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 24, 6).with_cursor(5, 0),
    )
    .with_full_repaint(true);
    let mut cells_b = vec![TermCell::BLANK; 24];
    for (i, ch) in "other".chars().enumerate() {
        cells_b[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
    }
    assert!(delta_b.push_dirty_row(0, &cells_b));
    assert!(slot.apply_mirror_delta_for_test(pane_b, false, &delta_b));
}

/// Mounts `SplitParityApp` with `REGION_BOTTOM` bound and renders one frame.
fn build_split_parity_runtime(
    controller: Rc<RefCell<KodeWorkbench>>,
) -> (AppRuntime<SplitParityApp, HeadlessHost>, ScopeId) {
    let ime = ImeComposition::new(
        "ni".to_owned(),
        0..2,
        vec![(0..2, ImeComposition::ATTR_TARGET_NOTCONVERTED)],
    );
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let scopes_cell = Rc::new(Cell::new(None));
    let app = SplitParityApp {
        inner: WorkbenchApp::new(controller, &WorkbenchSettings::new())
            .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(
                Rc::clone(&scopes_cell),
                std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
            ),
        ime,
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let scope = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("scope failed: {e}"));
    runtime
        .bind_region(crate::workbench_app::regions::REGION_BOTTOM, scope)
        .unwrap_or_else(|e| panic!("bind bottom failed: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: scope,
        right: dummy,
        status: dummy,
        overlay: dummy,
    }));
    let palette =
        crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::default());
    runtime.set_palette(palette);
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop failed: {e}"));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    (runtime, scope)
}

#[test]
fn split_pane_emits_focus_bar_osc133_gutter_and_ime_preedit() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-split-parity-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    seed_split_parity_panes(&controller);
    let (runtime, scope) = build_split_parity_runtime(controller);

    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing committed slots"));
    let grid = NodeKey::from_str("kode/terminal/root").child(2);
    let (pane_0, pane_1) = (grid.child(500), grid.child(501));

    let table = runtime.style_table();
    let slot_0_accent = slots
        .iter()
        .find(|s| s.key == pane_0.child(2))
        .unwrap_or_else(|| panic!("missing active pane focus bar"));
    let slot_1_accent = slots
        .iter()
        .find(|s| s.key == pane_1.child(2))
        .unwrap_or_else(|| panic!("missing inactive pane focus bar"));
    assert_ne!(slot_0_accent.style, slot_1_accent.style);
    let palette =
        crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::default());
    let bg_0 = table
        .get(slot_0_accent.style)
        .unwrap_or_else(|e| panic!("style 0: {e}"))
        .paint()
        .background()
        .resolve(&palette)
        .unwrap_or_else(|e| panic!("resolve 0: {e}"));
    let bg_1 = table
        .get(slot_1_accent.style)
        .unwrap_or_else(|e| panic!("style 1: {e}"))
        .paint()
        .background()
        .resolve(&palette)
        .unwrap_or_else(|e| panic!("resolve 1: {e}"));
    assert_ne!(bg_0, Color::TRANSPARENT, "active split focus bar must be visible");
    assert_eq!(bg_1, Color::TRANSPARENT, "inactive split focus bar must be transparent");

    // Leading header accent pill mirrors the top bar for crisp active-pane identification.
    let pill_0 = slots
        .iter()
        .find(|s| s.key == pane_0.child(1).child(2))
        .unwrap_or_else(|| panic!("missing active pane header indicator"));
    let pill_1 = slots
        .iter()
        .find(|s| s.key == pane_1.child(1).child(2))
        .unwrap_or_else(|| panic!("missing inactive pane header indicator"));
    assert_eq!(pill_0.style, slot_0_accent.style);
    assert_eq!(pill_1.style, slot_1_accent.style);

    // Active split leaf emits OSC-133 command-block gutter; inactive leaf has none.
    assert!(slots.iter().any(|s| s.key == pane_0.child(100).child(10)));
    assert!(!slots.iter().any(|s| s.key == pane_1.child(100).child(10)));

    // Active split leaf splices live IME preedit; inactive leaf stays clean.
    let txt_0 = slots
        .iter()
        .find(|s| s.key == pane_0.child(100).child(2))
        .and_then(|s| runtime.kernel().committed_text(scope, s))
        .unwrap_or("");
    let txt_1 = slots
        .iter()
        .find(|s| s.key == pane_1.child(100).child(2))
        .and_then(|s| runtime.kernel().committed_text(scope, s))
        .unwrap_or("");
    assert!(txt_0.contains("ni"), "expected IME preedit in active split row, got {txt_0:?}");
    assert!(!txt_1.contains("ni"), "inactive split row leaked IME preedit: {txt_1:?}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Seeds two vertical split panes with 20 scrolled match lines in pane A and runs find.
fn seed_split_find_panes(controller: &Rc<RefCell<KodeWorkbench>>) -> (usize, usize) {
    let mut c = controller.borrow_mut();
    let slot = c.terminal_slot_mut();
    let pane_a = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open A failed: {e}"));
    let pane_b = slot
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split B failed: {e}"));
    assert!(slot.switch_session(pane_a));

    let mut prev = TerminalRevision::INITIAL;
    for step in 0..=14_u32 {
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut d = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 24, 6).with_scrollback_lines(step),
        )
        .with_full_repaint(true);
        for r in 0..6_u16 {
            let mut cells = vec![TermCell::BLANK; 24];
            let text = format!("W26MATCH_{:02}", step as usize + usize::from(r));
            for (i, ch) in text.chars().enumerate() {
                cells[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
            }
            assert!(d.push_dirty_row(r, &cells));
        }
        assert!(slot.apply_mirror_delta_for_test(pane_a, true, &d));
        prev = next;
    }
    let mut db = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 24, 6),
    )
    .with_full_repaint(true);
    let mut cb = vec![TermCell::BLANK; 24];
    for (i, ch) in "W26MATCH_B".chars().enumerate() {
        cb[i] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
    }
    assert!(db.push_dirty_row(0, &cb));
    assert!(slot.apply_mirror_delta_for_test(pane_b, false, &db));

    slot.open_find_with_query("W26MATCH_".to_string());
    let active_match = slot
        .find_next_match()
        .unwrap_or_else(|| panic!("expected second match"));
    let view = slot.screen_view(6);
    let active_row = active_match.abs_row as usize;
    assert!(active_row >= view.first_abs_row && active_row < view.first_abs_row + 6);
    (view.first_abs_row, active_row)
}

#[test]
fn split_pane_find_scrolls_and_emits_theme_active_and_inactive_highlights() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-split-find-hl-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    let (first_abs_row, active_row) = seed_split_find_panes(&controller);

    let (runtime, scope) = build_split_parity_runtime(controller);
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing committed slots"));
    let pane_0 = NodeKey::from_str("kode/terminal/root").child(2).child(500);
    let active_local_row = active_row - first_abs_row;
    let inactive_local_row = usize::from(active_local_row == 0);
    let active_text_idx = slots
        .iter()
        .position(|s| s.key == pane_0.child(100 + active_local_row as u64).child(2))
        .unwrap_or_else(|| panic!("missing active match text slot"));
    let inactive_text_idx = slots
        .iter()
        .position(|s| s.key == pane_0.child(100 + inactive_local_row as u64).child(2))
        .unwrap_or_else(|| panic!("missing inactive match text slot"));

    let active_hls = runtime
        .kernel()
        .committed_text_highlights(scope, active_text_idx as u32)
        .unwrap_or(&[]);
    let inactive_hls = runtime
        .kernel()
        .committed_text_highlights(scope, inactive_text_idx as u32)
        .unwrap_or(&[]);
    assert_eq!(active_hls.len(), 1, "active match row must emit highlight");
    assert_eq!(inactive_hls.len(), 1, "inactive match row must emit highlight");
    assert_eq!((active_hls[0].start_byte(), active_hls[0].end_byte()), (0, 9));
    assert_ne!(active_hls[0].style(), inactive_hls[0].style());

    let table = runtime.style_table();
    let palette =
        crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::default());
    let resolve_bg = |style| {
        table
            .get(style)
            .unwrap_or_else(|e| panic!("style resolve failed: {e}"))
            .paint()
            .background()
            .resolve(&palette)
            .unwrap_or_else(|e| panic!("bg resolve failed: {e}"))
    };
    let [ar, _ag, ab, aa] = resolve_bg(active_hls[0].style()).to_rgba8_premul();
    let [ir, _ig, ib, ia] = resolve_bg(inactive_hls[0].style()).to_rgba8_premul();
    assert!(aa > ia);
    assert!(ar > ab, "active find highlight must be warm amber/gold");
    assert!(ir > ib, "inactive find highlight must be warm amber tint");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hovered_link_emits_underline_only_for_target_span_and_clears() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-hover-ul-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(dir.join("src"));
    std::fs::write(dir.join("src/lib.rs"), "fn a() {}\nfn b() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));

    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    let line = "--> src/lib.rs:2:1";
    let term_id = {
        let mut c = controller.borrow_mut();
        let slot = c.terminal_slot_mut();
        let id = slot
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open failed: {e}"));
        let mut delta = GridDelta::new(
            TerminalRevision::INITIAL,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 4)
                .with_cursor(0, 1),
        )
        .with_full_repaint(true);
        let cells: Vec<TermCell> = line
            .chars()
            .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
            .collect();
        assert!(delta.push_dirty_row(0, &cells));
        assert!(slot.apply_mirror_delta_for_test(id, true, &delta));
        id
    };

    // Without Ctrl+Hover, zero link underlines are emitted.
    let (mut runtime, scope) = build_split_parity_runtime(Rc::clone(&controller));
    let row_key = NodeKey::from_str("kode/terminal/root")
        .child(2)
        .child(100)
        .child(2);
    let idx_before = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_default()
        .iter()
        .position(|s| s.key == row_key)
        .unwrap_or_else(|| panic!("missing row slot"));
    assert!(
        runtime
            .kernel()
            .committed_text_highlights(scope, idx_before as u32)
            .unwrap_or(&[])
            .is_empty()
    );

    // With hovered_link active, exact link span emits an Underline highlight.
    let hover = controller
        .borrow()
        .terminal_slot()
        .detect_hover_link_at_session(term_id, 0, 6, 4)
        .unwrap_or_else(|| panic!("expected hover link"));
    assert!(controller.borrow_mut().terminal_slot_mut().set_hovered_link(Some(hover)));
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop failed: {e}"));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let idx_after = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_default()
        .iter()
        .position(|s| s.key == row_key)
        .unwrap_or_else(|| panic!("missing row slot"));
    let hls = runtime
        .kernel()
        .committed_text_highlights(scope, idx_after as u32)
        .unwrap_or(&[]);
    assert_eq!(hls.len(), 1);
    assert_eq!(
        hls[0].kind(),
        kpui::prelude::TextHighlightKind::Underline
    );
    assert_eq!((hls[0].start_byte(), hls[0].end_byte()), (4, line.len() as u32));

    let _ = std::fs::remove_dir_all(&dir);
}
