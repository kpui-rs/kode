// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-overhead `KodeTelemetryHub`, `IN_EMIT_PHASE` violation sentinel, and slow-op ring.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

/// Pointer-transparent Perf HUD width (`kode/16` section 4).
pub(crate) const PERF_HUD_WIDTH_PX: f32 = 320.0;
/// Maximum HUD height in logical pixels (`kode/16` section 4).
pub(crate) const PERF_HUD_MAX_HEIGHT_PX: f32 = 260.0;
/// Stacked frame-stage bar height (`kode/16` section 4).
pub(crate) const PERF_HUD_STAGE_BAR_H_PX: f32 = 48.0;
/// Number of recent frame samples retained while the HUD is enabled.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by record_frame once WP-G0 merges"))]
pub(crate) const PERF_HUD_FRAME_SAMPLES: usize = 120;
/// Maximum retained slow operations in `KodeTelemetryHub`.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by record_slow_op once async workers wire"))]
pub(crate) const MAX_SLOW_OPS: usize = 16;
/// Truncation ceiling for `SlowOpRecord::label`.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by record_slow_op once async workers wire"))]
pub(crate) const SLOW_OP_LABEL_CHARS: usize = 48;
/// Duration threshold in milliseconds classifying an operation as slow.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by record_slow_op once async workers wire"))]
pub(crate) const SLOW_OP_THRESHOLD_MS: u32 = 16;

/// Worker pool slots tracked in `KodeTelemetryHub::active_workers`.
#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerSlot {
    Git = 0,
    Lsp = 1,
    Search = 2,
    Pty = 3,
    Watch = 4,
    Plugin = 5,
}

/// Prohibited synchronous UI-thread operation categories inside `emit()`.
#[cfg_attr(not(test), allow(dead_code, reason = "Checked by assert_not_in_emit_io in debug/CI"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmitIoKind {
    SyncFsRead,
    SyncGitSpawn,
}

thread_local! {
    static IN_EMIT_PHASE: Cell<bool> = const { Cell::new(false) };
}

#[cfg_attr(not(test), allow(dead_code, reason = "Incremented by assert_not_in_emit_io"))]
static EMIT_FS_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
#[cfg_attr(not(test), allow(dead_code, reason = "Incremented by assert_not_in_emit_io"))]
static EMIT_GIT_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

/// RAII guard marking the current thread as inside `emit()` for sync-I/O violation checks.
pub(crate) struct EmitPhaseGuard {
    prev: bool,
}

impl EmitPhaseGuard {
    /// Marks entry into `emit()`, restoring the previous flag on drop.
    #[must_use]
    pub(crate) fn enter() -> Self {
        let prev = IN_EMIT_PHASE.with(|cell| {
            let old = cell.get();
            cell.set(true);
            old
        });
        Self { prev }
    }
}

impl Drop for EmitPhaseGuard {
    fn drop(&mut self) {
        IN_EMIT_PHASE.with(|cell| cell.set(self.prev));
    }
}

/// Reports whether the current thread is currently executing inside `emit()`.
#[cfg_attr(not(test), allow(dead_code, reason = "Queried by sync I/O guards in debug/CI"))]
#[must_use]
pub(crate) fn in_emit_phase() -> bool {
    IN_EMIT_PHASE.with(Cell::get)
}

/// Checks and counts synchronous FS reads or Git spawns attempted during `emit()`.
///
/// Returns `true` when a violation occurred so tests or debug gates can fail immediately.
#[cfg_attr(not(test), allow(dead_code, reason = "Called by FS/Git entry points during profiling"))]
pub(crate) fn assert_not_in_emit_io(kind: EmitIoKind, hub: &mut KodeTelemetryHub) -> bool {
    if !in_emit_phase() {
        return false;
    }
    match kind {
        EmitIoKind::SyncFsRead => {
            EMIT_FS_VIOLATIONS.fetch_add(1, Ordering::Relaxed);
            hub.ui_thread_fs_reads_in_emit = hub.ui_thread_fs_reads_in_emit.saturating_add(1);
        }
        EmitIoKind::SyncGitSpawn => {
            EMIT_GIT_VIOLATIONS.fetch_add(1, Ordering::Relaxed);
            hub.ui_thread_git_spawns = hub.ui_thread_git_spawns.saturating_add(1);
        }
    }
    true
}

/// One frame's separated CPU vs vsync-wait timings and GPU fast-path counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameStageSample {
    pub(crate) emit_us: u32,
    pub(crate) layout_us: u32,
    pub(crate) scene_us: u32,
    pub(crate) upload_us: u32,
    pub(crate) present_us: u32,
    pub(crate) wait_us: u32,
    pub(crate) damage_ratio_bps: u16,
    pub(crate) layout_passes: u16,
    pub(crate) d3d11_pool_hits: u32,
    pub(crate) d3d11_pool_misses: u32,
    pub(crate) scratch_tex_allocs: u16,
    pub(crate) create_buffer_calls: u16,
}

impl FrameStageSample {
    /// Returns active CPU frame duration in microseconds, strictly excluding `wait_us`.
    #[must_use]
    pub(crate) const fn cpu_us(self) -> u32 {
        self.emit_us
            .saturating_add(self.layout_us)
            .saturating_add(self.scene_us)
            .saturating_add(self.upload_us)
            .saturating_add(self.present_us)
    }
}

/// One recorded slow operation (`>= 16ms`), flagging UI-thread violations in red.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlowOpRecord {
    pub(crate) subsystem: &'static str,
    pub(crate) label: String,
    pub(crate) duration_ms: u32,
    pub(crate) on_ui_thread: bool,
}

