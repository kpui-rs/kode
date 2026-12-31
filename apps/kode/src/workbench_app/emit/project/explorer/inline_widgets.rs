// @author kongweiguang
#![deny(unsafe_code)]

//! Inline Explorer tree widgets (`NameInput`, Speed Search pill, `+ Copy` badge) and UI mirrors.

use std::cell::RefCell;

use kpui::prelude::{NodeKey, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use crate::theme::metrics::TREE_ROW as ROW_HEIGHT_PX;
use crate::workbench_app::emit::common::RenderContext;

/// Snapshot of the active inline `NameInput` row for live caret, selection, and error display.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InlineNameMirror {
    pub(crate) target_path: String,
    pub(crate) before: String,
    pub(crate) selected: String,
    pub(crate) after: String,
    pub(crate) error: Option<String>,
}

/// Transient UI-only mirror populated by Explorer input/drag reducers for read-only emission.
#[derive(Default)]
struct ExplorerUiMirror {
    cut_paths: Vec<String>,
    drag_active: bool,
    drag_copy_active: bool,
    drag_hover_invalid: bool,
    speed_search_badge: Option<(String, usize, usize)>,
    inline_name: Option<InlineNameMirror>,
}

thread_local! {
    static EXPLORER_UI_MIRROR: RefCell<ExplorerUiMirror> =
        RefCell::new(ExplorerUiMirror::default());
}

/// Publishes cut-row dimming paths for the next Explorer emission pass.
pub(crate) fn set_cut_paths_mirror(paths: Vec<String>) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().cut_paths = paths);
}

/// Publishes whether an Explorer drag session is currently armed/active.
pub(crate) fn set_drag_active_mirror(active: bool) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().drag_active = active);
}

/// Publishes drag Copy mode flag for the `+ Copy` badge.
pub(crate) fn set_drag_copy_mirror(active: bool) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().drag_copy_active = active);
}

/// Publishes whether the currently hovered drag target is blocked (self, descendant, or no-op).
pub(crate) fn set_drag_hover_invalid_mirror(invalid: bool) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().drag_hover_invalid = invalid);
}

/// Returns whether the currently hovered drag target is blocked from receiving the drop.
pub(super) fn is_drag_hover_invalid() -> bool {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().drag_hover_invalid)
}

/// Returns a stable invalidation hash for transient Explorer drag highlight flags.
pub(crate) fn drag_impact_hash() -> u64 {
    EXPLORER_UI_MIRROR.with(|cell| {
        let m = cell.borrow();
        let base = u64::from(m.drag_active)
            | (u64::from(m.drag_copy_active) << 1)
            | (u64::from(m.drag_hover_invalid) << 2);
        base ^ super::drag_ghost::drag_ghost_impact_hash()
    })
}

/// Returns `(tint_fill, border_color)` for an Explorer drag drop-target indicator.
///
/// Valid drop targets receive a translucent accent tint and crisp accent border; blocked targets
/// (self, descendant, or same-parent no-op) receive a subtle warning-error outline so the user
/// immediately understands the drop will not mutate disk.
#[must_use]
pub(crate) fn drop_target_colors(
    valid: bool,
    colors: crate::workbench_app::theme::ThemeColors,
) -> (kpui::types::Color, kpui::types::Color) {
    if valid {
        (kpui::kit::with_alpha(colors.accent, 0.16), colors.accent)
    } else {
        (kpui::kit::with_alpha(colors.err, 0.10), colors.err)
    }
}

/// Emits the rounded drop-target tint and crisp border overlay inside a hovered Explorer row.
pub(super) fn emit_drop_target_highlight(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    pill_w: f32,
    pill_h: f32,
    valid: bool,
) {
    let (fill, border) = drop_target_colors(valid, context.shell.theme.colors());
    let radius = crate::workbench_app::chrome::tokens::RADIUS_LIST_ROW;
    let pts = super::row_helpers::rounded_rect_points(pill_w.max(8.0), pill_h.max(8.0), radius);
    let mut stroke = pts.clone();
    if let Some(&first) = stroke.first() {
        stroke.push(first);
    }
    writer.canvas(
        node,
        context.styles.shell.dock.body,
        vec![
            kpui::types::VectorCommand::FillPolygon {
                points: pts,
                color: fill,
            },
            kpui::types::VectorCommand::StrokePolyline {
                points: stroke,
                stroke_width: kpui::prelude::Px(1.5),
                color: border,
            },
        ],
    );
    if let Ok(ov) = LayoutOverride::new_checked(
        pill_w.max(8.0),
        pill_h.max(8.0),
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W
            | LayoutOverrideFlags::FIXED_H
            | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Publishes the active Speed Search badge snapshot (`None` hides the badge).
pub(crate) fn set_speed_search_badge_mirror(badge: Option<(String, usize, usize)>) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().speed_search_badge = badge);
}

