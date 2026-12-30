// @author kongweiguang
#![deny(unsafe_code)]

//! Clamped Settings body and sidebar scroll offsets plus proportional 6px overlay scrollbars.

use kpui::prelude::{NodeKey, Px, Size, SlotWriter};

use super::super::super::common::RenderContext;
use super::schema::SettingsPageId;
use crate::workbench_app::chrome::tokens::ui_scale_metrics;

/// Child semantic slot reserved for the padded scroll content inside the body viewport.
pub(super) const SCROLL_CONTENT_STEP: u64 = 900;
/// Child semantic slot reserved for the proportional scrollbar track.
pub(super) const SCROLL_TRACK_STEP: u64 = 901;
/// Child semantic slot reserved for the scrollable sidebar category tree.
pub(super) const TREE_SCROLL_STEP: u64 = 902;
/// Child semantic slot reserved for the sidebar proportional scrollbar track.
pub(super) const TREE_TRACK_STEP: u64 = 903;
/// One wheel/scroll line advances this many logical pixels in the settings dialog.
pub(super) const SCROLL_STEP_PX: f32 = 24.0;
const SCROLL_SAFETY_PX: f32 = 24.0;
const MIN_THUMB_PX: f32 = 24.0;
pub(super) const DIALOG_MAX_W: f32 = 960.0;
pub(super) const DIALOG_MAX_H: f32 = 640.0;
pub(super) const SCRIM_PAD: f32 = 12.0;
pub(super) const DIALOG_BORDER: f32 = 2.0;
pub(super) const TITLEBAR_H: f32 = 36.0;
pub(super) const FOOTER_H: f32 = 48.0;
pub(super) const BREADCRUMB_H: f32 = 40.0;
pub(super) const SIDEBAR_W: f32 = 240.0;
pub(super) const DIVIDER_W: f32 = 1.0;
pub(super) const CONTENT_PAD_Y: f32 = 12.0;
pub(super) const SECTION_PAD_Y: f32 = 8.0;
pub(super) const SECTION_TITLE_H: f32 = 18.0;
pub(super) const SECTION_SEP_H: f32 = 1.0;
pub(super) const GAP: f32 = 10.0;
const PRESET_H: f32 = 28.0;
const SCROLLBAR_TRACK_W: f32 = 6.0;

/// Resolved scroll geometry for one frame's settings pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SettingsScrollMetrics {
    pub(super) viewport_h: f32,
    pub(super) total_h: f32,
    pub(super) offset_px: f32,
    pub(super) max_offset_px: f32,
    pub(super) thumb_top_px: f32,
    pub(super) thumb_h_px: f32,
    pub(super) overflow: bool,
}

/// Converts a line-index scroll state into clamped pixel offset and thumb geometry.
pub(super) fn resolve(scroll_lines: usize, total_h: f32, viewport_h: f32) -> SettingsScrollMetrics {
    let viewport = viewport_h.max(1.0);
    let total = total_h.max(viewport);
    let overflow = total > viewport + 0.5;
    let max_offset = if overflow {
        (total - viewport + SCROLL_SAFETY_PX).max(0.0)
    } else {
        0.0
    };
    let requested = scroll_lines as f32 * SCROLL_STEP_PX;
    let offset = requested.min(max_offset).max(0.0);
    let ratio = (viewport / total).clamp(0.0, 1.0);
    let thumb_h = if overflow {
        (viewport * ratio).clamp(MIN_THUMB_PX.min(viewport), viewport)
    } else {
        0.0
    };
    let travel = (viewport - thumb_h).max(0.0);
    let progress = if max_offset > 0.0 {
        (offset / max_offset).clamp(0.0, 1.0)
    } else {
        0.0
    };
    SettingsScrollMetrics {
        viewport_h: viewport,
        total_h: total_h.max(0.0),
        offset_px: offset,
        max_offset_px: max_offset,
        thumb_top_px: travel * progress,
        thumb_h_px: thumb_h,
        overflow,
    }
}

