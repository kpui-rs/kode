// @author kongweiguang
#![deny(unsafe_code)]

//! Pure editor visual decoration helpers (`WP-P7-A-EDIT`):
//! - Indent guide column offsets aligned to `tab_width`
//! - Selection-only whitespace dots (`·`, matching Winc `#685`)
//! - Configurable column ruler offsets in logical pixels
//! - Cyclic rainbow bracket depth -> theme `StyleId` mapping

use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use super::folding_minimap::IndentGuide;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::emit::common::RenderContext;

/// Middle-dot glyph rendered for spaces inside active selections (`·`, U+00B7).
pub(crate) const SELECTION_SPACE_DOT: char = '\u{00B7}';
/// Default subtle right-arrow marker for tabs inside active selections (`→`, U+2192).
pub(crate) const SELECTION_TAB_GLYPH: char = '\u{2192}';

/// Returns zero-based visual columns where vertical indent guides should be drawn for `line`.
#[allow(dead_code, reason = "Consumed by editor indent-guide overlay layer")]
pub(crate) fn compute_indent_guide_cols(line: &str, tab_width: usize) -> Vec<usize> {
    let tw = tab_width.max(1);
    let mut cols = 0_usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += tw - (cols % tw),
            _ => break,
        }
    }
    let levels = cols / tw;
    (1..=levels).map(|lvl| lvl * tw).collect()
}

/// Converts spaces inside `selected_ranges` (byte offsets relative to `line`) into middle dots `·`
/// while leaving unselected whitespace untouched (matching Winc's selection-only markers).
///
/// Preserves exact UTF-8 byte lengths? Note: `'·'` is 2 bytes vs `' '` 1 byte, so callers that
/// need byte-aligned syntax/highlight spans should remap using [`remap_byte_for_whitespace_dots`].
pub(crate) fn format_selection_whitespace_dots(
    line: &str,
    selected_ranges: &[(usize, usize)],
) -> String {
    if selected_ranges.is_empty() || (!line.contains(' ') && !line.contains('\t')) {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() + 16);
    for (byte_idx, ch) in line.char_indices() {
        let inside = selected_ranges
            .iter()
            .any(|&(s, e)| byte_idx >= s && byte_idx < e);
        if inside && ch == ' ' {
            out.push(SELECTION_SPACE_DOT);
        } else if inside && ch == '\t' {
            out.push(SELECTION_TAB_GLYPH);
        } else {
            out.push(ch);
        }
    }
    out
}

/// Maps a source byte offset inside `line` onto the corresponding byte offset in the dot-rendered string.
#[allow(
    dead_code,
    reason = "Used by callers remapping highlight spans onto dot-rendered selected lines"
)]
pub(crate) fn remap_byte_for_whitespace_dots(
    line: &str,
    src_byte: usize,
    selected_ranges: &[(usize, usize)],
) -> usize {
    let clamped = src_byte.min(line.len());
    let mut dst = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if byte_idx >= clamped {
            break;
        }
        let inside = selected_ranges
            .iter()
            .any(|&(s, e)| byte_idx >= s && byte_idx < e);
        if inside && ch == ' ' {
            dst += SELECTION_SPACE_DOT.len_utf8();
        } else if inside && ch == '\t' {
            dst += SELECTION_TAB_GLYPH.len_utf8();
        } else {
            dst += ch.len_utf8();
        }
    }
    dst
}

/// Maps a byte offset in a dot-rendered selected line back onto the original source byte offset.
///
/// Exact inverse of [`remap_byte_for_whitespace_dots`], preventing `+1`/`+2` byte drift when
/// clicking or dragging inside selected spaces (`·`, 2B) or tabs (`→`, 3B).
pub(crate) fn unmap_byte_from_whitespace_dots(
    line: &str,
    disp_byte: usize,
    selected_ranges: &[(usize, usize)],
) -> usize {
    if selected_ranges.is_empty() || (!line.contains(' ') && !line.contains('\t')) {
        return disp_byte.min(line.len());
    }
    let mut dst = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if dst >= disp_byte {
            return byte_idx;
        }
        let inside = selected_ranges
            .iter()
            .any(|&(s, e)| byte_idx >= s && byte_idx < e);
        let width = if inside && ch == ' ' {
            SELECTION_SPACE_DOT.len_utf8()
        } else if inside && ch == '\t' {
            SELECTION_TAB_GLYPH.len_utf8()
        } else {
            ch.len_utf8()
        };
        if disp_byte < dst + width {
            return byte_idx;
        }
        dst += width;
    }
    line.len()
}

/// Computes quantized, deduplicated pixel Y offsets for Find matches on the scrollbar track (`FR-06`).
#[cfg(test)]
#[must_use]
pub(crate) fn find_tick_offsets_px(
    match_lines_1based: &[u64],
    total_lines: usize,
    track_height_px: f32,
    max_ticks: usize,
) -> Vec<f32> {
    if match_lines_1based.is_empty()
        || total_lines == 0
        || !track_height_px.is_finite()
        || track_height_px <= 0.0
        || max_ticks == 0
    {
        return Vec::new();
    }
    let cap = max_ticks.min(64);
    let denom = total_lines.max(1) as f32;
    let mut out: Vec<f32> = Vec::with_capacity(match_lines_1based.len().min(cap));
    for &ln in match_lines_1based {
        if out.len() >= cap {
            break;
        }
        let ratio = ((ln.saturating_sub(1) as f32) / denom).clamp(0.0, 1.0);
        let y = (ratio * (track_height_px - 2.0).max(0.0)).round();
        if out.last().copied() != Some(y) {
            out.push(y);
        }
    }
    out
}

