// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for the polished terminal find bar and floating shell profile popover.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, Size, SlotWriter, ValueState,
    WindowId,
};
use kpui::runtime::{CommittedFrameInput, DerivedFrameSnapshot, FramePipeline};
use kpui::types::{Color, ScaleFactor, ScopeId};

use crate::theme::KodeThemeId;
use crate::workbench_app::emit::bottom::terminal::chrome::format_find_counter;
use crate::workbench_app::emit::overlays::terminal_profile_popover::POPOVER_WIDTH_PX;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::terminal_g1::RAW_TOGGLE_PROFILE_MENU;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    REGION_BOTTOM, REGION_OVERLAY, RegionEmitCounters, RegionScopes,
};
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::{
    TerminalSlot, available_shell_profiles, build_shell_profiles, command_matches_profile,
};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_LEFT: u32 = 0x25;
const VK_F: u32 = 0x46;
const VK_F3: u32 = 0x72;

struct TermPolishApp {
    inner: WorkbenchApp,
}

impl Application for TermPolishApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.bottom.open = true;
        state.0.shell.bottom.active = PanelId::Terminal;
        state.0.shell.active_input = ActiveInput::Terminal;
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

fn mount_app(
    label: &str,
    theme: KodeThemeId,
) -> (
    AppRuntime<TermPolishApp, HeadlessHost>,
    Rc<RefCell<KodeWorkbench>>,
    ScopeId,
    ScopeId,
    std::path::PathBuf,
) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w41-{label}-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}")),
    ));
    let id = controller
        .borrow_mut()
        .terminal_slot_mut()
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open loopback failed: {e}"));
    seed_rows(&controller, id, 24, 6);

    let viewport = Size::new(Px(1280.0), Px(820.0));
    let scopes_cell = Rc::new(Cell::new(None));
    let app = TermPolishApp {
        inner: WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
            .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(Rc::clone(&scopes_cell), Arc::new(RegionEmitCounters::default())),
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let bottom = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("bottom scope failed: {e}"));
    let overlay = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("overlay scope failed: {e}"));
    runtime
        .bind_region(REGION_BOTTOM, bottom)
        .unwrap_or_else(|e| panic!("bind bottom failed: {e}"));
    runtime
        .bind_region(REGION_OVERLAY, overlay)
        .unwrap_or_else(|e| panic!("bind overlay failed: {e}"));
    let invalid = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: invalid,
        topbar: invalid,
        left: invalid,
        editor: invalid,
        bottom,
        right: invalid,
        status: invalid,
        overlay,
    }));
    runtime.set_palette(crate::workbench_app::theme::palette_for_preset(theme));
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop failed: {e}"));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    (runtime, controller, bottom, overlay, dir)
}

