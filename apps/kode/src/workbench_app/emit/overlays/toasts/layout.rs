// @author kongweiguang
#![deny(unsafe_code)]

//! Toast stack and Notifications drawer geometry shared by emission and hit tests.

use crate::workbench_app::chrome::tokens::{
    NOTIFICATION_DRAWER_WIDTH_PX as DRAWER_WIDTH_PX, STATUS_HEIGHT, STRIPE_W, TOAST_WIDTH_PX,
    TOP_BAR,
};
use crate::workbench_app::font_metrics::{
    text_width_px, truncate_prefix_with_ellipsis, ui_char_width_px,
};
use crate::workbench_app::services::notifications::NotificationItem;

/// Stack gap matching `settings.grid_col` (`s6` spacing token).
pub(crate) const TOAST_GAP_PX: f32 = 6.0;
pub(crate) const TOAST_MARGIN_PX: f32 = 12.0;
pub(crate) const TOAST_MIN_WIDTH_PX: f32 = 220.0;
pub(crate) const TOAST_PAD_X_PX: f32 = 24.0;
pub(crate) const TOAST_PAD_Y_PX: f32 = 20.0;
pub(crate) const TOAST_ROW_GAP_PX: f32 = 8.0;
pub(crate) const TOAST_ICON_PX: f32 = 16.0;
pub(crate) const TOAST_CLOSE_PX: f32 = 26.0;
pub(crate) const MAX_TOAST_BODY_LINES: usize = 3;
/// Horizontal distance reserved from the right window edge to clear the tool rail icons.
pub(crate) const TOAST_RIGHT_INSET_PX: f32 = STRIPE_W + TOAST_MARGIN_PX;
/// Vertical distance reserved from the bottom window edge to clear the status bar.
pub(crate) const TOAST_BOTTOM_INSET_PX: f32 = STATUS_HEIGHT + TOAST_MARGIN_PX;
const TOAST_TITLE_H_PX: f32 = 18.0;
const TOAST_BODY_H_PX: f32 = 18.0;
const TOAST_LINE_GAP_PX: f32 = 2.0;
const TOAST_PROGRESS_H_PX: f32 = 16.0;
const TOAST_ACTION_H_PX: f32 = 27.0;
const TOAST_OVERFLOW_H_PX: f32 = 18.0;

/// Drawer shell constants mirrored by `notification_drawer_layout` for deterministic hit tests.
const DRAWER_MARGIN_RIGHT_PX: f32 = STRIPE_W + 2.0;
const DRAWER_TOP_PX: f32 = TOP_BAR + 2.0;
const DRAWER_PAD_PX: f32 = 6.0;
const DRAWER_HEADER_H_PX: f32 = 38.0;
const DRAWER_TOOLBAR_H_PX: f32 = 27.0;
const DRAWER_GAP_PX: f32 = 2.0;
const DRAWER_DIVIDER_H_PX: f32 = 1.0;
pub(crate) const DRAWER_ROW_H_PX: f32 = 64.0;
const DRAWER_CHROME_H_PX: f32 = DRAWER_PAD_PX
    + DRAWER_HEADER_H_PX
    + DRAWER_GAP_PX
    + DRAWER_TOOLBAR_H_PX
    + DRAWER_GAP_PX
    + DRAWER_DIVIDER_H_PX
    + DRAWER_GAP_PX;

/// Computed floating Toast stack rectangle used by emission and hit tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ToastStackLayout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Computed Notifications drawer rectangle and anchored section offsets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NotificationDrawerLayout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) header_y: f32,
    pub(crate) toolbar_y: f32,
    pub(crate) list_y: f32,
    pub(crate) list_height: f32,
}

/// Returns the horizontal text budget inside one Toast card after icon, close button, and padding.
pub(crate) fn toast_content_width(card_width: f32) -> f32 {
    (card_width - TOAST_PAD_X_PX - 2.0 * TOAST_ROW_GAP_PX - TOAST_ICON_PX - TOAST_CLOSE_PX)
        .max(40.0)
}

/// Computes the target Toast card width for a given viewport width while clearing the right rail.
fn toast_card_width(viewport_w: f32) -> f32 {
    let available_w = (viewport_w - TOAST_RIGHT_INSET_PX - TOAST_MARGIN_PX).max(120.0);
    available_w.clamp(TOAST_MIN_WIDTH_PX.min(available_w), TOAST_WIDTH_PX)
}

/// Wraps Toast body text on word boundaries up to `max_lines`, eliding only the final line.
///
/// Hard-splitting words happens only when a single token (such as a long path or URL) exceeds
/// `max_px`, keeping routine diagnostic summaries readable without mid-word truncation.
pub(crate) fn wrap_toast_body(
    text: &str,
    max_px: f32,
    font_px: f32,
    max_lines: usize,
) -> Vec<String> {
    if text.trim().is_empty() || max_lines == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for raw_line in text.split('\n') {
        wrap_single_paragraph(raw_line.trim(), max_px, font_px, &mut lines);
    }
    if lines.len() <= max_lines {
        return lines;
    }
    let mut kept: Vec<String> = lines.drain(..max_lines - 1).collect();
    let remainder = lines.join(" ");
    kept.push(truncate_prefix_with_ellipsis(&remainder, max_px, font_px));
    kept
}