/// Emits the padded body strictly in-flow inside a clipped viewport plus an optional slim bar.
///
/// Scrolling uses in-flow row slicing rather than `OVERLAY_OFFSET` so body text can never
/// escape the viewport clip or defer above dialogs and dropdowns.
pub(super) fn emit_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
) {
    let ui_px = context.shell.settings.settings_view().v5.ui_font_size;
    let viewport_h = content_viewport_height(context.viewport);
    let total_h = if page == SettingsPageId::KeymapOverview {
        let count = super::pages_idea::visible_keymap_row_count(context);
        keymap_page_height_for_rows(count, ui_px)
    } else {
        page_height_for_ui(page, ui_px)
    };
    let metrics = resolve(context.shell.w6.settings_body_scroll, total_h, viewport_h);
    let scroll_row = context.shell.w6.settings_body_scroll;

    writer.container(node.child(SCROLL_CONTENT_STEP - 1), context.styles.shell.settings.scroll_row, |writer| {
        let content = node.child(SCROLL_CONTENT_STEP);
        writer.begin_container(content, context.styles.shell.settings.scroll_content);
        super::pages_idea::emit_with_scroll(writer, context, node, page, scroll_row);
        writer.end();

        if metrics.overflow && viewport_h > 0.0 {
            emit_scrollbar(
                writer,
                context,
                node.child(SCROLL_TRACK_STEP),
                metrics,
            );
        }
    });
}

/// Emits the sidebar tree strictly in-flow inside its clipped viewport below the search box.
///
/// Avoiding `OVERLAY_OFFSET` keeps the tree below `search_box` on every Settings page and
/// prevents inactive nav items from colliding with or hiding the search input.
pub(super) fn emit_sidebar_tree(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    sidebar_node: NodeKey,
    row_count: usize,
    body: impl FnOnce(&mut SlotWriter, usize),
) {
    let ui_px = context.shell.settings.settings_view().v5.ui_font_size;
    let viewport_h = sidebar_tree_viewport_height(context.viewport, ui_px);
    let total_h = tree_height_for_ui(row_count, ui_px);
    let metrics = resolve(context.shell.w6.settings_tree_scroll, total_h, viewport_h);
    let row_h = ui_scale_metrics(ui_px).settings_nav_item_height_px + 1.0;
    let skip_rows = if metrics.overflow {
        (metrics.offset_px / row_h).floor() as usize
    } else {
        0
    };

    writer.container(
        sidebar_node.child(TREE_SCROLL_STEP - 10),
        context.styles.shell.settings.sidebar_tree_viewport,
        |writer| {
            let wrapper = sidebar_node.child(TREE_SCROLL_STEP);
            writer.begin_container(wrapper, context.styles.shell.settings.grid_col);
            body(writer, skip_rows);
            writer.end();

            if metrics.overflow && viewport_h > 0.0 {
                emit_scrollbar(
                    writer,
                    context,
                    sidebar_node.child(TREE_TRACK_STEP),
                    metrics,
                );
            }
        },
    );
}

fn emit_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    track: NodeKey,
    metrics: SettingsScrollMetrics,
) {
    writer.begin_container(track, context.styles.shell.settings.scroll_track);
    if metrics.thumb_top_px > 0.5 {
        let spacer = track.child(2);
        writer.begin_container(spacer, context.styles.shell.settings.scroll_track);
        if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
            SCROLLBAR_TRACK_W,
            metrics.thumb_top_px,
            0.0,
            0.0,
            kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
        writer.end();
    }
    let thumb = track.child(1);
    writer.begin_container(thumb, context.styles.shell.settings.scroll_thumb);
    if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
        SCROLLBAR_TRACK_W,
        metrics.thumb_h_px.max(1.0),
        0.0,
        0.0,
        kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.end();
}