/// Publishes the active inline `NameInput` cursor, selection, and validation error.
pub(crate) fn set_inline_name_mirror(mirror: Option<InlineNameMirror>) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().inline_name = mirror);
}

#[cfg(test)]
pub(crate) fn has_inline_name_mirror_for_test(target_path: &str) -> bool {
    snapshot_inline_name(target_path).is_some()
}

#[cfg(test)]
pub(crate) fn has_cut_path_mirror_for_test(path: &str) -> bool {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().cut_paths.iter().any(|p| p == path))
}

/// Checks whether `path` is currently dimmed for an active `Ctrl+X` cut clipboard.
pub(super) fn is_cut_row(context: &RenderContext<'_>, path: &str) -> bool {
    context.shell.w6.explorer_clipboard_cut
        && context.shell.w6.explorer_clipboard_count > 0
        && EXPLORER_UI_MIRROR.with(|cell| {
            cell.borrow()
                .cut_paths
                .iter()
                .any(|src| crate::explorer::ops::is_same_or_descendant(src, path))
        })
}

/// Returns whether an Explorer drag session is currently armed/active.
pub(super) fn is_drag_active() -> bool {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().drag_active)
}

/// Returns whether the active drag session is in `Ctrl`/`Alt` Copy mode.
pub(super) fn is_drag_copy_active() -> bool {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().drag_copy_active)
}

/// Returns the active Speed Search floating badge `(query, current_idx, total_matches)`.
pub(super) fn snapshot_speed_search_badge() -> Option<(String, usize, usize)> {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().speed_search_badge.clone())
}

/// Returns the active inline `NameInput` mirror when targeting `row_path`.
pub(super) fn snapshot_inline_name(row_path: &str) -> Option<InlineNameMirror> {
    EXPLORER_UI_MIRROR.with(|cell| {
        cell.borrow()
            .inline_name
            .as_ref()
            .filter(|m| m.target_path == row_path)
            .cloned()
    })
}

/// Splits an inline rename draft into `(before, selected, after)` fallback parts.
pub(super) fn split_inline_rename_preview(draft: &str, is_dir: bool) -> (&str, &str, &str) {
    let (start, end) = crate::explorer::name_input::stem_selection_range(draft, is_dir);
    (
        draft.get(..start).unwrap_or(""),
        draft.get(start..end).unwrap_or(""),
        draft.get(end..).unwrap_or(""),
    )
}

/// Formats the Speed Search pill label truncated to fit cleanly inside `pill_width_px`.
pub(super) fn format_speed_search_label(
    query: &str,
    current_idx: usize,
    total_matches: usize,
    pill_width_px: f32,
) -> String {
    let count_suffix = if total_matches == 0 {
        " (0)".to_owned()
    } else {
        format!(" ({}/{total_matches})", current_idx + 1)
    };
    let reserved_px = 52.0; // padding + gap + "Esc" hint + safety margin
    let avail_chars = ((pill_width_px - reserved_px).max(48.0) / 7.2).floor() as usize;
    let prefix = "Search: ";
    let fixed_len = prefix.chars().count() + count_suffix.chars().count();
    let max_query_chars = avail_chars.saturating_sub(fixed_len).max(3);
    let truncated = truncate_speed_search_query(query, max_query_chars);
    format!("{prefix}{truncated}{count_suffix}")
}

/// Truncates `query` to at most `max_chars` Unicode scalar values with a trailing ellipsis.
fn truncate_speed_search_query(query: &str, max_chars: usize) -> String {
    if query.chars().count() <= max_chars {
        return query.to_owned();
    }
    if max_chars <= 1 {
        return "\u{2026}".to_owned();
    }
    let mut out: String = query.chars().take(max_chars - 1).collect();
    out.push('\u{2026}');
    out
}

