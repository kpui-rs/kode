// @author kongweiguang

//! Explorer row label fitting (compact-chain middle ellipsis) and faint indent guides.
//!
//! Single-child directory chains are shown on one row as `a / b / c`. When the joined text is
//! wider than the available space the middle segments fold into `…` (`\u{2026}`), always keeping
//! the head and tail segments so a name is never hard-clipped mid-word. Non-leaf segments and `/`
//! separators dim subtly to preserve visual hierarchy. The untouched full path is returned
//! for the row's accessibility/tooltip name.

use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextPaintSpan};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use crate::theme::metrics::{TREE_INDENT, TREE_ROW as ROW_HEIGHT_PX};
use crate::workbench_app::chrome::tokens::{
    CONTROL_GAP, FILE_ICON_GRID_PX, INDENT_RAIL_WIDTH_PX, INDENT_SPACER_WIDTH_PX, font_scale,
    spacing,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::scrollbar;
use crate::workbench_app::font_metrics::ui_char_width_px;

/// Unicode ellipsis used to collapse middle segments in compact folder chains.
const CHAIN_FOLD: &str = "\u{2026}";
/// Joined separator around compact folder chain segments.
const CHAIN_SEP: &str = " / ";
/// Horizontal pill inset on each side of an Explorer row.
pub(super) const ROW_PILL_INSET_X_PX: f32 = 8.0;
/// Maximum indentation levels rendered before the guide rail clamps to keep rows compact.
const MAX_INDENT_DEPTH: u16 = 12;

/// Splits a compacted `a/b/c` label into its non-empty path segments.
#[must_use]
pub(super) fn chain_segments(label: &str) -> Vec<&str> {
    label
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// Builds the visible label for a compacted directory chain and the untouched full path.
///
/// A single-child chain such as `src/main/java` is rendered with ` / ` separators. When the joined
/// text is wider than `budget_px`, middle segments fold into `...` while the head and tail segments
/// are always preserved. A plain filename that overflows is right-truncated with an ellipsis. The
/// second return value is the full unelided path used by the hover tooltip and accessibility name.
#[must_use]
pub(crate) fn fit_chain_label(
    label: &str,
    budget_px: f32,
    measure: impl Fn(&str) -> f32,
) -> (String, String) {
    let segments = chain_segments(label);
    if segments.is_empty() {
        return (String::new(), String::new());
    }
    let full = segments.join(CHAIN_SEP);
    if segments.len() == 1 {
        let name = segments[0];
        if measure(name) <= budget_px {
            return (name.to_string(), name.to_string());
        }
        return (truncate_token(name, budget_px, &measure), name.to_string());
    }
    if measure(&full) <= budget_px {
        return (full.clone(), full);
    }
    let head = segments[0];
    let mut tail: Vec<&str> = Vec::new();
    for segment in segments[1..].iter().rev() {
        let mut candidate_tail: Vec<&str> = vec![segment];
        candidate_tail.extend(tail.iter().copied());
        let candidate = format!("{head}{CHAIN_SEP}{CHAIN_FOLD}{CHAIN_SEP}{}", candidate_tail.join(CHAIN_SEP));
        if measure(&candidate) <= budget_px {
            tail = candidate_tail;
        } else {
            break;
        }
    }
    let last = segments[segments.len() - 1];
    if tail.is_empty() {
        tail.push(last);
    }
    let display = format!("{head}{CHAIN_SEP}{CHAIN_FOLD}{CHAIN_SEP}{}", tail.join(CHAIN_SEP));
    (display, full)
}

/// Builds contiguous UTF-8 paint spans for compact folder chains: dimmed `/` separators,
/// dimmed non-leaf segments, and full-strength leaf segment.
pub(super) fn build_chain_text_spans(
    text: &str,
    leaf_style: StyleId,
    segment_style: StyleId,
    sep_style: StyleId,
) -> Vec<TextPaintSpan> {
    if !text.contains(CHAIN_SEP) {
        return Vec::new();
    }
    let parts: Vec<&str> = text.split(CHAIN_SEP).collect();
    let mut spans = Vec::with_capacity(parts.len() * 2);
    let mut cursor = 0_u32;
    let sep_len = CHAIN_SEP.len() as u32;
    for (idx, part) in parts.iter().enumerate() {
        let len = part.len() as u32;
        if len > 0 {
            let is_leaf = idx + 1 == parts.len();
            let style = if *part == CHAIN_FOLD {
                sep_style
            } else if is_leaf {
                leaf_style
            } else {
                segment_style
            };
            spans.push(TextPaintSpan::new(cursor, cursor + len, style));
            cursor += len;
        }
        if idx + 1 < parts.len() {
            spans.push(TextPaintSpan::new(cursor, cursor + sep_len, sep_style));
            cursor += sep_len;
        }
    }
    spans
}

/// Emits an Explorer row label, dimming separators and non-leaf segments on compact folder chains.
///
/// Uses `explorer_git_ignored` (`base` size) for dimmed `/` and `…` spans so every glyph in the
/// chain sits on the exact same font size and vertical baseline as clean filenames. On dark
/// selected rows, all spans stay crisp white so contrast never dips below WCAG AA.
pub(super) fn emit_row_label(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    text: &str,
    leaf_style: StyleId,
    selected_dark: bool,
) {
    if selected_dark {
        writer.text_styled(node, leaf_style, text);
        return;
    }
    let spans = build_chain_text_spans(
        text,
        leaf_style,
        context.styles.text.muted,
        context.styles.text.explorer_git_ignored,
    );
    if spans.is_empty() {
        writer.text_styled(node, leaf_style, text);
    } else {
        writer.text_spans(node, text, &spans, leaf_style);
    }
}

/// Right-truncates a single oversized filename token so it fits `budget_px` with a `…` suffix.
fn truncate_token(token: &str, budget_px: f32, measure: &impl Fn(&str) -> f32) -> String {
    if measure("…") >= budget_px {
        return "…".to_string();
    }
    let mut kept = String::new();
    for ch in token.chars() {
        let mut probe = kept.clone();
        probe.push(ch);
        probe.push('…');
        if measure(&probe) > budget_px {
            break;
        }
        kept.push(ch);
    }
    kept.push('…');
    kept
}

/// Estimates proportional UI text width without underestimating uppercase filenames.
///
/// `ui_char_width_px` calibrates on lowercase `"abcdefghij"`, which underestimates all-caps
/// filenames like `02-LAYOUT-AND-VIRTUALIZATION.md` by ~20-25% and causes hard right-edge clips.
fn measure_explorer_label_px(text: &str, font_px: f32) -> f32 {
    let ascii = ui_char_width_px(font_px, true);
    let cjk = ui_char_width_px(font_px, false);
    text.chars()
        .map(|ch| {
            if !ch.is_ascii() {
                cjk
            } else if matches!(ch, 'M' | 'W') {
                ascii * 1.45
            } else if ch.is_ascii_uppercase() {
                ascii * 1.24
            } else if matches!(ch, 'i' | 'l' | 'j' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';' | '!' | '|' | '-' | ' ') {
                ascii * 0.72
            } else {
                ascii
            }
        })
        .sum()
}

/// Returns the visible label and full unelided path for one Explorer row.
///
/// Root rows keep their short folder name untouched; deeper rows fold single-child chains and
/// elide long middles so the text always fits the available width.
pub(crate) fn fitted_row_label(
    context: &RenderContext<'_>,
    row: &crate::explorer::ExplorerRow,
) -> (String, String) {
    if row.depth == 0 {
        return (row.label.clone(), row.label.clone());
    }
    let budget = row_label_budget_px(context, row);
    let font_px = font_scale().base().0;
    fit_chain_label(&row.label, budget, |text| measure_explorer_label_px(text, font_px))
}

/// Returns the full uncompacted tooltip string for compacted chains or truncated rows.
///
/// Compacted directory chains always expose the full uncompacted workspace-relative path
/// (e.g. `src/main/java/ja/agent/observability`) so hovering reveals hidden middle packages.
/// Plain truncated filenames expose their full untruncated filename.
#[must_use]
pub(crate) fn explorer_row_tooltip_for_width(
    dock_width_px: f32,
    row: &crate::explorer::ExplorerRow,
) -> Option<String> {
    if row.depth == 0 {
        return None;
    }
    let is_compacted = row.label.contains('/');
    if is_compacted {
        let normalized = row.path.replace('\\', "/");
        let full = if normalized.is_empty() {
            row.label.replace('\\', "/")
        } else {
            normalized
        };
        return (!full.is_empty()).then_some(full);
    }
    let budget = row_label_budget_for_width(dock_width_px, row);
    let font_px = font_scale().base().0;
    let (display, full) =
        fit_chain_label(&row.label, budget, |text| measure_explorer_label_px(text, font_px));
    (display != full).then_some(full)
}

/// Reserves indent, chevron, icon, status badge, scrollbar, and paddings before the label budget.
fn row_label_budget_px(context: &RenderContext<'_>, row: &crate::explorer::ExplorerRow) -> f32 {
    row_label_budget_for_width(super::left_dock_width_px(context), row)
}

/// Computes label pixel budget given the resolved left-dock width in logical pixels.
///
/// Every indent level emits two sibling containers (rail + spacer), so `tree_row`'s `CONTROL_GAP`
/// applies twice per level; reserving the overlay scrollbar track keeps glyphs from hiding under it.
fn row_label_budget_for_width(dock_width_px: f32, row: &crate::explorer::ExplorerRow) -> f32 {
    let sp = spacing();
    let depth = f32::from(row.depth.min(MAX_INDENT_DEPTH));
    let indent = depth * (INDENT_RAIL_WIDTH_PX + INDENT_SPACER_WIDTH_PX + CONTROL_GAP.0 * 2.0);
    let chevron_w = if row.has_children {
        TREE_INDENT + CONTROL_GAP.0
    } else {
        0.0
    };
    let badge_w = if row.badge.is_some() || row.has_children {
        16.0
    } else {
        0.0
    };
    let fixed = ROW_PILL_INSET_X_PX * 2.0
        + sp.s6().0 * 2.0
        + indent
        + chevron_w
        + FILE_ICON_GRID_PX
        + CONTROL_GAP.0 * 2.0
        + badge_w
        + scrollbar::SCROLLBAR_TRACK_WIDTH_PX
        + 4.0;
    (dock_width_px - fixed).max(24.0)
}

/// Emits always-visible subtle 1px indent-guide rails at every depth.
///
/// Unselected levels use the faint low-alpha `editor.indent_guide` hairline; the active selected
/// row elevates slightly to `editor.indent_guide_active` for clear visual anchoring.
pub(super) fn emit_indent_guides(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    depth: u16,
    active: bool,
) {
    let clamped = depth.min(MAX_INDENT_DEPTH);
    if clamped == 0 {
        return;
    }
    let flags = LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H;
    let rail_override =
        LayoutOverride::new_checked(INDENT_RAIL_WIDTH_PX, ROW_HEIGHT_PX, 0.0, 0.0, flags).ok();
    let spacer_override =
        LayoutOverride::new_checked(INDENT_SPACER_WIDTH_PX, ROW_HEIGHT_PX, 0.0, 0.0, flags).ok();
    let rail_style = if active {
        context.styles.shell.editor.indent_guide_active
    } else {
        context.styles.shell.editor.indent_guide
    };

    for level in 0..clamped {
        writer.begin_container(parent.child(100 + u64::from(level)), rail_style);
        if let Some(ov) = rail_override {
            writer.set_layout_override(ov);
        }
        writer.end();

        writer.begin_container(
            parent.child(200 + u64::from(level)),
            context.styles.shell.dock.body,
        );
        if let Some(ov) = spacer_override {
            writer.set_layout_override(ov);
        }
        writer.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rough per-character measure (`1` per glyph) so layout math stays deterministic in tests.
    fn char_measure(text: &str) -> f32 {
        text.chars().count() as f32
    }

    #[test]
    fn fit_chain_label_keeps_head_and_tail_when_middle_is_folded() {
        let label = "main/src/java/agent/observability";
        let (display, full) = fit_chain_label(label, 26.0, char_measure);
        assert_eq!(full, "main / src / java / agent / observability");
        assert!(
            display.contains(" / \u{2026} / "),
            "expected Unicode middle fold: {display}"
        );
        assert!(display.starts_with("main"), "head must survive: {display}");
        assert!(
            display.ends_with("observability"),
            "tail must survive: {display}"
        );
        assert!(
            char_measure(&display) <= 26.0,
            "display must fit: {display}"
        );
    }

    #[test]
    fn build_chain_text_spans_dims_separators_and_non_leaf_segments() {
        let leaf = StyleId(1);
        let seg = StyleId(2);
        let sep = StyleId(3);
        let text = "main / \u{2026} / domain";
        let spans = build_chain_text_spans(text, leaf, seg, sep);
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[0].style(), seg);
        assert_eq!(spans[1].style(), sep);
        assert_eq!(spans[2].style(), sep);
        assert_eq!(spans[3].style(), sep);
        assert_eq!(spans[4].style(), leaf);
        assert_eq!(spans[4].end_byte() as usize, text.len());
    }

    #[test]
    fn fit_chain_label_keeps_full_text_when_it_fits() {
        let (display, full) = fit_chain_label("a/b/c", 200.0, char_measure);
        assert_eq!(display, "a / b / c");
        assert_eq!(full, "a / b / c");
    }

    #[test]
    fn fit_chain_label_never_returns_a_mid_name_hard_clip() {
        // A 200-character filename must shrink to a `…`-terminated token that fits the budget.
        let name = "x".repeat(200);
        let (display, full) = fit_chain_label(&name, 24.0, char_measure);
        assert_eq!(full, name);
        assert!(display.ends_with('…'), "expected ellipsis: {display}");
        assert!(
            char_measure(&display) <= 24.0,
            "display must fit: {display}"
        );
        assert_ne!(display, name);
    }

    #[test]
    fn twenty_level_chain_folds_middle_and_preserves_segments_without_overlap() {
        let segments: Vec<String> = (0..20).map(|level| format!("dir{level}")).collect();
        let label = segments.join("/");
        let (display, full) = fit_chain_label(&label, 48.0, char_measure);
        assert!(
            char_measure(&display) <= 48.0,
            "display must fit: {display}"
        );
        assert!(display.starts_with("dir0"), "head must survive: {display}");
        assert!(display.ends_with("dir19"), "tail must survive: {display}");
        assert!(full.ends_with("dir19") && full.starts_with("dir0"));
        assert_eq!(chain_segments(&label).len(), 20);
    }

    #[test]
    fn long_uppercase_filename_truncates_with_ellipsis_and_exposes_tooltip() {
        let row = crate::explorer::ExplorerRow {
            key: kpui::types::RowKey::new(1).unwrap_or_else(|| panic!("nonzero row key")),
            path: "docs/02-LAYOUT-AND-VIRTUALIZATION.md".to_owned(),
            label: "02-LAYOUT-AND-VIRTUALIZATION.md".to_owned(),
            depth: 2,
            has_children: false,
            expanded: false,
            selected: false,
            status: kode_core::GitFileStatus::Clean,
            dirty_descendant: false,
            badge: None,
        };
        let dock_w = crate::theme::metrics::LEFT_DOCK;
        let budget = row_label_budget_for_width(dock_w, &row);
        let font_px = font_scale().base().0;
        let (display, full) = fit_chain_label(&row.label, budget, |text| {
            measure_explorer_label_px(text, font_px)
        });
        assert_eq!(full, row.label);
        assert!(
            display.ends_with('…'),
            "expected ellipsis for uppercase filename at {dock_w}px (budget={budget:.1}): {display}"
        );
        assert!(
            measure_explorer_label_px(&display, font_px) <= budget + 0.01,
            "truncated label must fit budget: {display}"
        );
        assert_eq!(
            explorer_row_tooltip_for_width(dock_w, &row),
            Some(row.label.clone())
        );
    }
}