/// Appends wrapped segments for one paragraph without losing long unbroken tokens.
fn wrap_single_paragraph(paragraph: &str, max_px: f32, font_px: f32, out: &mut Vec<String>) {
    if paragraph.is_empty() {
        return;
    }
    let mut current = String::new();
    for word in paragraph.split_whitespace() {
        if current.is_empty() {
            push_word_or_chunks(word, max_px, font_px, &mut current, out);
            continue;
        }
        let candidate = format!("{current} {word}");
        if text_width_px(&candidate, font_px) <= max_px {
            current = candidate;
        } else {
            out.push(std::mem::take(&mut current));
            push_word_or_chunks(word, max_px, font_px, &mut current, out);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
}

/// Places `word` into `current`, splitting by character width only if it exceeds one line.
fn push_word_or_chunks(
    word: &str,
    max_px: f32,
    font_px: f32,
    current: &mut String,
    out: &mut Vec<String>,
) {
    if text_width_px(word, font_px) <= max_px {
        current.push_str(word);
        return;
    }
    let mut chunk = String::new();
    let mut used = 0.0_f32;
    for ch in word.chars() {
        let ch_w = ui_char_width_px(font_px, ch.is_ascii());
        if !chunk.is_empty() && used + ch_w > max_px {
            out.push(std::mem::take(&mut chunk));
            used = 0.0;
        }
        chunk.push(ch);
        used += ch_w;
    }
    *current = chunk;
}

/// Estimates one Toast card height from the same padding, wrapped line count, and gap metrics.
fn toast_card_height(item: &NotificationItem, card_width: f32) -> f32 {
    let body_font = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let body_lines = wrap_toast_body(
        &item.body,
        toast_content_width(card_width),
        body_font,
        MAX_TOAST_BODY_LINES,
    );
    let mut height = TOAST_PAD_Y_PX + TOAST_TITLE_H_PX;
    if !body_lines.is_empty() {
        let count = body_lines.len() as f32;
        height += count * (TOAST_LINE_GAP_PX + TOAST_BODY_H_PX);
    }
    if item.progress.is_some() {
        height += TOAST_LINE_GAP_PX + TOAST_PROGRESS_H_PX;
    }
    if !item.actions.is_empty() {
        height += TOAST_LINE_GAP_PX + TOAST_ACTION_H_PX;
    }
    height
}

/// Computes the fixed window bottom-right Toast stack rectangle above the status bar.
///
/// The bottom and right edges always clear the status bar and right tool rail by `12px`,
/// independent of bottom dock visibility or height, so notifications overlay the editor or
/// Terminal/Git Log cleanly without jumping.
pub(crate) fn toast_stack_layout(
    viewport_w: f32,
    viewport_h: f32,
    items: &[&NotificationItem],
    has_overflow: bool,
) -> ToastStackLayout {
    let width = toast_card_width(viewport_w);
    let mut height = 0.0_f32;
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            height += TOAST_GAP_PX;
        }
        height += toast_card_height(item, width);
    }
    if has_overflow {
        if !items.is_empty() {
            height += TOAST_GAP_PX;
        }
        height += TOAST_OVERFLOW_H_PX;
    }
    let x = (viewport_w - TOAST_RIGHT_INSET_PX - width).max(TOAST_MARGIN_PX);
    let top = TOP_BAR + 8.0;
    let bottom_edge = (viewport_h - TOAST_BOTTOM_INSET_PX).max(top + height);
    let y = (bottom_edge - height).max(top);
    ToastStackLayout {
        x,
        y,
        width,
        height,
    }
}

/// Computes the top-right Notifications drawer geometry with a top-anchored toolbar and list.
pub(crate) fn notification_drawer_layout(
    viewport_w: f32,
    viewport_h: f32,
) -> NotificationDrawerLayout {
    let available_w = (viewport_w - DRAWER_MARGIN_RIGHT_PX - 12.0).max(180.0);
    let width = DRAWER_WIDTH_PX.min(available_w);
    let x = (viewport_w - DRAWER_MARGIN_RIGHT_PX - width).max(12.0);
    let y = DRAWER_TOP_PX;
    let height = (viewport_h - y - STATUS_HEIGHT - 8.0).max(180.0);
    let header_y = y + DRAWER_PAD_PX;
    let toolbar_y = header_y + DRAWER_HEADER_H_PX + DRAWER_GAP_PX;
    let list_y = y + DRAWER_CHROME_H_PX;
    let list_height = (height - DRAWER_CHROME_H_PX - DRAWER_PAD_PX).max(0.0);
    NotificationDrawerLayout {
        x,
        y,
        width,
        height,
        header_y,
        toolbar_y,
        list_y,
        list_height,
    }
}

/// Computes the maximum history rows that fit inside `list_height`.
pub(crate) fn max_history_rows(list_height: f32) -> usize {
    ((list_height / DRAWER_ROW_H_PX).floor() as usize).max(1)
}