/// Zero-alloc-when-disabled IDE telemetry hub powering the optional `320px` Perf HUD.
#[derive(Clone, Debug, Default)]
pub(crate) struct KodeTelemetryHub {
    pub(crate) hud_visible: bool,
    pub(crate) active_workers: [u16; 6],
    pub(crate) ui_thread_fs_reads_in_emit: u64,
    pub(crate) ui_thread_git_spawns: u64,
    pub(crate) idle_wake_per_sec: u32,
    pub(crate) bitmap_bytes: u64,
    samples: Option<VecDeque<FrameStageSample>>,
    slow_ops: Option<VecDeque<SlowOpRecord>>,
}

impl KodeTelemetryHub {
    /// Creates a disabled hub allocating zero heap storage for sample or slow-op rings.
    #[cfg_attr(not(test), allow(dead_code, reason = "Used alongside Default in const/test init"))]
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            hud_visible: false,
            active_workers: [0; 6],
            ui_thread_fs_reads_in_emit: 0,
            ui_thread_git_spawns: 0,
            idle_wake_per_sec: 0,
            bitmap_bytes: 0,
            samples: None,
            slow_ops: None,
        }
    }

    /// Reports whether the pointer-transparent Perf HUD overlay is enabled.
    #[must_use]
    pub(crate) const fn is_hud_visible(&self) -> bool {
        self.hud_visible
    }

    /// Toggles the Perf HUD; releases sample ring heap buffers when turned off.
    pub(crate) fn toggle_hud(&mut self) -> bool {
        self.hud_visible = !self.hud_visible;
        if !self.hud_visible {
            self.samples = None;
            self.slow_ops = None;
        }
        self.hud_visible
    }

    /// Records one frame sample; strict zero-op and zero-alloc when `hud_visible == false`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Fed by FrameTelemetryRing once WP-G0 merges"))]
    pub(crate) fn record_frame(&mut self, sample: FrameStageSample) {
        if !self.hud_visible {
            return;
        }
        let ring = self
            .samples
            .get_or_insert_with(|| VecDeque::with_capacity(PERF_HUD_FRAME_SAMPLES));
        if ring.len() >= PERF_HUD_FRAME_SAMPLES {
            let _ = ring.pop_front();
        }
        ring.push_back(sample);
    }

    /// Records a slow operation (`>= 16ms`) when enabled; truncates labels to 48 chars.
    #[cfg_attr(not(test), allow(dead_code, reason = "Fed by async Git/LSP/Search workers"))]
    pub(crate) fn record_slow_op(
        &mut self,
        subsystem: &'static str,
        label: &str,
        duration_ms: u32,
        on_ui_thread: bool,
    ) {
        if !self.hud_visible || duration_ms < SLOW_OP_THRESHOLD_MS {
            return;
        }
        let clipped: String = label.chars().take(SLOW_OP_LABEL_CHARS).collect();
        let ring = self
            .slow_ops
            .get_or_insert_with(|| VecDeque::with_capacity(MAX_SLOW_OPS));
        if ring.len() >= MAX_SLOW_OPS {
            let _ = ring.pop_front();
        }
        ring.push_back(SlowOpRecord {
            subsystem,
            label: clipped,
            duration_ms,
            on_ui_thread,
        });
    }

    /// Updates in-flight worker count for one background subsystem slot.
    #[cfg_attr(not(test), allow(dead_code, reason = "Fed by async worker schedulers"))]
    pub(crate) fn set_active_workers(&mut self, slot: WorkerSlot, count: u16) {
        self.active_workers[slot as usize] = count;
    }

    /// Returns retained frame samples when HUD is active.
    #[must_use]
    pub(crate) fn samples(&self) -> Option<&VecDeque<FrameStageSample>> {
        self.samples.as_ref()
    }

    /// Returns the most recent slow operations (up to 16).
    #[must_use]
    pub(crate) fn slow_ops(&self) -> Option<&VecDeque<SlowOpRecord>> {
        self.slow_ops.as_ref()
    }

    /// Returns CPU-only p95 frame time in milliseconds (strictly excluding `wait_us`).
    #[must_use]
    pub(crate) fn cpu_p95_ms(&self) -> f32 {
        let Some(ring) = self.samples.as_ref() else {
            return 0.0;
        };
        if ring.is_empty() {
            return 0.0;
        }
        let mut cpu: Vec<u32> = ring.iter().map(|s| s.cpu_us()).collect();
        cpu.sort_unstable();
        let idx = ((cpu.len() * 95).div_ceil(100)).saturating_sub(1).min(cpu.len() - 1);
        cpu[idx] as f32 / 1_000.0
    }

    /// Returns estimated FPS derived from CPU-only p95 frame time.
    #[must_use]
    pub(crate) fn estimated_fps(&self) -> f32 {
        let p95 = self.cpu_p95_ms();
        if p95 <= 0.01 {
            return 0.0;
        }
        (1_000.0 / p95).min(240.0)
    }

    /// Returns D3D11 buffer-pool hit ratio percentage from the latest sample.
    #[must_use]
    pub(crate) fn pool_hit_rate_pct(&self) -> f32 {
        let Some(last) = self.samples.as_ref().and_then(VecDeque::back) else {
            return 100.0;
        };
        let total = last.d3d11_pool_hits.saturating_add(last.d3d11_pool_misses);
        if total == 0 {
            return 100.0;
        }
        (last.d3d11_pool_hits as f32 / total as f32) * 100.0
    }
}

#[cfg(test)]
mod tests;
