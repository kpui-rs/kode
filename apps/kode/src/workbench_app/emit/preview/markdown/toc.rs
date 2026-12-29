// @author kongweiguang
#![deny(unsafe_code)]

//! Docked and floating Markdown Table of Contents (TOC) popup emitter.

use kode_preview::TocItem;
use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::messages::preview_actions;

/// Preferred width bounds for the floating TOC overlay card.
pub(super) const TOC_FLOAT_MIN_W: f32 = 240.0;
pub(super) const TOC_FLOAT_MAX_W: f32 = 280.0;
/// Exact geometry constants matching `preview_styles::toc::register_toc_styles`.
pub(super) const TOC_PAD_V_PX: f32 = 8.0;
pub(super) const TOC_TITLE_H_PX: f32 = 22.0;
pub(super) const TOC_ITEM_H_PX: f32 = 24.0;
pub(super) const TOC_ITEM_GAP_PX: f32 = 2.0;
pub(super) const TOC_BORDER_V_PX: f32 = 2.0;

/// Computes the floating TOC popup geometry `(width_px, x_px)` for the active preview pane.
pub(super) fn floating_toc_width_and_x(pane_w: f32) -> (f32, f32) {
    let float_w = (pane_w * 0.62)
        .clamp(TOC_FLOAT_MIN_W, TOC_FLOAT_MAX_W)
        .min((pane_w - 16.0).max(160.0));
    let float_x = (pane_w - float_w - 10.0).max(4.0);
    (float_w, float_x)
}

/// Computes `(start_index, visible_count, height_px)` so bottom TOC items are never sliced in half.
pub(super) fn floating_toc_window(
    total: usize,
    active_toc: Option<usize>,
    view_h: f32,
) -> (usize, usize, f32) {
    let max_h = (view_h - 16.0).max(120.0);
    let chrome_h = TOC_PAD_V_PX * 2.0 + TOC_BORDER_V_PX + TOC_TITLE_H_PX + TOC_ITEM_GAP_PX;
    let row_stride = TOC_ITEM_H_PX + TOC_ITEM_GAP_PX;
    let max_rows = ((max_h - chrome_h) / row_stride).floor().max(1.0) as usize;
    let shown = total.min(max_rows);
    let est_h = (chrome_h + shown as f32 * row_stride).min(max_h);
    let start = toc_window_start(total, shown, active_toc);
    (start, shown, est_h)
}

/// Emits the docked rail or opaque elevated floating TOC overlay.
#[allow(clippy::too_many_arguments, reason = "Keeps docked and floating TOC rail geometry explicit")]
pub(super) fn emit_toc_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    toc: &[TocItem],
    active_toc: Option<usize>,
    floating: Option<(f32, f32)>,
    view_h: f32,
) {
    let ps = &context.styles.shell.preview;
    let rail_style = if floating.is_some() {
        ps.toc_floating
    } else {
        ps.toc_rail
    };
    writer.begin_container(node, rail_style);
    let (start, shown) = if let Some((float_x, float_w)) = floating {
        let (start, shown, est_h) = floating_toc_window(toc.len(), active_toc, view_h);
        // Promote floating TOC into deferred_overlays so it paints strictly above GFM tables.
        let _ = Anchored::apply_box(writer, float_x, 8.0, float_w, est_h);
        (start, shown)
    } else {
        (0, toc.len().min(64))
    };
    let toc_title = crate::workbench_app::i18n::tr("editor-preview-toc");
    writer.text_styled(node.child(1), context.styles.text.title, &toc_title);
    for (offset, item) in toc.iter().skip(start).take(shown).enumerate() {
        let idx = start + offset;
        let indent = "  ".repeat(usize::from(item.level.saturating_sub(1)));
        let label = format!("{indent}{}", item.title);
        let is_active = active_toc == Some(idx);
        let row_style = if is_active {
            ps.toc_item_active
        } else {
            ps.toc_item
        };
        let text_style = if is_active {
            ps.toc_item_text_active
        } else {
            ps.toc_item_text
        };
        let row_node = node.child(10 + idx as u64);
        writer.begin_container(row_node, row_style);
        writer.a11y(SemanticRole::Button, &item.title);
        writer.on_click(
            context
                .routes
                .preview_action
                .bind(preview_actions::encode_jump_heading(item.source_line)),
        );
        writer.text_styled(row_node.child(1), text_style, &label);
        writer.end();
    }
    writer.end();
}

/// Computes a bounded TOC window start keeping the active heading visible without slicing rows.
fn toc_window_start(total: usize, shown: usize, active_toc: Option<usize>) -> usize {
    if total <= shown {
        return 0;
    }
    let anchor = active_toc.unwrap_or(0);
    anchor
        .saturating_sub(shown / 2)
        .min(total.saturating_sub(shown))
}
