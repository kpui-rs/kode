// @author kongweiguang
#![deny(unsafe_code)]

//! Width, height, margin-clamping, and accessible menu-label helpers for statusbar pickers.

use super::{
    ENCODING_OPTIONS, EOL_DISPLAY_LABELS, EOL_OPTIONS, INDENT_OPTIONS,
    LANGUAGE_PICKER_VISIBLE_ROWS, LANGUAGE_ROW_GAP_PX, PICKER_ROW_HEIGHT_PX,
    StatusbarPickerKind, StatusbarPickerState, language_options,
};
use crate::workbench_app::chrome::tokens::STATUS_PICKER_CARD_W_PX;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::{
    MAX_CODE_FONT_SIZE_PX, MIN_CODE_FONT_SIZE_PX, StatusItemId,
};

/// Horizontal padding applied to each side of the floating picker card.
pub(crate) const PICKER_CARD_PAD_X_PX: f32 = 8.0;
/// Border width applied to each side of the floating picker card.
const PICKER_CARD_BORDER_X_PX: f32 = 1.0;
/// Combined left+right card padding and border overhead inside the card width.
pub(crate) const PICKER_CARD_CHROME_X_PX: f32 =
    (PICKER_CARD_PAD_X_PX + PICKER_CARD_BORDER_X_PX) * 2.0;

/// Minimum left viewport clearance when clamping a picker on narrow windows.
pub(super) const PICKER_MARGIN_LEFT_PX: f32 = 8.0;
/// Reserved right viewport clearance so popovers never sit flush against the window edge.
pub(crate) const PICKER_MARGIN_RIGHT_PX: f32 = 12.0;
/// Floor width preventing degenerate zero-width cards on tiny test viewports.
const PICKER_MIN_VIEWPORT_CARD_W_PX: f32 = 120.0;
/// Default card width used before per-kind overrides and for compact pickers.
pub(crate) const PICKER_DEFAULT_CARD_W_PX: f32 = STATUS_PICKER_CARD_W_PX + 20.0;

/// Vertical gap reserved for the `26px` statusbar plus `6px` breathing margin above it.
const STATUSBAR_CLEARANCE_PX: f32 = 26.0 + 6.0;
/// Reference meta font size used when callers omit the active UI scale.
const DEFAULT_META_FONT_PX: f32 = 12.0;
/// Conservative ASCII glyph advance ratio (matching `6.5px` at `12px` meta font).
const ASCII_ADVANCE_RATIO: f32 = 6.5 / 12.0;
/// Conservative full-width / CJK glyph advance ratio (`12.0px` at `12px` meta font).
const WIDE_ADVANCE_RATIO: f32 = 1.0;

/// Footer hint displayed inside the EOL picker popover (English reference for width floor).
pub(crate) const EOL_FOOTER_HINT: &str = "Converts buffer line endings (save to write to disk)";
/// Chinese footer hint reference included in width calculation so switching locales never clips.
pub(crate) const EOL_FOOTER_HINT_ZH: &str = "转换缓冲区换行符（保存后写入磁盘）";
/// Left padding applied to the EOL footer row so it aligns with `picker_row` text (`8.0px`).
pub(crate) const EOL_FOOTER_PAD_X_PX: f32 = 8.0;
/// Footer hint displayed inside the Encoding picker in Reopen mode.
pub(crate) const ENCODING_REOPEN_HINT: &str = "Re-decodes file bytes from disk";
/// Footer hint displayed inside the Encoding picker in Save mode.
pub(crate) const ENCODING_SAVE_HINT: &str = "Re-encodes and saves file bytes to disk";

/// Estimates rendered text width conservatively for ASCII and wide/CJK glyphs at `meta_px`.
#[must_use]
pub(crate) fn estimated_picker_text_width(text: &str, meta_px: f32) -> f32 {
    let px = meta_px.max(10.0);
    text.chars().fold(0.0, |acc, ch| {
        let ratio = if ch.is_ascii() {
            ASCII_ADVANCE_RATIO
        } else {
            WIDE_ADVANCE_RATIO
        };
        acc + px * ratio
    })
}

/// Returns the accessible `SemanticRole::Menu` name for one statusbar picker kind.
#[must_use]
pub(crate) const fn picker_menu_a11y_label(kind: StatusbarPickerKind) -> &'static str {
    match kind {
        StatusbarPickerKind::CodeFontSize => "Font Size Menu",
        StatusbarPickerKind::Language => "Language Mode Menu",
        StatusbarPickerKind::Encoding => "Encoding Menu",
        StatusbarPickerKind::Eol => "Line Ending Menu",
        StatusbarPickerKind::Indent => "Indentation Menu",
        StatusbarPickerKind::LspStatus => "Language Server Status Menu",
        StatusbarPickerKind::VisibilityMenu => "Status Bar Items Menu",
    }
}

