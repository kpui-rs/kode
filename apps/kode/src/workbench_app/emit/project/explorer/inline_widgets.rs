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
struct ExplorerUiMirror {
    cut_paths: Vec<String>,
    drag_active: bool,
    drag_copy_active: bool,
    speed_search_badge: Option<(String, usize, usize)>,
    inline_name: Option<InlineNameMirror>,
    sort_mode: super::view_options::ExplorerSortMode,
    show_dotfiles: bool,
}

impl Default for ExplorerUiMirror {
    fn default() -> Self {
        Self {
            cut_paths: Vec::new(),
            drag_active: false,
            drag_copy_active: false,
            speed_search_badge: None,
            inline_name: None,
            sort_mode: super::view_options::ExplorerSortMode::Name,
            show_dotfiles: true,
        }
    }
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

/// Publishes the active Speed Search badge snapshot (`None` hides the badge).
pub(crate) fn set_speed_search_badge_mirror(badge: Option<(String, usize, usize)>) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().speed_search_badge = badge);
}

/// Publishes the active inline `NameInput` cursor, selection, and validation error.
pub(crate) fn set_inline_name_mirror(mirror: Option<InlineNameMirror>) {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow_mut().inline_name = mirror);
}

/// Returns the active Explorer sibling sort mode (`Name` or `Type`).
pub(crate) fn explorer_sort_mode() -> super::view_options::ExplorerSortMode {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().sort_mode)
}

/// Toggles the Explorer sibling sort mode between `Name` and `Type`.
pub(crate) fn toggle_explorer_sort_mode() -> super::view_options::ExplorerSortMode {
    EXPLORER_UI_MIRROR.with(|cell| {
        let mut mirror = cell.borrow_mut();
        mirror.sort_mode = mirror.sort_mode.toggled();
        mirror.sort_mode
    })
}

/// Returns whether dotfiles (names starting with `.`) are visible in Explorer.
pub(crate) fn explorer_show_dotfiles() -> bool {
    EXPLORER_UI_MIRROR.with(|cell| cell.borrow().show_dotfiles)
}

/// Toggles dotfile visibility in the Explorer tree.
pub(crate) fn toggle_explorer_dotfiles() -> bool {
    EXPLORER_UI_MIRROR.with(|cell| {
        let mut mirror = cell.borrow_mut();
        mirror.show_dotfiles = !mirror.show_dotfiles;
        mirror.show_dotfiles
    })
}

#[cfg(test)]
pub(crate) fn reset_view_options_for_test() {
    EXPLORER_UI_MIRROR.with(|cell| {
        let mut mirror = cell.borrow_mut();
        mirror.sort_mode = super::view_options::ExplorerSortMode::Name;
        mirror.show_dotfiles = true;
    });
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

/// Emits the lightweight IDEA-style Speed Search floating pill clipped to the Explorer width.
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
    writer.begin_container(node, context.styles.shell.editor.rename_input);
    writer.a11y(kpui::prelude::SemanticRole::TextBox, &full_name);
    if !before.is_empty() {
        writer.text_styled(node.child(1), context.styles.text.body, before);
    }
    if !selected.is_empty() {
        writer.container(
            node.child(2),
            context.styles.shell.dock.tree_row_selected,
            |writer| {
                writer.text_styled(node.child(3), context.styles.text.white, selected);
            },
        );
    }
    // Thin 1.5px caret bar anchored at the end of the selection/cursor.
    writer.begin_container(node.child(4), context.styles.text.accent);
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
}
