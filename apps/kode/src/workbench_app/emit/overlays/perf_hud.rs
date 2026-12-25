// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-transparent `320px` Perf HUD overlay (OFF by default, semantic tokens only).

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use super::super::common::{RenderContext, key};
use crate::workbench_app::telemetry::{
    KodeTelemetryHub, PERF_HUD_MAX_HEIGHT_PX, PERF_HUD_STAGE_BAR_H_PX, PERF_HUD_WIDTH_PX,
    WorkerSlot,
};

/// Emits the optional `320px` Perf HUD at top-right; emits ZERO draw ops when disabled.
pub(crate) fn emit_perf_hud(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    hub: &KodeTelemetryHub,
) {
    if !hub.is_hud_visible() {
        return;
    }
    let root = key("kode/perf_hud/card");
    let offset_x = (context.viewport.width.0 - PERF_HUD_WIDTH_PX - 12.0).max(8.0);
    let offset_y = 46.0_f32;
    writer.begin_container(root, context.styles.shell.controls.menu);
    if let Ok(ov) = LayoutOverride::new_checked(
        PERF_HUD_WIDTH_PX,
        PERF_HUD_MAX_HEIGHT_PX,
        offset_x,
        offset_y,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::OVERLAY_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }

    emit_header_row(writer, context, root.child(1), hub);
    emit_stage_bar(writer, context, root.child(2), hub);
    emit_gpu_fastpath_row(writer, context, root.child(3), hub);
    emit_memory_row(writer, context, root.child(4), hub);
    emit_workers_and_slow_ops(writer, context, root.child(5), hub);

    writer.end();
}

fn emit_header_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hub: &KodeTelemetryHub,
) {
    let p95 = hub.cpu_p95_ms();
    let fps = hub.estimated_fps();
    let summary = format!(
        "FPS {fps:.1} | p95 {p95:.1} ms | Idle {}/s",
        hub.idle_wake_per_sec
    );
    let style = if p95 > 16.6 || hub.idle_wake_per_sec > 0 {
        context.styles.text.error
    } else if p95 > 8.3 {
        context.styles.text.warn
    } else {
        context.styles.text.body
    };
    writer.text_styled(node, style, &summary);
}

fn emit_stage_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hub: &KodeTelemetryHub,
) {
    let count = hub.samples().map_or(0, std::collections::VecDeque::len);
    writer.begin_container(node, context.styles.shell.git_diff.log_options_bar);
    if let Ok(ov) = LayoutOverride::new_checked(
        0.0,
        PERF_HUD_STAGE_BAR_H_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    let bar_label = format!("Frames {count}/120 · guides 8.3ms / 16.6ms");
    writer.text_styled(node.child(1), context.styles.text.dim, &bar_label);
    writer.end();
}

fn emit_gpu_fastpath_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hub: &KodeTelemetryHub,
) {
    let last = hub.samples().and_then(std::collections::VecDeque::back);
    let damage_pct = last.map_or(0.0, |s| f32::from(s.damage_ratio_bps) / 100.0);
    let layout_passes = last.map_or(0, |s| s.layout_passes);
    let tex_allocs = last.map_or(0, |s| s.scratch_tex_allocs);
    let create_buf = last.map_or(0, |s| s.create_buffer_calls);
    let hit_pct = hub.pool_hit_rate_pct();
    let line = format!(
        "Dmg {damage_pct:.1}% | Lay {layout_passes} | Pool {hit_pct:.1}% | Tex {tex_allocs} | Buf {create_buf}"
    );
    let style = if layout_passes > 0 || tex_allocs > 0 || create_buf > 0 {
        context.styles.text.warn
    } else {
        context.styles.text.dim
    };
    writer.text_styled(node, style, &line);
}

fn emit_memory_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hub: &KodeTelemetryHub,
) {
    let bm_mib = hub.bitmap_bytes as f64 / (1024.0 * 1024.0);
    let line = format!("Struct/1.50M | Text/768K | Trans/256K | Bm {bm_mib:.1}M");
    writer.text_styled(node, context.styles.text.dim, &line);
}

fn emit_workers_and_slow_ops(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hub: &KodeTelemetryHub,
) {
    let w = &hub.active_workers;
    let workers = format!(
        "Git {} LSP {} Srch {} PTY {} Wtch {} Plg {}",
        w[WorkerSlot::Git as usize],
        w[WorkerSlot::Lsp as usize],
        w[WorkerSlot::Search as usize],
        w[WorkerSlot::Pty as usize],
        w[WorkerSlot::Watch as usize],
        w[WorkerSlot::Plugin as usize],
    );
    writer.container(node, context.styles.shell.git_diff.log_center_pane, |wr| {
        wr.text_styled(node.child(1), context.styles.text.muted, &workers);
        if hub.ui_thread_fs_reads_in_emit > 0 || hub.ui_thread_git_spawns > 0 {
            let alert = format!(
                "VIOLATION emit fs={} git={}",
                hub.ui_thread_fs_reads_in_emit, hub.ui_thread_git_spawns
            );
            wr.text_styled(node.child(2), context.styles.text.error, &alert);
        }
        if let Some(ops) = hub.slow_ops() {
            for (idx, op) in ops.iter().rev().take(4).enumerate() {
                let row_text = format!("{} {} {}ms", op.subsystem, op.label, op.duration_ms);
                let style = if op.on_ui_thread {
                    context.styles.text.error
                } else {
                    context.styles.text.warn
                };
                wr.text_styled(node.child(10 + idx as u64), style, &row_text);
            }
        }
    });
}
