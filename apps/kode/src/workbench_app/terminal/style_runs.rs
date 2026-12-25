// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded per-row ANSI style runs aligned strictly to UTF-8 byte offsets of decoded text.

use kode_terminal::{
    GridDelta, TERM_ATTR_BOLD, TERM_ATTR_INVERSE, TERM_ATTR_ITALIC, TERM_ATTR_UNDERLINE,
    TERM_ATTR_WIDE_SPACER, TermCell,
};

use super::palette::{
    BG_DEFAULT, DEFAULT_FG_RGBA, DEFAULT_MIN_CONTRAST_RATIO, quantize_bg_rgba, quantize_fg_rgba,
};
use super::truecolor::resolve_truecolor_rgba;

/// High-bit tag identifying an interned grapheme-cluster reference inside `TermCell`.
const CLUSTER_TAG_BIT: u32 = 0x8000_0000; // TOKEN-ALLOW: cell bitmask tag, not a color

/// Packed style flag: bold text.
pub(crate) const STYLE_FLAG_BOLD: u8 = 1 << 0;
/// Packed style flag: italic text.
pub(crate) const STYLE_FLAG_ITALIC: u8 = 1 << 1;
/// Packed style flag: underline decoration.
pub(crate) const STYLE_FLAG_UNDERLINE: u8 = 1 << 2;
/// Packed style flag: inverse foreground/background attributes resolved.
pub(crate) const STYLE_FLAG_INVERSE: u8 = 1 << 3;
/// Packed style flag: cell carries an `OSC 8` hyperlink reference tag.
pub(crate) const STYLE_FLAG_HYPERLINK: u8 = 1 << 4;

/// One contiguous, UTF-8-aligned ANSI style run preserving lossless 24-bit `TrueColor` RGBA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnsiStyleRun {
    pub(crate) start_byte: u32,
    pub(crate) end_byte: u32,
    pub(crate) fg_idx: u8,
    pub(crate) bg_idx: u8,
    pub(crate) fg_rgba: u32,
    pub(crate) bg_rgba: u32,
    pub(crate) hyperlink_tag: u16,
    pub(crate) flags: u8,
}

impl AnsiStyleRun {
    /// Returns whether this run carries no foreground, background, link, or attribute override.
    #[inline]
    pub(crate) const fn is_plain(self) -> bool {
        self.fg_idx == 0
            && self.bg_idx == BG_DEFAULT
            && self.fg_rgba == DEFAULT_FG_RGBA
            && (self.bg_rgba & 0xFF) == 0
            && self.hyperlink_tag == 0
            && self.flags == 0
    }
}

/// Decodes one row of 16-byte `TermCell` slots into text and aligned bounded ANSI style runs.
///
/// Trailing ASCII spaces are trimmed and style runs are clipped to the trimmed byte length so
/// `start_byte`/`end_byte` never drift past decoded text or split a multi-byte UTF-8 sequence.
pub(crate) fn decode_row_cells_styled(
    cells: &[TermCell],
    delta: &GridDelta,
) -> (String, Vec<AnsiStyleRun>) {
    let mut text = String::with_capacity(cells.len());
    let mut runs: Vec<AnsiStyleRun> = Vec::new();

    for cell in cells {
        if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
            continue;
        }
        let start = text.len();
        if cell.scalar_or_cluster_id & CLUSTER_TAG_BIT != 0 {
            if let Some(cluster) = delta.grapheme_text(cell) {
                text.push_str(cluster);
            } else {
                text.push(' ');
            }
        } else if cell.scalar_or_cluster_id == 0 {
            text.push(' ');
        } else {
            text.push(char::from_u32(cell.scalar_or_cluster_id).unwrap_or(' '));
        }
        let end = text.len();
        if end == start {
            continue;
        }

        let (fg_idx, bg_idx, fg_rgba, bg_rgba, flags) = resolve_cell_style(cell);
        let hyperlink_tag = if cell.scalar_or_cluster_id & CLUSTER_TAG_BIT != 0 {
            0
        } else {
            cell.hyperlink_or_cluster_tag
        };
        let (Ok(start_byte), Ok(end_byte)) = (u32::try_from(start), u32::try_from(end)) else {
            continue;
        };
        if fg_idx == 0
            && bg_idx == BG_DEFAULT
            && fg_rgba == DEFAULT_FG_RGBA
            && (bg_rgba & 0xFF) == 0
            && hyperlink_tag == 0
            && flags == 0
        {
            continue;
        }
        if let Some(last) = runs.last_mut()
            && last.end_byte == start_byte
            && last.fg_idx == fg_idx
            && last.bg_idx == bg_idx
            && last.fg_rgba == fg_rgba
            && last.bg_rgba == bg_rgba
            && last.hyperlink_tag == hyperlink_tag
            && last.flags == flags
        {
            last.end_byte = end_byte;
        } else {
            runs.push(AnsiStyleRun {
                start_byte,
                end_byte,
                fg_idx,
                bg_idx,
                fg_rgba,
                bg_rgba,
                hyperlink_tag,
                flags,
            });
        }
    }

    while text.ends_with(' ') {
        text.pop();
    }
    clip_runs_to_len(&mut runs, &text);
    (text, runs)
}