/// Computes horizontal pixel offsets for configured vertical column rulers (e.g. `[80, 120]`).
pub(crate) fn ruler_offsets_px(rulers: &[u16], cell_width_px: f32) -> Vec<f32> {
    if !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return Vec::new();
    }
    rulers
        .iter()
        .filter(|&&col| col > 0)
        .map(|&col| f32::from(col) * cell_width_px)
        .collect()
}

/// Emits out-of-flow 1px vertical indent guide hairlines aligned to monospace columns (`TX-09`).
pub(crate) fn emit_row_indent_guides(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent_node: NodeKey,
    guides: &[IndentGuide],
    scroll_col: usize,
    cell_width_px: f32,
) {
    if guides.is_empty() || !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return;
    }
    let row_h = context.editor_font_tier.row_height_px.max(12.0);
    // Align with `code_layer` left padding (`sp.s6() = 6.0px`).
    let code_pad_left = 6.0_f32;
    let mut emitted = 0_usize;
    for guide in guides {
        if emitted >= 16 || guide.column < scroll_col {
            continue;
        }
        let x = code_pad_left + (guide.column - scroll_col) as f32 * cell_width_px;
        let style = if guide.active {
            context.styles.shell.editor.indent_guide_active
        } else {
            context.styles.shell.editor.indent_guide
        };
        writer.begin_container(parent_node.child(100 + emitted as u64), style);
        let _ = Anchored::apply_box(writer, x, 0.0, 1.0, row_h);
        writer.end();
        emitted += 1;
    }
}

/// Emits the subtle 1px 80-column vertical ruler hairline across the editor surface (`TX-09`).
///
/// Clips the ruler against `max_width_px` (when positive, e.g. split editor panes) so the
/// hairline never extends past the pane edge into the scrollbar or adjacent preview column.
pub(crate) fn emit_column_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    surface_node: NodeKey,
    surface_height_px: f32,
    scroll_col: usize,
    cell_width_px: f32,
    max_width_px: f32,
) {
    if !context.view.has_active_document
        || context.view.editor_error.is_some()
        || !surface_height_px.is_finite()
        || surface_height_px <= 0.0
    {
        return;
    }
    // Gutter width follows the active document digit bucket; `code_layer` adds 6px left padding.
    let origin_x =
        super::guides::gutter_width_px(context.view.editor_total_lines, cell_width_px) + 6.0;
    let scroll_px = scroll_col as f32 * cell_width_px;
    for (idx, offset) in ruler_offsets_px(&[80], cell_width_px)
        .into_iter()
        .enumerate()
    {
        let x = origin_x + offset - scroll_px;
        if x <= origin_x || (max_width_px > 0.0 && x >= max_width_px - 14.0) {
            continue;
        }
        writer.begin_container(
            surface_node.child(95 + idx as u64),
            context.styles.shell.editor.column_ruler,
        );
        let _ = Anchored::apply_box(writer, x, 0.0, 1.0, surface_height_px);
        writer.end();
    }
}

/// Maps a cyclic rainbow bracket nesting depth (`0..6`) onto theme-driven syntax `StyleId`s.
#[allow(
    dead_code,
    reason = "Consumed by syntax/bracket colorizer pass for EX-A04 rainbow brackets"
)]
pub(crate) const fn rainbow_bracket_style(syntax: &SyntaxStyles, depth: u8) -> StyleId {
    match depth % 6 {
        0 => syntax.type_,
        1 => syntax.function,
        2 => syntax.number,
        3 => syntax.keyword,
        4 => syntax.string,
        _ => syntax.attribute,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indent_guide_cols_track_spaces_and_tabs() {
        assert_eq!(
            compute_indent_guide_cols("let x = 1;", 4),
            Vec::<usize>::new()
        );
        assert_eq!(compute_indent_guide_cols("    let x = 1;", 4), vec![4]);
        assert_eq!(
            compute_indent_guide_cols("        let x = 1;", 4),
            vec![4, 8]
        );
        assert_eq!(compute_indent_guide_cols("\t  let x = 1;", 4), vec![4]);
    }

    #[test]
    fn selection_whitespace_dots_mark_only_selected_spaces() {
        let line = "    let a = 1;  ";
        let rendered = format_selection_whitespace_dots(line, &[(2, 8)]);
        assert_eq!(rendered, "  \u{00B7}\u{00B7}let\u{00B7}a = 1;  ");
        assert_eq!(remap_byte_for_whitespace_dots(line, 4, &[(2, 8)]), 6);
        // Verify exact inverse mapping across every source char boundary (incl. tab + UTF-8).
        let mixed = "\t  héllo world";
        let sel = [(0, 9)];
        for (src_b, _) in mixed.char_indices() {
            let disp_b = remap_byte_for_whitespace_dots(mixed, src_b, &sel);
            assert_eq!(unmap_byte_from_whitespace_dots(mixed, disp_b, &sel), src_b);
        }
        assert_eq!(ruler_offsets_px(&[0, 80, 120], 7.5), vec![600.0, 900.0]);
        assert_eq!(
            find_tick_offsets_px(&[1, 51, 100], 100, 202.0, 64),
            vec![0.0, 100.0, 198.0]
        );
        assert!(find_tick_offsets_px(&[1], 0, 200.0, 64).is_empty());
    }
}
