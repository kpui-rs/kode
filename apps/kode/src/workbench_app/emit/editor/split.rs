// @author kongweiguang
#![deny(unsafe_code)]

//! General Horizontal/Vertical Split Editor emission with independent tabs, parity rows,
//! draggable dividers, and drag-to-split edge drop-zone overlays.

mod keys;
mod pane_chrome;
mod pane_rows;

use std::sync::Arc;

use kode_editor::FoldingMap;
use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter, StyleId,
};

pub(crate) use self::keys::{
    pane_divider_key, pane_lines_key, pane_node_key, pane_scrollbar_key, pane_surface_key,
    pane_tabbar_key,
};
#[cfg(test)]
pub(crate) use self::keys::{
    SPLIT_DIVIDER_KEY, split_pane_node_key, split_surface_node_key, split_tabbar_node_key,
};
use super::super::common::{
    RenderContext, command_action, icon_button, icon_source_button, key, text_button,
};
use super::gutter_bars::GitGutterSnapshot;
use super::highlight_styles::EditorHighlightStyles;
use super::highlights::HighlightBudget;
use super::tabs::{
    emit_tab_in_pane, fit_tab_label_chars, split_overflow_badge_width_px,
    split_tab_actions_width_px, visible_tab_window,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::split_groups::{
    DEFAULT_SPLIT_RATIO, EditorGroupId, MAX_SPLIT_RATIO, MIN_EDITOR_PANE_PX, MIN_SPLIT_RATIO,
    SplitAxisKind,
};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::{EditorLineView, TabView};

/// Logical thickness of the divider separating split editor panes.
pub(crate) use crate::workbench_app::chrome::tokens::SPLIT_DIVIDER_WIDTH_PX;

/// Independent view projection rendered inside one pane of the split editor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SplitPaneProps<'a> {
    pub(crate) pane_id: u32,
    pub(crate) group_id: EditorGroupId,
    pub(crate) focused: bool,
    pub(crate) tabs: &'a [TabView],
    pub(crate) active_path: &'a str,
    pub(crate) lines: &'a [EditorLineView],
    pub(crate) total_lines: u64,
    pub(crate) display_rows: u64,
    pub(crate) scroll_line: u64,
    pub(crate) scroll_col: usize,
    pub(crate) cursor_line: u64,
    pub(crate) has_document: bool,
    pub(crate) error: Option<&'a str>,
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) folding: Option<&'a FoldingMap>,
    pub(crate) find_matches: &'a [(u64, u64)],
    pub(crate) active_find: Option<(u64, u64)>,
    pub(crate) bracket_pair: Option<(u64, u64)>,
    pub(crate) git_gutter: Option<&'a GitGutterSnapshot>,
    pub(crate) active_doc_rev: u64,
    pub(crate) active_repo_gen: u64,
    pub(crate) focus_action: Option<BoundAction>,
    pub(crate) tab_context_route: Option<Route<u64>>,
    pub(crate) pane_width_px: Option<f32>,
    pub(crate) pane_height_px: Option<f32>,
}

/// Complete projection for emitting `Primary | divider | Secondary` (Horizontal or Vertical).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SplitEditorProps<'a> {
    pub(crate) axis: SplitAxisKind,
    pub(crate) ratio: f32,
    pub(crate) primary: SplitPaneProps<'a>,
    pub(crate) secondary: SplitPaneProps<'a>,
    pub(crate) highlight_styles: Option<&'a EditorHighlightStyles>,
    pub(crate) divider_style: Option<StyleId>,
    pub(crate) divider_action: Option<BoundAction>,
    pub(crate) drop_preview_pane: Option<(u32, SplitAxisKind, bool)>,
}

/// Splits `total_extent_px` into clamped `(first, second)` sizes honoring `160 px` minimums.
#[must_use]
pub(crate) fn compute_split_pane_sizes(total_extent_px: f32, ratio: f32) -> (f32, f32) {
    let clamped = if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        DEFAULT_SPLIT_RATIO
    };
    let usable = if total_extent_px.is_finite() {
        (total_extent_px - SPLIT_DIVIDER_WIDTH_PX).max(0.0)
    } else {
        0.0
    };
    let min_px = if usable >= MIN_EDITOR_PANE_PX * 2.0 {
        MIN_EDITOR_PANE_PX
    } else {
        0.0
    };
    let first = (usable * clamped).round().clamp(min_px, (usable - min_px).max(min_px));
    (first, (usable - first).max(0.0))
}