/// Emits the lightweight Speed Search floating pill clipped to the Explorer width.
pub(super) fn emit_speed_search_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    query: &str,
    current_idx: usize,
    total_matches: usize,
) {
    let pill_w = (super::left_dock_width_px(context) - 16.0).clamp(128.0, 260.0);
    let badge_text = format_speed_search_label(query, current_idx, total_matches, pill_w);
    writer.begin_container(node, context.styles.shell.editor.rename_input);
    if let Ok(ov) = LayoutOverride::new_checked(
        pill_w,
        22.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    let style = if total_matches == 0 {
        context.styles.text.error
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(1), style, &badge_text);
    super::super::super::common::spacer(writer, context, node.child(2));
    writer.text_static(node.child(3), context.styles.text.dim, "Esc");
    writer.end();
}

/// Emits the `+ Copy` badge shown beside a hovered drop folder when `Ctrl`/`Alt` is held.
pub(super) fn emit_drag_copy_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.controls.button, |writer| {
        writer.text_static(node.child(1), context.styles.text.accent, "+ Copy");
    });
}

/// Returns whether the inline `NameInput` selection fill uses dark background ink polarity.
///
/// `explorer_rename_selection` renders `colors.selection_bg` (deep blue `#2D4568` in Dark mode
/// paired with white text, pale sky-blue `#D4E0F5` in Light mode paired with dark body text).
pub(super) const fn inline_rename_selection_is_dark_bg(
    theme: crate::workbench_app::theme::UiTheme,
) -> bool {
    matches!(theme, crate::workbench_app::theme::UiTheme::Dark)
}

/// Emits an inline editable `NameInput` inside the tree row (stem selection + caret + error).
pub(super) fn emit_inline_name_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    before: &str,
    selected: &str,
    after: &str,
    error: Option<&str>,
) {
    let full_name = format!("{before}{selected}{after}");
    writer.begin_container(node, context.styles.shell.dock.explorer_rename_input);
    writer.a11y(kpui::prelude::SemanticRole::TextBox, &full_name);
    if !before.is_empty() {
        writer.text_styled(node.child(1), context.styles.text.body, before);
    }
    if !selected.is_empty() {
        let sel_fg = if inline_rename_selection_is_dark_bg(context.shell.theme) {
            context.styles.text.white
        } else {
            context.styles.text.body
        };
        writer.container(
            node.child(2),
            context.styles.shell.dock.explorer_rename_selection,
            |writer| {
                writer.text_styled(node.child(3), sel_fg, selected);
            },
        );
    }
    // Thin 1.5px caret bar anchored at the end of the selection/cursor with a real accent fill.
    writer.begin_container(node.child(4), context.styles.shell.editor.caret);
    if let Ok(ov) = LayoutOverride::new_checked(
        1.5,
        (ROW_HEIGHT_PX - 8.0).max(10.0),
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    if !after.is_empty() {
        writer.text_styled(node.child(5), context.styles.text.body, after);
    }
    if let Some(err) = error {
        super::super::super::common::spacer(writer, context, node.child(6));
        writer.text_styled(node.child(7), context.styles.text.error, err);
        let ring_color = context.shell.theme.colors().err;
        let mut pts = super::row_helpers::rounded_rect_points(128.0, 22.0, 4.0);
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        writer.canvas(
            node.child(8),
            context.styles.shell.dock.body,
            vec![kpui::types::VectorCommand::StrokePolyline {
                points: pts,
                stroke_width: kpui::prelude::Px(1.5),
                color: ring_color,
            }],
        );
        if let Ok(ov) = LayoutOverride::new_checked(
            128.0,
            22.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W
                | LayoutOverrideFlags::FIXED_H
                | LayoutOverrideFlags::LOCAL_OFFSET,
        ) {
            writer.set_layout_override(ov);
        }
    }
    writer.end();
}

/// Counts visible rows whose own name matches `query`, excluding ancestor folders kept only
/// to preserve hierarchy around a matching descendant.
///
/// Multi-term and path-qualified queries still honor `matches_tree_filter` while requiring the
/// row's own label to match the leaf segment (or at least one term) so intermediate folders are
/// never double-counted.
#[must_use]
pub(super) fn count_filter_matches(rows: &[crate::explorer::ExplorerRow], query: &str) -> usize {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return rows.len();
    }
    let query_lower = trimmed.to_ascii_lowercase();
    let terms: Vec<&str> = query_lower.split_whitespace().collect();
    let path_leaf = (query_lower.contains('/') || query_lower.contains('\\')).then(|| {
        let normalized = query_lower.replace('\\', "/");
        normalized
            .rsplit('/')
            .find(|seg| !seg.is_empty())
            .unwrap_or("")
            .to_owned()
    });
    rows.iter()
        .filter(|row| {
            let label_lower = row.label.to_ascii_lowercase();
            if let Some(ref leaf) = path_leaf {
                return kode_core::workspace::matches_tree_filter(&row.path, &row.label, trimmed)
                    && label_lower.contains(leaf);
            }
            if terms.len() <= 1 {
                return label_lower.contains(&query_lower);
            }
            kode_core::workspace::matches_tree_filter(&row.path, &row.label, trimmed)
                && terms.iter().any(|term| label_lower.contains(term))
        })
        .count()
}

