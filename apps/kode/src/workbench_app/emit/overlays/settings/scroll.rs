// @author kongweiguang
#![deny(unsafe_code)]

//! Virtualized Settings body offset plus a proportional 6px overlay scrollbar.

use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, Px, Size, SlotWriter};

use super::super::super::common::RenderContext;
use super::schema::SettingsPageId;

/// Child semantic slot reserved for the padded scroll content inside the body viewport.
pub(super) const SCROLL_CONTENT_STEP: u64 = 900;
/// Child semantic slot reserved for the proportional scrollbar track.
pub(super) const SCROLL_TRACK_STEP: u64 = 901;
/// One wheel/scroll line advances this many logical pixels in the settings body.
pub(super) const SCROLL_STEP_PX: f32 = 24.0;
const SCROLL_SAFETY_PX: f32 = 24.0;
const MIN_THUMB_PX: f32 = 24.0;
const DIALOG_MAX_W: f32 = 960.0;
const DIALOG_MAX_H: f32 = 640.0;
const SCRIM_PAD: f32 = 12.0;
const DIALOG_BORDER: f32 = 2.0;
const TITLEBAR_H: f32 = 36.0;
const FOOTER_H: f32 = 48.0;
const BREADCRUMB_H: f32 = 40.0;
const SIDEBAR_W: f32 = 240.0;
const DIVIDER_W: f32 = 1.0;
const SECTION_PAD: f32 = 16.0;
const SECTION_TITLE_H: f32 = 20.0;
const SECTION_SEP_H: f32 = 1.0;
const GAP: f32 = 10.0;
const ROW_H: f32 = 48.0;
const INFO_H: f32 = 22.0;
const TEXT_H: f32 = 18.0;
const PRESET_H: f32 = 28.0;
const THEME_GRID_H: f32 = 130.0;
const SCROLLBAR_TRACK_W: f32 = 6.0;
const SCROLLBAR_RIGHT_INSET: f32 = 2.0;

/// Resolved scroll geometry for one frame's settings page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SettingsScrollMetrics {
    pub(super) viewport_h: f32,
    pub(super) total_h: f32,
    pub(super) offset_px: f32,
    pub(super) max_offset_px: f32,
    pub(super) thumb_top_px: f32,
    pub(super) thumb_h_px: f32,
    pub(super) right_pane_w: f32,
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
        right_pane_w: 0.0,
        overflow,
    }
}

/// Emits the padded body under a translated, clipped viewport and a slim proportional bar.
pub(super) fn emit_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
) {
    let viewport_h = content_viewport_height(context.viewport);
    let right_w = right_pane_width(context.viewport);
    let metrics = resolve(
        context.shell.w6.settings_body_scroll,
        page_height(page),
        viewport_h,
    );

    let content = node.child(SCROLL_CONTENT_STEP);
    writer.begin_container(content, context.styles.shell.settings.scroll_content);
    let _ = Anchored::apply_offset(writer, 0.0, -metrics.offset_px);
    super::pages_idea::emit(writer, context, node, page);
    writer.end();

    if !metrics.overflow || viewport_h <= 0.0 || right_w <= 0.0 {
        return;
    }
    let track_x = (right_w - SCROLLBAR_RIGHT_INSET - SCROLLBAR_TRACK_W).max(0.0);
    let track = node.child(SCROLL_TRACK_STEP);
    writer.begin_container(track, context.styles.shell.settings.scroll_track);
    let _ = Anchored::apply_box(writer, track_x, 0.0, SCROLLBAR_TRACK_W, viewport_h);
    let thumb = track.child(1);
    writer.begin_container(thumb, context.styles.shell.settings.scroll_thumb);
    let _ = Anchored::apply_box(
        writer,
        0.0,
        metrics.thumb_top_px,
        SCROLLBAR_TRACK_W,
        metrics.thumb_h_px,
    );
    writer.end();
    writer.end();
}

/// Returns the fixed content viewport height implied by the clamped Settings dialog.
pub(super) fn content_viewport_height(viewport: Size<Px>) -> f32 {
    let dialog_h = (viewport.height.0 - SCRIM_PAD * 2.0).clamp(0.0, DIALOG_MAX_H);
    (dialog_h - DIALOG_BORDER - TITLEBAR_H - FOOTER_H - BREADCRUMB_H).max(0.0)
}

/// Returns the right content pane width after the fixed `240px` tree and 1px divider.
pub(super) fn right_pane_width(viewport: Size<Px>) -> f32 {
    let dialog_w = (viewport.width.0 - SCRIM_PAD * 2.0).clamp(0.0, DIALOG_MAX_W);
    (dialog_w - DIALOG_BORDER - SIDEBAR_W - DIVIDER_W).max(0.0)
}

/// Deterministic height estimate used only for proportional scrollbar and offset clamping.
pub(super) fn page_height(page: SettingsPageId) -> f32 {
    let blocks: &[f32] = match page {
        SettingsPageId::AppearanceGeneral => {
            &[section(&[THEME_GRID_H, ROW_H, ROW_H, ROW_H, ROW_H, ROW_H])]
        }
        SettingsPageId::KeymapOverview => &[
            PRESET_H,
            PRESET_H,
            section(&[INFO_H, INFO_H, INFO_H, INFO_H, INFO_H, INFO_H, ROW_H]),
        ],
        SettingsPageId::EditorGeneral => &[section(&[ROW_H, ROW_H, ROW_H, ROW_H, ROW_H])],
        SettingsPageId::EditorFontTabs => &[section(&[ROW_H, ROW_H, ROW_H])],
        SettingsPageId::VersionControlGit => &[section(&[ROW_H, ROW_H, ROW_H])],
        SettingsPageId::LanguagesLsp => &[section(&[ROW_H, INFO_H, TEXT_H])],
        SettingsPageId::ToolsTerminal => &[section(&[ROW_H, ROW_H])],
        SettingsPageId::ToolsPluginsAbout => &[section(&[ROW_H]), section(&[INFO_H, INFO_H])],
    };
    stack(blocks)
}

fn section(children: &[f32]) -> f32 {
    let body: f32 = children.iter().sum();
    let gaps = (children.len() + 1) as f32 * GAP;
    SECTION_PAD + SECTION_TITLE_H + SECTION_SEP_H + body + gaps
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
    fn every_page_height_is_positive_and_keymap_page_overflows_small_viewport() {
        for page in SettingsPageId::ALL {
            assert!(page_height(page) > 0.0);
        }
        let small = content_viewport_height(Size::new(Px(480.0), Px(360.0)));
        assert!(page_height(SettingsPageId::AppearanceGeneral) > small);
        let tall = content_viewport_height(Size::new(Px(1280.0), Px(820.0)));
        assert!(page_height(SettingsPageId::AppearanceGeneral) <= tall);
    }
}