/// Backwards-compatible alias computing side-by-side pane widths.
#[cfg(test)]
#[must_use]
pub(crate) fn compute_split_pane_widths(total_width_px: f32, ratio: f32) -> (f32, f32) {
    let clamped = if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        DEFAULT_SPLIT_RATIO
    };
    let usable = if total_width_px.is_finite() {
        (total_width_px - SPLIT_DIVIDER_WIDTH_PX).max(0.0)
    } else {
        0.0
    };
    let primary_w = (usable * clamped).round();
    (primary_w, (usable - primary_w).max(0.0))
}

fn estimated_editor_width_px(context: &RenderContext<'_>) -> f32 {
    super::helpers::compute_editor_surface_width(context).max(160.0)
}

fn estimated_editor_height_px(context: &RenderContext<'_>) -> f32 {
    let row_h = context.editor_font_tier.row_height_px.max(12.0);
    let rows = context.view.pane_heights.editor_visible_lines_with_row_height(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        row_h,
    ) as f32;
    (rows * row_h + 36.0).max(160.0)
}

fn apply_fixed_extent(writer: &mut SlotWriter, axis: SplitAxisKind, size_px: f32) {
    if !size_px.is_finite() || size_px <= 0.0 {
        return;
    }
    let res = match axis {
        SplitAxisKind::Horizontal => {
            LayoutOverride::new_checked(size_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
        }
        SplitAxisKind::Vertical => {
            LayoutOverride::new_checked(0.0, size_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
        }
    };
    if let Ok(ov) = res {
        writer.set_layout_override(ov);
    }
}

/// Emits Horizontal (Left/Right) or Vertical (Top/Bottom) editor panes with a draggable divider.
pub(crate) fn emit_split_editor(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    props: &SplitEditorProps<'_>,
) {
    let fallback = EditorHighlightStyles::fallback_from_chrome(context.styles);
    let hl_styles = props.highlight_styles.unwrap_or(&fallback);
    let editor_w = estimated_editor_width_px(context);
    let editor_h = estimated_editor_height_px(context);
    let (primary_w, secondary_w, primary_h, secondary_h) = match props.axis {
        SplitAxisKind::Horizontal => {
            let (l, r) = compute_split_pane_sizes(editor_w, props.ratio);
            (
                props.primary.pane_width_px.unwrap_or(l),
                props.secondary.pane_width_px.unwrap_or(r),
                props.primary.pane_height_px.unwrap_or(editor_h),
                props.secondary.pane_height_px.unwrap_or(editor_h),
            )
        }
        SplitAxisKind::Vertical => {
            let (t, b) = compute_split_pane_sizes(editor_h, props.ratio);
            (
                props.primary.pane_width_px.unwrap_or(editor_w),
                props.secondary.pane_width_px.unwrap_or(editor_w),
                props.primary.pane_height_px.unwrap_or(t),
                props.secondary.pane_height_px.unwrap_or(b),
            )
        }
    };
    let root_style = match props.axis {
        SplitAxisKind::Horizontal => context.styles.shell.frame.body,
        SplitAxisKind::Vertical => context.styles.shell.editor.card,
    };
    writer.container(key("kode/editor/split/root"), root_style, |writer| {
        emit_pane(
            writer,
            context,
            &props.primary,
            props.axis,
            primary_w,
            primary_h,
            hl_styles,
            props.drop_preview_pane,
        );
        emit_divider(
            writer,
            context,
            0,
            props.axis,
            props.divider_style,
            props.divider_action,
        );
        emit_pane(
            writer,
            context,
            &props.secondary,
            props.axis,
            secondary_w,
            secondary_h,
            hl_styles,
            props.drop_preview_pane,
        );
    });
}

fn emit_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    split_id: u32,
    axis: SplitAxisKind,
    divider_style: Option<StyleId>,
    divider_action: Option<BoundAction>,
) {
    let default_style = match axis {
        SplitAxisKind::Horizontal => context.styles.shell.git_diff.diff_divider_v,
        SplitAxisKind::Vertical => context.styles.shell.git_diff.diff_divider_h,
    };
    let style = divider_style.unwrap_or(default_style);
    writer.begin_container(pane_divider_key(split_id), style);
    apply_fixed_extent(writer, axis, SPLIT_DIVIDER_WIDTH_PX);
    if let Some(action) = divider_action {
        writer.on_click(action);
    }
    writer.end();
}

#[allow(clippy::too_many_arguments, reason = "Direct pane emission inputs")]
fn emit_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    axis: SplitAxisKind,
    pane_width_px: f32,
    pane_height_px: f32,
    hl_styles: &EditorHighlightStyles,
    drop_preview: Option<(u32, SplitAxisKind, bool)>,
) {
    let pane_key = pane_node_key(pane.pane_id);
    writer.begin_container(pane_key, context.styles.shell.editor.card);
    let extent = match axis {
        SplitAxisKind::Horizontal => pane_width_px,
        SplitAxisKind::Vertical => pane_height_px,
    };
    apply_fixed_extent(writer, axis, extent);
    let bar_style = if pane.focused {
        context.styles.shell.editor.tab_accent
    } else {
        context.styles.shell.editor.tab_accent_inactive
    };
    writer.begin_container(pane_key.child(1), bar_style);
    writer.end();
    emit_pane_tabbar(writer, context, pane, pane_width_px);
    emit_pane_surface(
        writer,
        context,
        pane,
        pane_width_px,
        pane_height_px,
        hl_styles,
    );
    if let Some((target_id, drop_axis, before)) = drop_preview
        && target_id == pane.pane_id
    {
        emit_drop_zone_preview(writer, context, pane_key, drop_axis, before, pane_width_px, pane_height_px);
    }
    writer.end();
}