/// Returns the localized concise badge text for the inline Explorer filter bar.
///
/// Renders `"No matches"` when zero rows match and the numeric count otherwise.
#[must_use]
pub(super) fn format_filter_match_badge(match_count: usize) -> String {
    if match_count == 0 {
        crate::workbench_app::i18n::tr("explorer-filter-no-matches")
    } else {
        match_count.to_string()
    }
}

/// Emits the inline Explorer file filter bar with focus, match badge, and trailing `×` clear button.
///
/// Mirrors the Keymap filter affordance: the clear button and match count appear only when the
/// query is non-empty so an idle bar stays visually uncluttered.
pub(super) fn emit_inline_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bar_node: NodeKey,
    query: &str,
    match_count: usize,
) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::messages::explorer_drag::{encode_filter_clear, encode_filter_focus};
    use kpui::prelude::SemanticRole;

    let placeholder = crate::workbench_app::i18n::tr("explorer-filter-placeholder");
    let clear_label = crate::workbench_app::i18n::tr("explorer-filter-clear");
    writer.container(bar_node, context.styles.shell.editor.rename_input, |writer| {
        writer.on_click(context.routes.explorer_drag.bind(encode_filter_focus()));
        writer.a11y(SemanticRole::TextBox, &placeholder);
        writer.a11y_value(query);
        if query.is_empty() {
            writer.text_styled(bar_node.child(1), context.styles.text.muted, &placeholder);
        } else {
            writer.text_styled(bar_node.child(1), context.styles.text.body, query);
        }
        super::super::super::common::spacer(writer, context, bar_node.child(2));
        if !query.is_empty() {
            if !query.trim().is_empty() {
                let badge = format_filter_match_badge(match_count);
                writer.text_styled(bar_node.child(3), context.styles.text.muted, &badge);
            }
            super::super::super::common::icon_button_a11y(
                writer,
                bar_node.child(4),
                context.styles.shell.controls.header_icon_button,
                KodeIcon::Close,
                context.styles.text.muted,
                context.routes.explorer_drag.bind(encode_filter_clear()),
                (SemanticRole::Button, &clear_label),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::format_speed_search_label;

    #[test]
    fn speed_search_pill_truncates_long_query_and_keeps_count_suffix() {
        let short = format_speed_search_label("main", 0, 3, 240.0);
        assert_eq!(short, "Search: main (1/3)");

        let long = format_speed_search_label("fDIRTY_NEEDLE_DD17_VERY_LONG_QUERY", 0, 0, 224.0);
        assert!(long.starts_with("Search: "), "unexpected prefix: {long}");
        assert!(long.ends_with(" (0)"), "count suffix missing: {long}");
        assert!(long.contains('\u{2026}'), "expected ellipsis truncation: {long}");
        assert!(long.chars().count() <= 24, "label too wide for 224px pill: {long}");
    }

    #[test]
    fn inline_rename_selection_uses_dark_ink_on_light_theme() {
        use crate::workbench_app::theme::UiTheme;
        assert!(super::inline_rename_selection_is_dark_bg(UiTheme::Dark));
        assert!(!super::inline_rename_selection_is_dark_bg(UiTheme::Light));
    }
}
