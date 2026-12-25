// @author kongweiguang
#![deny(unsafe_code)]

//! WP-G5 tests: `IN_EMIT_PHASE` sentinel, zero-alloc disabled HUD, CPU vs wait p95, input hooks.

use super::{
    EmitIoKind, EmitPhaseGuard, FrameStageSample, KodeTelemetryHub, MAX_SLOW_OPS,
    PERF_HUD_FRAME_SAMPLES, PERF_HUD_MAX_HEIGHT_PX, PERF_HUD_STAGE_BAR_H_PX, PERF_HUD_WIDTH_PX,
    SLOW_OP_LABEL_CHARS, WorkerSlot, assert_not_in_emit_io, in_emit_phase,
};
use crate::workbench_app::input::esc_double_shift;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::{QuickOpenAction, filter_commands};

#[test]
fn perf_emit_phase_blocks_sync_fs_and_git_spawn() {
    let mut hub = KodeTelemetryHub::new();
    assert!(!in_emit_phase());
    assert!(!assert_not_in_emit_io(EmitIoKind::SyncFsRead, &mut hub));
    assert!(!assert_not_in_emit_io(EmitIoKind::SyncGitSpawn, &mut hub));
    assert_eq!(hub.ui_thread_fs_reads_in_emit, 0);
    assert_eq!(hub.ui_thread_git_spawns, 0);

    {
        let _guard = EmitPhaseGuard::enter();
        assert!(in_emit_phase());
        assert!(assert_not_in_emit_io(EmitIoKind::SyncFsRead, &mut hub));
        assert!(assert_not_in_emit_io(EmitIoKind::SyncGitSpawn, &mut hub));
    }
    assert!(!in_emit_phase());
    assert_eq!(hub.ui_thread_fs_reads_in_emit, 1);
    assert_eq!(hub.ui_thread_git_spawns, 1);
}

#[test]
fn telemetry_disabled_keeps_zero_alloc_and_separates_wait_from_cpu_p95() {
    assert_eq!(PERF_HUD_WIDTH_PX, 320.0);
    assert_eq!(PERF_HUD_MAX_HEIGHT_PX, 260.0);
    assert_eq!(PERF_HUD_STAGE_BAR_H_PX, 48.0);
    let mut hub = KodeTelemetryHub::new();
    assert!(!hub.is_hud_visible());

    for _ in 0..1_000 {
        hub.record_frame(FrameStageSample {
            emit_us: 1_000,
            wait_us: 15_000,
            ..FrameStageSample::default()
        });
        hub.record_slow_op("Git", "git status", 48, true);
    }
    assert!(hub.samples().is_none());
    assert!(hub.slow_ops().is_none());
    assert_eq!(hub.cpu_p95_ms(), 0.0);

    assert!(hub.toggle_hud());
    for i in 0..(PERF_HUD_FRAME_SAMPLES + 10) {
        hub.record_frame(FrameStageSample {
            emit_us: 1_000,
            layout_us: 500,
            scene_us: 500,
            upload_us: 200,
            present_us: 300,
            wait_us: 14_000, // Vsync wait MUST NOT inflate CPU p95.
            d3d11_pool_hits: 99,
            d3d11_pool_misses: 1,
            ..FrameStageSample::default()
        });
        if i < MAX_SLOW_OPS + 5 {
            hub.record_slow_op("FS", &"x".repeat(80), 25, i % 2 == 0);
        }
    }
    assert_eq!(hub.samples().map(|r| r.len()), Some(PERF_HUD_FRAME_SAMPLES));
    assert_eq!(hub.slow_ops().map(|r| r.len()), Some(MAX_SLOW_OPS));
    assert_eq!(
        hub.slow_ops()
            .and_then(|r| r.front())
            .map(|o| o.label.chars().count()),
        Some(SLOW_OP_LABEL_CHARS)
    );
    assert!((hub.cpu_p95_ms() - 2.5).abs() < 0.01);
    assert!((hub.pool_hit_rate_pct() - 99.0).abs() < 0.01);
    hub.set_active_workers(WorkerSlot::Git, 2);
    assert_eq!(hub.active_workers[WorkerSlot::Git as usize], 2);

    assert!(!hub.toggle_hud());
    assert!(hub.samples().is_none());
    assert!(hub.slow_ops().is_none());
}

#[test]
fn dev_toggle_perf_hud_command_and_live_double_shift_and_esc_hooks() {
    let matches = filter_commands("Dev: Toggle Perf HUD", 5);
    assert_eq!(
        matches.first().map(|m| m.command.action),
        Some(QuickOpenAction::TogglePerfHud)
    );

    let dir = std::env::temp_dir().join(format!("kode-wp-g5-hooks-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("init workbench failed: {e}")),
    ));
    let mut state = WorkbenchState::new(controller, kpui::prelude::WindowId::INVALID);

    // IME composing suppresses Double Shift.
    state.ime_composing = true;
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, true, 100));
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, false, 140));
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, true, 220));
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, false, 260));
    assert!(!state.shell.w6.quick_open.open);

    // Clean Double Shift opens Quick Open Files mode.
    state.ime_composing = false;
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, true, 1_000));
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, false, 1_040));
    assert!(!esc_double_shift::handle_shift_key_event(&mut state, 0x10, true, 1_150));
    assert!(esc_double_shift::handle_shift_key_event(&mut state, 0x10, false, 1_190));
    assert!(state.shell.w6.quick_open.open);

    // Esc closes Picker first without leaking to lower layers.
    state.shell.w6.find_open = true;
    assert!(esc_double_shift::dispatch_esc_priority(&mut state));
    assert!(!state.shell.w6.quick_open.open);
    let _ = std::fs::remove_dir_all(&dir);
}