/// Returns the fixed content viewport height implied by the clamped Settings dialog.
pub(super) fn content_viewport_height(viewport: Size<Px>) -> f32 {
    let dialog_h = (viewport.height.0 - SCRIM_PAD * 2.0).clamp(0.0, DIALOG_MAX_H);
    (dialog_h - DIALOG_BORDER - TITLEBAR_H - FOOTER_H - BREADCRUMB_H).max(0.0)
}

/// Returns the available sidebar height below the search input for the category tree.
pub(super) fn sidebar_tree_viewport_height(viewport: Size<Px>, ui_font_size: u8) -> f32 {
    let dialog_h = (viewport.height.0 - SCRIM_PAD * 2.0).clamp(0.0, DIALOG_MAX_H);
    let search_h = ui_scale_metrics(ui_font_size).settings_search_height_px;
    (dialog_h - DIALOG_BORDER - TITLEBAR_H - FOOTER_H - 16.0 - search_h - 8.0).max(0.0)
}

/// Height estimate for the Keymap page displaying `row_count` shortcut rows.
pub(super) fn keymap_page_height_for_rows(row_count: usize, ui_font_size: u8) -> f32 {
    let m = ui_scale_metrics(ui_font_size);
    let row_h = (m.settings_button_height_px + 8.0).max(34.0);
    let rows = vec![row_h; row_count];
    CONTENT_PAD_Y * 2.0
        + stack(&[
            PRESET_H,
            m.settings_search_height_px,
            PRESET_H,
            section(&rows),
        ])
}

/// Returns the maximum valid line-based scroll step for the active Settings page.
pub(crate) fn max_body_scroll_lines(
    page: SettingsPageId,
    viewport: Size<Px>,
    ui_font_size: u8,
) -> usize {
    let viewport_h = content_viewport_height(viewport);
    let total_h = page_height_for_ui(page, ui_font_size);
    let metrics = resolve(usize::MAX, total_h, viewport_h);
    (metrics.max_offset_px / SCROLL_STEP_PX).ceil() as usize
}

/// Returns the maximum valid line-based scroll step for the Settings sidebar tree.
pub(crate) fn max_tree_scroll_lines(
    row_count: usize,
    viewport: Size<Px>,
    ui_font_size: u8,
) -> usize {
    let viewport_h = sidebar_tree_viewport_height(viewport, ui_font_size);
    let total_h = tree_height_for_ui(row_count, ui_font_size);
    let metrics = resolve(usize::MAX, total_h, viewport_h);
    (metrics.max_offset_px / SCROLL_STEP_PX).ceil() as usize
}

/// Height of the sidebar tree for `row_count` visible category/page rows.
pub(super) fn tree_height_for_ui(row_count: usize, ui_font_size: u8) -> f32 {
    let row_h = ui_scale_metrics(ui_font_size).settings_nav_item_height_px;
    row_count as f32 * (row_h + 1.0)
}

/// Deterministic height estimate at the default `13 px` UI font size.
#[cfg(test)]
pub(super) fn page_height(page: SettingsPageId) -> f32 {
    page_height_for_ui(page, 13)
}