fn seed_rows(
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
            TerminalSnapshotMeta::new(next, 32, screen_rows).with_scrollback_lines(step as u32),
        )
        .with_full_repaint(true);
        for r in 0..screen_rows {
            let mut cells = vec![TermCell::BLANK; 32];
            let abs = step + usize::from(r);
            let text = if abs % 4 == 0 {
                format!("Alpha_{abs:02} alpha")
            } else {
                format!("plain line {abs:02}")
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

fn snapshot_scope(
    runtime: &AppRuntime<TermPolishApp, HeadlessHost>,
    scope: ScopeId,
    theme: KodeThemeId,
) -> DerivedFrameSnapshot {
    let palette = crate::workbench_app::theme::palette_for_preset(theme);
    let scopes = [scope];
    let input = CommittedFrameInput::new(
        runtime.kernel(),
        &scopes,
        runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = FramePipeline::default();
    pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"))
}

fn bounds_for(
    runtime: &AppRuntime<TermPolishApp, HeadlessHost>,
    snapshot: &DerivedFrameSnapshot,
    scope: ScopeId,
    key: NodeKey,
) -> [f32; 4] {
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing slots for scope"));
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing node key {key:?}"));
    let node_id = runtime
        .kernel()
        .committed_scope_node_id(scope, idx)
        .unwrap_or_else(|| panic!("missing node id for {key:?}"));
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| {
            [
                rect.origin.x.0 as f32,
                rect.origin.y.0 as f32,
                rect.size.width.0 as f32,
                rect.size.height.0 as f32,
            ]
        })
        .unwrap_or_else(|| panic!("missing snapped bounds for node {key:?}"))
}

fn assert_inside(inner: [f32; 4], outer: [f32; 4], label: &str) {
    let eps = 1.5_f32;
    assert!(
        inner[0] >= outer[0] - eps
            && inner[1] >= outer[1] - eps
            && inner[0] + inner[2] <= outer[0] + outer[2] + eps
            && inner[1] + inner[3] <= outer[1] + outer[3] + eps,
        "{label} ({inner:?}) overflows outer ({outer:?})"
    );
}

fn key_evt(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

fn rebuild_frame(runtime: &mut AppRuntime<TermPolishApp, HeadlessHost>) {
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));
}

#[test]
fn find_bar_renders_docked_controls_and_soft_red_error_states() {
    let (mut runtime, controller, bottom, _overlay, dir) =
        mount_app("find-ui", KodeThemeId::default());
    let mut state = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();

    let gen0 = controller.borrow().terminal_slot().delta_gen();
    assert!(handle_platform_input(&mut state, &key_evt(VK_F, MOD_CONTROL)));
    assert!(controller.borrow().terminal_slot().is_find_open());
    assert!(controller.borrow().terminal_slot().delta_gen() > gen0);
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "alpha".to_string(),
            from_ime: false,
        },
    ));
    rebuild_frame(&mut runtime);

    let bar = NodeKey::from_str("kode/terminal/root").child(4);
    let slots = runtime
        .kernel()
        .committed_scope_slots(bottom)
        .unwrap_or_else(|| panic!("missing bottom slots"));
    for child in [10_u64, 1, 6, 7, 8, 3, 4, 5] {
        assert!(slots.iter().any(|s| s.key == bar.child(child)), "missing find bar child {child}");
    }
    let counter_slot = slots
        .iter()
        .find(|s| s.key == bar.child(8))
        .unwrap_or_else(|| panic!("missing counter slot"));
    let counter_text = runtime.kernel().committed_text(bottom, counter_slot).unwrap_or("");
    assert!(counter_text.contains(" / "), "expected spaced X / Y counter, got {counter_text:?}");

    // Toggle Cc (case-sensitive) and .* (invalid regex error counter).
    controller.borrow_mut().terminal_slot_mut().toggle_find_case_sensitive();
    assert!(controller.borrow().terminal_slot().screen_view(6).find_case_sensitive);
    controller.borrow_mut().terminal_slot_mut().open_find_with_query("[unclosed".to_string());
    controller.borrow_mut().terminal_slot_mut().toggle_find_regex();
    let err_view = controller.borrow().terminal_slot().screen_view(6);
    assert_eq!(format_find_counter(&err_view).map(|(_, e)| e), Some(true));

    // Non-matching query displays soft-red No results label.
    controller.borrow_mut().terminal_slot_mut().toggle_find_regex();
    controller
        .borrow_mut()
        .terminal_slot_mut()
        .open_find_with_query("zzz_no_match_zzz".to_string());
    rebuild_frame(&mut runtime);
    let no_res_view = controller.borrow().terminal_slot().screen_view(6);
    assert_eq!(
        format_find_counter(&no_res_view),
        Some((crate::workbench_app::input::find_no_results_label(), true))
    );
    let palette = crate::workbench_app::theme::palette_for_preset(KodeThemeId::default());
    let no_res_slot = runtime
        .kernel()
        .committed_scope_slots(bottom)
        .unwrap_or_default()
        .iter()
        .find(|s| s.key == bar.child(8))
        .unwrap_or_else(|| panic!("missing no-results counter slot"));
    let [r, _g, b, _a] = runtime
        .style_table()
        .get(no_res_slot.style)
        .unwrap_or_else(|e| panic!("style lookup: {e}"))
        .paint()
        .foreground()
        .resolve(&palette)
        .unwrap_or(Color::TRANSPARENT)
        .to_rgba8_premul();
    assert!(r > b, "No results counter must render in soft red error ink");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn find_bar_keyboard_navigation_caret_and_escape_restore_pty_focus() {
    let (runtime, controller, _bottom, _overlay, dir) =
        mount_app("find-keys", KodeThemeId::default());
    let mut state = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();

    assert!(handle_platform_input(&mut state, &key_evt(VK_F, MOD_CONTROL)));
    controller.borrow_mut().terminal_slot_mut().open_find_with_query("alpha".to_string());

    // Repeated Ctrl+F with no selection preserves existing query.
    assert!(handle_platform_input(&mut state, &key_evt(VK_F, MOD_CONTROL)));
    assert_eq!(controller.borrow().terminal_slot().screen_view(6).find_query, "alpha");

    // Cursor Left bumps delta_gen so caret redraws deterministically.
    let gen_caret = controller.borrow().terminal_slot().delta_gen();
    assert!(handle_platform_input(&mut state, &key_evt(VK_LEFT, 0)));
    assert!(controller.borrow().terminal_slot().delta_gen() > gen_caret);

    // Enter / F3 step forward; Shift+Enter / Shift+F3 step backward and auto-scroll.
    let idx0 = controller.borrow().terminal_slot().screen_view(6).find_match_label;
    assert!(handle_platform_input(&mut state, &key_evt(VK_F3, 0)));
    assert_ne!(controller.borrow().terminal_slot().screen_view(6).find_match_label, idx0);
    assert!(handle_platform_input(&mut state, &key_evt(VK_RETURN, MOD_SHIFT)));
    assert_eq!(controller.borrow().terminal_slot().screen_view(6).find_match_label, idx0);
    assert!(handle_platform_input(&mut state, &key_evt(VK_F3, MOD_SHIFT)));
    let wrapped = controller.borrow().terminal_slot().screen_view(6);
    assert!(wrapped.find_matches.iter().any(|&(_, is_active)| is_active));

    // Escape closes find bar, clears regex error, bumps delta_gen, and restores PTY focus.
    controller.borrow_mut().terminal_slot_mut().toggle_find_regex();
    let gen_close = controller.borrow().terminal_slot().delta_gen();
    assert!(handle_platform_input(&mut state, &key_evt(VK_ESCAPE, 0)));
    assert!(!controller.borrow().terminal_slot().is_find_open());
    assert!(controller.borrow().terminal_slot().delta_gen() > gen_close);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);
    assert!(controller.borrow().terminal_slot().screen_view(6).find_regex_error.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_profile_formatting_matching_and_cache_work_reliably() {
    let profiles = build_shell_profiles(vec![
        ("PowerShell 7".to_string(), r"C:\Program Files\PowerShell\7\pwsh.exe".to_string()),
        ("Windows PowerShell".to_string(), r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_string()),
        ("Command Prompt".to_string(), r"C:\Windows\System32\cmd.exe".to_string()),
        ("Git Bash".to_string(), r"C:\Program Files\Git\bin\bash.exe".to_string()),
    ]);
    assert_eq!(profiles[0].label, "PowerShell 7 (pwsh)");
    assert_eq!(profiles[1].label, "Windows PowerShell");
    assert_eq!(profiles[2].label, "Command Prompt (cmd)");
    assert_eq!(profiles[3].label, "Git Bash");
    assert!(command_matches_profile("pwsh.exe", &profiles[0].command));
    assert!(command_matches_profile("CMD.EXE /d /q", &profiles[2].command));
    assert!(!command_matches_profile("pwsh.exe", &profiles[2].command));

    let first = available_shell_profiles();
    let second = available_shell_profiles();
    assert!(!first.is_empty());
    assert_eq!(first, second);
}

#[test]
fn shell_profile_popover_contains_icons_checkmark_and_fits_dark_and_light_themes() {
    let themes = [KodeThemeId::KodeDark, KodeThemeId::KodeLight];
    for theme in themes {
        let (mut runtime, controller, _bottom, overlay, dir) =
            mount_app("profile-bounds", theme);
        let gen0 = controller.borrow().terminal_slot().delta_gen();
        runtime
            .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_PROFILE_MENU))
            .unwrap_or_else(|e| panic!("toggle profile menu failed: {e}"));
        assert!(controller.borrow().terminal_slot().delta_gen() > gen0);
        runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

        let snap = snapshot_scope(&runtime, overlay, theme);
        let card = NodeKey::from_str("kode/overlay/terminal_profile_popover/card");
        let card_bounds = bounds_for(&runtime, &snap, overlay, card);
        assert_inside(card_bounds, [0.0, 0.0, 1280.0, 820.0], "popover card");
        assert!(
            (card_bounds[2] - POPOVER_WIDTH_PX).abs() < 1.5,
            "expected popover width ~{POPOVER_WIDTH_PX}, got {}",
            card_bounds[2]
        );

        let view = controller.borrow().terminal_slot().screen_view(0);
        let active_idx = view.active_profile_idx.unwrap_or(0);
        let overlay_slots = runtime
            .kernel()
            .committed_scope_slots(overlay)
            .unwrap_or_else(|| panic!("missing overlay slots"));
        for idx in 0..view.available_profiles.len() {
            let row = card.child(10 + idx as u64);
            let row_bounds = bounds_for(&runtime, &snap, overlay, row);
            assert_inside(row_bounds, card_bounds, "profile row");
            assert!(overlay_slots.iter().any(|s| s.key == row.child(1)), "missing shell icon");
            assert!(overlay_slots.iter().any(|s| s.key == row.child(2)), "missing shell label");
            assert_eq!(
                overlay_slots.iter().any(|s| s.key == row.child(4)),
                idx == active_idx,
                "checkmark must appear exclusively on active default profile row"
            );
        }
        assert_inside(bounds_for(&runtime, &snap, overlay, card.child(90)), card_bounds, "divider");
        assert_inside(bounds_for(&runtime, &snap, overlay, card.child(91)), card_bounds, "settings");

        // Verify workspace CWD SSOT reuse when opening a profile directly on a slot.
        let mut cwd_slot = TerminalSlot::new();
        cwd_slot.set_workspace_root(Some(dir.clone()), 7);
        assert_eq!(cwd_slot.effective_spawn_cwd(None), Some(dir.clone()));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