/// Returns the unclamped minimum card width needed to hold options and footer hints cleanly.
fn base_picker_card_width(
    kind: StatusbarPickerKind,
    state: &StatusbarPickerState,
    meta_px: f32,
) -> f32 {
    let scale = (meta_px / DEFAULT_META_FONT_PX).max(1.0);
    let chrome = PICKER_CARD_CHROME_X_PX;
    let floor = match kind {
        StatusbarPickerKind::Eol => {
            let mut widest = 296.0 * scale;
            let footer_chrome = chrome + EOL_FOOTER_PAD_X_PX * 2.0;
            widest = widest.max(estimated_picker_text_width(EOL_FOOTER_HINT, meta_px) + footer_chrome);
            widest =
                widest.max(estimated_picker_text_width(EOL_FOOTER_HINT_ZH, meta_px) + footer_chrome);
            let localized = tr("statusbar-eol-footer-hint");
            widest = widest.max(estimated_picker_text_width(&localized, meta_px) + footer_chrome);
            for label in EOL_DISPLAY_LABELS {
                // Account for the leading checkmark, space, and inner row horizontal padding.
                widest =
                    widest.max(estimated_picker_text_width(label, meta_px) + chrome + 32.0 * scale);
            }
            widest
        }
        StatusbarPickerKind::Encoding => {
            let mut widest = 308.0 * scale;
            for text in [
                ENCODING_REOPEN_HINT,
                ENCODING_SAVE_HINT,
                "Read-only preview; direct overwrite disabled",
                "Unsaved changes; please confirm first",
            ] {
                widest = widest.max(estimated_picker_text_width(text, meta_px) + chrome);
            }
            if state.encoding_lossy_warning {
                let warn = tr("statusbar-encoding-lossy-warning");
                widest = widest.max(estimated_picker_text_width(&warn, meta_px) + chrome);
            }
            if state.encoding_dirty_confirm {
                let confirm = tr("statusbar-encoding-dirty-confirm");
                widest = widest.max(estimated_picker_text_width(&confirm, meta_px) + chrome);
            }
            widest
        }
        StatusbarPickerKind::Indent | StatusbarPickerKind::CodeFontSize => {
            let mut widest = PICKER_DEFAULT_CARD_W_PX * scale;
            if kind == StatusbarPickerKind::Indent {
                for &(label, _, _) in &INDENT_OPTIONS {
                    widest = widest
                        .max(estimated_picker_text_width(label, meta_px) + chrome + 32.0 * scale);
                }
            }
            widest
        }
        StatusbarPickerKind::Language => PICKER_DEFAULT_CARD_W_PX * scale,
        StatusbarPickerKind::LspStatus | StatusbarPickerKind::VisibilityMenu => 240.0 * scale,
    };
    floor.ceil()
}

/// Computes the clamped picker card width at an explicit `meta_px` font size.
#[must_use]
pub(super) fn compute_picker_card_width_for_font(
    viewport_w: f32,
    kind: StatusbarPickerKind,
    state: &StatusbarPickerState,
    meta_px: f32,
) -> f32 {
    let max_w = (viewport_w - PICKER_MARGIN_LEFT_PX - PICKER_MARGIN_RIGHT_PX)
        .max(PICKER_MIN_VIEWPORT_CARD_W_PX);
    base_picker_card_width(kind, state, meta_px).min(max_w)
}

/// Computes the clamped picker card width using the default `12px` meta font size.
#[cfg(test)]
#[must_use]
pub(crate) fn compute_picker_card_width(
    viewport_w: f32,
    kind: StatusbarPickerKind,
    state: &StatusbarPickerState,
) -> f32 {
    compute_picker_card_width_for_font(viewport_w, kind, state, DEFAULT_META_FONT_PX)
}

/// Estimates popover height so it anchors flush above the `26px` statusbar without clipping.
fn estimate_picker_height(kind: StatusbarPickerKind, state: &StatusbarPickerState) -> f32 {
    let rows = match kind {
        StatusbarPickerKind::CodeFontSize => {
            usize::from(MAX_CODE_FONT_SIZE_PX.saturating_sub(MIN_CODE_FONT_SIZE_PX)) + 1
        }
        // One extra row reserves space for the byte-impact note under the options.
        StatusbarPickerKind::Eol => EOL_OPTIONS.len() + 1,
        StatusbarPickerKind::Encoding => {
            ENCODING_OPTIONS.len()
                + 3
                + if state.encoding_dirty_confirm || state.encoding_lossy_warning {
                    2
                } else {
                    0
                }
        }
        StatusbarPickerKind::Indent => INDENT_OPTIONS.len(),
        StatusbarPickerKind::Language => {
            language_options().len().min(LANGUAGE_PICKER_VISIBLE_ROWS)
        }
        StatusbarPickerKind::LspStatus => 2,
        StatusbarPickerKind::VisibilityMenu => StatusItemId::ALL.len() + 1,
    };
    let pitch = PICKER_ROW_HEIGHT_PX + LANGUAGE_ROW_GAP_PX;
    (rows as f32 * pitch + 14.0).min(360.0)
}

/// Computes clamped `(x, y, card_w, est_h)` positioning the picker cleanly above the statusbar
/// with a `>= 12px` right margin from `viewport_w`.
#[must_use]
pub(crate) fn compute_picker_origin_for_font(
    viewport_w: f32,
    viewport_h: f32,
    kind: StatusbarPickerKind,
    state: &StatusbarPickerState,
    meta_px: f32,
) -> (f32, f32, f32, f32) {
    let card_w = compute_picker_card_width_for_font(viewport_w, kind, state, meta_px);
    let est_h = estimate_picker_height(kind, state);
    let x = (viewport_w - card_w - PICKER_MARGIN_RIGHT_PX).max(PICKER_MARGIN_LEFT_PX);
    let y = (viewport_h - STATUSBAR_CLEARANCE_PX - est_h).max(8.0);
    (x, y, card_w, est_h)
}

/// Computes the clamped top-left anchor `(x, y)` and estimated height at default meta font size.
#[cfg(test)]
#[must_use]
pub(crate) fn compute_picker_origin(
    viewport_w: f32,
    viewport_h: f32,
    kind: StatusbarPickerKind,
    state: &StatusbarPickerState,
) -> (f32, f32, f32) {
    let (x, y, _card_w, est_h) =
        compute_picker_origin_for_font(viewport_w, viewport_h, kind, state, DEFAULT_META_FONT_PX);
    (x, y, est_h)
}