fn emit_drop_zone_preview(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane_key: NodeKey,
    axis: SplitAxisKind,
    before: bool,
    w: f32,
    h: f32,
) {
    let (x, y, pw, ph) = match (axis, before) {
        (SplitAxisKind::Horizontal, true) => (0.0, 0.0, (w * 0.5).round(), h),
        (SplitAxisKind::Horizontal, false) => ((w * 0.5).round(), 0.0, (w * 0.5).round(), h),
        (SplitAxisKind::Vertical, true) => (0.0, 0.0, w, (h * 0.5).round()),
        (SplitAxisKind::Vertical, false) => (0.0, (h * 0.5).round(), w, (h * 0.5).round()),
    };
    writer.begin_container(pane_key.child(98), context.styles.shell.editor.selection_bg);
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, pw.max(0.0), ph.max(0.0));
    writer.end();
}

fn emit_pane_tabbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    pane_width_px: f32,
) {
    let node = pane_tabbar_key(pane.pane_id);
    let focus_action = pane
        .focus_action
        .unwrap_or_else(|| command_action(context, Command::FocusEditor));
    writer.begin_container(node, context.styles.shell.editor.tabbar);
    writer.on_click(focus_action);
    writer.container(
        node.child(1),
        context.styles.shell.editor.tabs_scroll,
        |writer| {
            // Reserve exact trailing tabbar padding and icon buttons, then do a 2-pass check
            // so the `+N` badge only steals rail width when tabs genuinely overflow.
            let actions_w = split_tab_actions_width_px(pane.group_id == EditorGroupId::Secondary);
            let available = (pane_width_px - actions_w).max(56.0);
            let base_cap = 24_usize;
            let (full_range, full_hidden) = visible_tab_window(pane.tabs, available, base_cap);
            let (range, hidden, active_rail) = if full_hidden == 0 {
                (full_range, 0, available)
            } else {
                let badge_w = split_overflow_badge_width_px(full_hidden);
                let rail_w = (available - badge_w).max(56.0);
                let (r, h) = visible_tab_window(pane.tabs, rail_w, base_cap);
                (r, h, rail_w)
            };
            let visible_count = range.len().max(1) as f32;
            let per_tab_budget = (active_rail / visible_count).max(76.0);
            for tab in &pane.tabs[range] {
                let localized =
                    crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
                let cap = fit_tab_label_chars(&localized, base_cap, per_tab_budget);
                let ctx_action = pane
                    .tab_context_route
                    .as_ref()
                    .map(|r| r.bind(tab.view_id.raw()));
                emit_tab_in_pane(
                    writer,
                    context,
                    tab,
                    node.child(1),
                    cap,
                    pane.focused,
                    ctx_action,
                );
            }
            if hidden > 0 {
                let badge = format!("+{hidden}");
                text_button(
                    writer,
                    node.child(1).child(999_999),
                    context.styles.shell.controls.button,
                    &badge,
                    context.styles.text.dim,
                    focus_action,
                );
            }
        },
    );
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_actions,
        |writer| {
            icon_button(
                writer,
                node.child(3),
                context.styles.shell.controls.icon_button,
                KodeIcon::Plus,
                context.styles.text.muted,
                command_action(context, Command::NewTab),
            );
            if pane.group_id == EditorGroupId::Secondary {
                icon_source_button(
                    writer,
                    node.child(4),
                    context.styles.shell.controls.icon_button,
                    KodeIcon::DiffSideBySide.source(),
                    context.styles.text.muted,
                    command_action(context, Command::SplitEditor),
                );
            }
        },
    );
    writer.end();
}