/// Deterministic height estimate scaled by `ui_font_size` for scrollbar and offset clamping.
pub(super) fn page_height_for_ui(page: SettingsPageId, ui_font_size: u8) -> f32 {
    if page == SettingsPageId::KeymapOverview {
        // Match the live preset row count used by `emit_body` so wheel scrolling never clamps
        // to zero against the stale 7-row placeholder.
        let extra = super::super::keymap_settings::extra_preset_bindings(
            Default::default(),
            &[],
            "",
            false,
        )
        .len();
        return keymap_page_height_for_rows(7 + extra, ui_font_size);
    }
    let m = ui_scale_metrics(ui_font_size);
    let row_h = m.settings_row_height_px;
    let info_h = m.settings_quota_row_height_px;
    let text_h = (f32::from(m.ui_font_px) + 5.0).max(18.0);
    let blocks: &[f32] = match page {
        SettingsPageId::AppearanceGeneral => {
            &[section(&[row_h, row_h, row_h, row_h, row_h, row_h, row_h])]
        }
        SettingsPageId::KeymapOverview => &[
            PRESET_H,
            PRESET_H,
            section(&[info_h, info_h, info_h, info_h, info_h, info_h, info_h]),
        ],
        SettingsPageId::EditorGeneral => &[section(&[row_h, row_h, row_h, row_h, row_h])],
        SettingsPageId::EditorFontTabs => &[section(&[row_h, row_h, row_h + 28.0])],
        SettingsPageId::EditorFormatting => &[
            section(&[row_h, info_h]),
            section(&[info_h, row_h, row_h, row_h, row_h, row_h, row_h]),
        ],
        SettingsPageId::Plugins => &[
            section(&[info_h, text_h]),
            section(&[row_h, row_h, row_h, row_h, row_h, row_h, row_h, row_h]),
            section(&[text_h, info_h, info_h, text_h]),
        ],
        SettingsPageId::VersionControlGit => &[section(&[row_h, row_h, row_h])],
        SettingsPageId::LanguagesLsp => &[
            section(&[row_h, info_h, text_h]),
            section(&[
                info_h, row_h, row_h, row_h, row_h, row_h, row_h, row_h, row_h, row_h,
            ]),
        ],
        SettingsPageId::ToolsTerminal => &[section(&[row_h, row_h])],
        SettingsPageId::ToolsPluginsAbout => {
            &[section(&[info_h, info_h, info_h, info_h, info_h])]
        }
    };
    CONTENT_PAD_Y * 2.0 + stack(blocks)
}

/// Vertical offset from the top of `scroll_content` to the header of its first section.
pub(super) const fn section_first_row_offset_y() -> f32 {
    CONTENT_PAD_Y + SECTION_PAD_Y + SECTION_TITLE_H + GAP + SECTION_SEP_H + GAP
}

fn section(children: &[f32]) -> f32 {
    let body: f32 = children.iter().sum();
    let gaps = (children.len() + 1) as f32 * GAP;
    SECTION_PAD_Y * 2.0 + SECTION_TITLE_H + SECTION_SEP_H + body + gaps
}

fn stack(blocks: &[f32]) -> f32 {
    let total: f32 = blocks.iter().sum();
    total + blocks.len().saturating_sub(1) as f32 * GAP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_offset_clamps_lines_and_reports_proportional_thumb() {
        let top = resolve(0, 600.0, 300.0);
        assert!(top.overflow);
        assert_eq!(top.offset_px, 0.0);
        assert!(top.thumb_h_px > 0.0 && top.thumb_h_px <= 300.0);
        let middle = resolve(5, 600.0, 300.0);
        assert!((middle.offset_px - 120.0).abs() < 0.01);
        assert!(middle.thumb_top_px > top.thumb_top_px);
        let bottom = resolve(usize::MAX, 600.0, 300.0);
        assert!((bottom.offset_px - bottom.max_offset_px).abs() < 0.01);
        assert!((bottom.thumb_top_px + bottom.thumb_h_px - bottom.viewport_h).abs() < 0.01);
    }

    #[test]
    fn fitting_content_has_no_offset_or_scrollbar() {
        let fit = resolve(8, 200.0, 300.0);
        assert!(!fit.overflow);
        assert_eq!(fit.offset_px, 0.0);
        assert_eq!(fit.max_offset_px, 0.0);
        assert_eq!(fit.thumb_h_px, 0.0);
    }

    #[test]
    fn every_page_height_is_positive_and_scales_with_ui_font_size() {
        for page in SettingsPageId::ALL {
            assert!(page_height(page) > 0.0);
            assert!(page_height_for_ui(page, 16) >= page_height_for_ui(page, 12));
        }
        let small = content_viewport_height(Size::new(Px(480.0), Px(360.0)));
        assert!(page_height(SettingsPageId::AppearanceGeneral) > small);
        let tall = content_viewport_height(Size::new(Px(1280.0), Px(820.0)));
        assert!(page_height(SettingsPageId::AppearanceGeneral) <= tall);
    }
}