/// Converts a cell's raw RGBA + attribute flags into WCAG-guarded `TrueColor` and palette indices.
fn resolve_cell_style(cell: &TermCell) -> (u8, u8, u32, u32, u8) {
    let bold = cell.attr_flags & TERM_ATTR_BOLD != 0;
    let inverse = cell.attr_flags & TERM_ATTR_INVERSE != 0;
    let mut flags = 0_u8;
    if bold {
        flags |= STYLE_FLAG_BOLD;
    }
    if cell.attr_flags & TERM_ATTR_ITALIC != 0 {
        flags |= STYLE_FLAG_ITALIC;
    }
    if cell.attr_flags & TERM_ATTR_UNDERLINE != 0 {
        flags |= STYLE_FLAG_UNDERLINE;
    }
    if inverse {
        flags |= STYLE_FLAG_INVERSE;
    }
    if cell.scalar_or_cluster_id & CLUSTER_TAG_BIT == 0 && cell.hyperlink_or_cluster_tag != 0 {
        flags |= STYLE_FLAG_HYPERLINK;
    }

    let (raw_fg, raw_bg) = if inverse {
        // When inverse is active, swap fg/bg; transparent default bg becomes a solid ANSI fg band.
        let effective_fg = if cell.bg_rgba & 0xFF == 0 {
            0x0000_00FF // TOKEN-ALLOW: VT100 inverse-video opaque black fallback
        } else {
            cell.bg_rgba
        };
        let effective_bg = if cell.fg_rgba & 0xFF == 0 {
            DEFAULT_FG_RGBA
        } else {
            cell.fg_rgba
        };
        (effective_fg, effective_bg)
    } else {
        (cell.fg_rgba, cell.bg_rgba)
    };

    // Preserve exact 24-bit RGBA with WCAG >= 3.0 contrast guard against opaque backgrounds.
    // Quantize legacy AnsiPalette indices from raw colors so canonical ANSI slots stay exact
    // (theme_fg_colors already applies WCAG >= 3.0 to the registered StyleId table).
    let guard_bg = if raw_bg & 0xFF == 0 {
        0x1E1F_22FF // TOKEN-ALLOW: default dark terminal contrast guard background
    } else {
        raw_bg
    };
    let (safe_fg, safe_bg) = resolve_truecolor_rgba(raw_fg, guard_bg, DEFAULT_MIN_CONTRAST_RATIO);
    let effective_bg = if raw_bg & 0xFF == 0 { raw_bg } else { safe_bg };
    let fg_idx = quantize_fg_rgba(raw_fg, bold);
    let bg_idx = quantize_bg_rgba(raw_bg);
    (fg_idx, bg_idx, safe_fg, effective_bg, flags)
}

/// Clips or drops runs extending past `text.len()` and verifies UTF-8 char boundaries.
fn clip_runs_to_len(runs: &mut Vec<AnsiStyleRun>, text: &str) {
    let max_len = u32::try_from(text.len()).unwrap_or(u32::MAX);
    runs.retain_mut(|run| {
        if run.is_plain() || run.start_byte >= max_len {
            return false;
        }
        run.end_byte = run.end_byte.min(max_len);
        if run.end_byte <= run.start_byte {
            return false;
        }
        let start = run.start_byte as usize;
        let end = run.end_byte as usize;
        text.is_char_boundary(start) && text.is_char_boundary(end)
    });
}