fn emit_pane_surface(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    pane_width_px: f32,
    pane_height_px: f32,
    hl_styles: &EditorHighlightStyles,
) {
    let surface_key = pane_surface_key(pane.pane_id);
    let focus_action = pane
        .focus_action
        .unwrap_or_else(|| command_action(context, Command::FocusEditor));
    let mut hl_budget = HighlightBudget::new();
    let row_h = context.editor_font_tier.row_height_px.max(12.0);
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let row_budget = ((pane_height_px - 38.0).max(row_h) / row_h)
        .floor()
        .max(1.0) as usize;
    writer.begin_container(surface_key, context.styles.shell.editor.surface);
    writer.on_click(focus_action);
    let lines_node = pane_lines_key(pane.pane_id);
    if !pane.has_document && pane.error.is_none() {
        super::welcome_page::emit_sized(
            writer,
            context,
            lines_node,
            pane_width_px,
            (pane_height_px - 36.0).max(160.0),
        );
    } else {
        writer.container(
            lines_node,
            context.styles.shell.editor.lines_col,
            |writer| {
                if let Some(error) = pane.error {
                    writer.text_styled(lines_node.child(2), context.styles.text.error, error);
                } else if pane.lines.is_empty() {
                    let msg = crate::workbench_app::i18n::tr("editor-empty-file");
                    writer.text_styled(lines_node.child(3), context.styles.text.dim, &msg);
                } else {
                    pane_rows::emit_pane_lines(
                        writer,
                        context,
                        pane,
                        pane_rows::PaneLinesArgs {
                            lines_node,
                            pane_width_px,
                            row_budget,
                            cell_w,
                            hl_styles,
                        },
                        &mut hl_budget,
                    );
                }
            },
        );
    }
    let surface_h = (row_budget as f32 * row_h).max(0.0);
    pane_chrome::emit_pane_column_ruler(
        writer,
        context,
        pane,
        surface_key,
        surface_h,
        pane_width_px,
        cell_w,
    );
    pane_chrome::emit_pane_scrollbar(
        writer,
        context,
        pane_scrollbar_key(pane.pane_id),
        pane,
        row_budget,
        pane_width_px,
    );
    writer.end();
}

/// Optional Arc helper re-exported for callers carrying shared folding maps cleanly.
#[must_use]
pub(crate) fn folding_ref(opt: Option<&Arc<FoldingMap>>) -> Option<&FoldingMap> {
    opt.map(Arc::as_ref)
}

#[cfg(test)]
mod tests;
