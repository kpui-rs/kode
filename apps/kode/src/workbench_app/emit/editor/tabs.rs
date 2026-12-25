// @author kongweiguang

//! Tab rail windowing, intrinsic width budgeting, and dirty-dot marker helpers.

use kpui::prelude::{BoundAction, IconId, NodeKey, SlotWriter};

use super::super::common::RenderContext;
use crate::workbench_app::model::TabView;

/// Marker glyph rendered on tabs with unsaved modifications.
pub(super) const DIRTY_TAB_DOT: &str = "●";

/// Emits one tab with a 2px top-edge active marker, dirty dot, bounded label, and close icon.
pub(super) fn emit_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
) {
    emit_tab_with_context(
        writer,
        context,
        tab,
        parent,
        label_cap,
        Some(context.routes.open_tab_menu.bind(tab.view_id.raw())),
    );
}

/// Emits one tab with an optional secondary-click (right-click) context menu binding.
pub(super) fn emit_tab_with_context(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
    secondary_action: Option<BoundAction>,
) {
    emit_tab_in_pane(
        writer,
        context,
        tab,
        parent,
        label_cap,
        true,
        secondary_action,
    );
}

/// Emits one tab inside a pane, gating its top accent bar on `pane_focused` for split clarity.
pub(super) fn emit_tab_in_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
    pane_focused: bool,
    secondary_action: Option<BoundAction>,
) {
    let node = parent.child(tab.view_id.raw());
    let is_active = tab.active && context.view.diff.is_none();
    let style = if is_active {
        context.styles.shell.editor.tab_active
    } else {
        context.styles.shell.editor.tab
    };
    let display_label = truncate_tab_label(&tab.label, label_cap);
    writer.begin_container(node, style);
    writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
    if let Some(action) = secondary_action {
        writer.on_secondary_click(action);
    }
    let accent = if is_active && pane_focused {
        context.styles.shell.editor.tab_accent
    } else {
        context.styles.shell.editor.tab_accent_idle
    };
    writer.begin_container(node.child(1), accent);
    writer.end();
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon(node.child(3), IconId::File, context.styles.text.muted);
            writer.text_styled(
                node.child(4),
                if is_active {
                    context.styles.text.body
                } else {
                    context.styles.text.muted
                },
                &display_label,
            );
            if tab.dirty {
                writer.text_static(
                    node.child(6),
                    context.styles.shell.editor.dirty_dot,
                    DIRTY_TAB_DOT,
                );
            }
            super::super::common::icon_button(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                IconId::Close,
                context.styles.text.dim,
                context.routes.close_tab.bind(tab.view_id.raw()),
            );
        },
    );
    writer.end();
}

/// Emits the active Diff tab inside the center tab rail with close bound to `DiffClose`.
pub(super) fn emit_diff_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    node: NodeKey,
) {
    let file_name = diff.path.rsplit(['/', '\\']).next().unwrap_or(&diff.path);
    let label = truncate_tab_label(&format!("差异 · {file_name}"), 28);
    writer.begin_container(node, context.styles.shell.editor.tab_active);
    writer.begin_container(node.child(1), context.styles.shell.editor.tab_accent);
    writer.end();
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon(
                node.child(3),
                IconId::DiffSideBySide,
                context.styles.text.accent,
            );
            writer.text_styled(node.child(4), context.styles.text.body, &label);
            super::super::common::icon_button(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                IconId::Close,
                context.styles.text.dim,
                super::super::common::g3_action(
                    context,
                    crate::workbench_app::messages::G3Command::DiffClose,
                ),
            );
        },
    );
    writer.end();
}

/// Returns the tabs currently excluded from the visible rail window so `+N` can activate any of them.
pub(crate) fn hidden_tabs<'a>(context: &'a RenderContext<'_>) -> Vec<&'a TabView> {
    let tab_count = context.view.tabs.len().max(1);
    let label_cap = max_tab_label_chars(context.viewport.width.0, tab_count);
    let available = tab_rail_budget_px(context);
    let (range, _) = visible_tab_window(&context.view.tabs, available, label_cap);
    context
        .view
        .tabs
        .iter()
        .enumerate()
        .filter(|(index, _)| !range.contains(index))
        .map(|(_, tab)| tab)
        .collect()
}

/// Estimates the tab-rail width available after stripes, docks, and trailing action icons.
pub(super) fn tab_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    let left_dock = if context.left_visible { 270.0 } else { 0.0 };
    let right_dock = if context.right_visible { 286.0 } else { 0.0 };
    let stripes_and_gaps = 76.0 + 18.0;
    let has_md = context
        .view
        .tabs
        .iter()
        .any(|tab| tab.active && tab.markdown);
    let actions = if has_md { 92.0 } else { 64.0 };
    (context.viewport.width.0 - stripes_and_gaps - left_dock - right_dock - actions).max(80.0)
}

/// Computes a bounded visible tab range anchored on the active tab so actions never overflow.
pub(crate) fn visible_tab_window(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
) -> (std::ops::Range<usize>, usize) {
    if tabs.is_empty() {
        return (0..0, 0);
    }
    let active = tabs.iter().position(|tab| tab.active).unwrap_or(0);
    let widths: Vec<f32> = tabs
        .iter()
        .map(|tab| estimate_tab_width(&truncate_tab_label(&tab.label, label_cap), tab.dirty))
        .collect();
    let total: f32 = widths.iter().sum();
    if total <= available_width {
        return (0..tabs.len(), 0);
    }
    let budget = (available_width - 30.0).max(56.0);
    let mut start = active;
    let mut end = active + 1;
    let mut used = widths[active];
    loop {
        let mut expanded = false;
        if end < tabs.len() && used + widths[end] <= budget {
            used += widths[end];
            end += 1;
            expanded = true;
        }
        if start > 0 && used + widths[start - 1] <= budget {
            start -= 1;
            used += widths[start];
            expanded = true;
        }
        if !expanded {
            break;
        }
    }
    let shown = end - start;
    (start..end, tabs.len().saturating_sub(shown))
}

/// Conservatively estimates one tab's intrinsic pixel width including icon, dot, and close.
fn estimate_tab_width(display_label: &str, dirty: bool) -> f32 {
    let text: f32 = display_label
        .chars()
        .map(|ch| if ch.is_ascii() { 7.5 } else { 13.0 })
        .sum();
    56.0 + text + if dirty { 14.0 } else { 0.0 }
}

/// Computes a compact tab-label character cap so trailing actions remain inside narrow windows.
pub(super) fn max_tab_label_chars(viewport_width: f32, tab_count: usize) -> usize {
    if viewport_width < 520.0 {
        return (10_usize / tab_count.max(1)).max(4);
    }
    if viewport_width < 760.0 {
        return (28_usize / tab_count.max(1)).max(8);
    }
    28
}

/// Constrains one tab label cap so the rendered tab stays within `max_tab_width_px`.
pub(crate) fn fit_tab_label_chars(label: &str, max_chars: usize, max_tab_width_px: f32) -> usize {
    let full_width = estimate_tab_width(&truncate_tab_label(label, max_chars), false);
    if full_width <= max_tab_width_px {
        return max_chars;
    }
    let chrome_px = 56.0;
    let ellipsis_px = 13.0;
    let usable = (max_tab_width_px - chrome_px - ellipsis_px).max(0.0);
    let mut used = 0.0_f32;
    let mut fit = 0_usize;
    for ch in label.chars().take(max_chars.saturating_sub(1)) {
        let width = if ch.is_ascii() { 7.5 } else { 13.0 };
        if used + width > usable {
            break;
        }
        used += width;
        fit += 1;
    }
    fit.saturating_add(1).max(2).min(max_chars)
}

/// Truncates a tab label at a valid Unicode scalar boundary when constrained by viewport width.
fn truncate_tab_label(label: &str, max_chars: usize) -> String {
    if label.chars().count() <= max_chars {
        return label.to_string();
    }
    let keep = max_chars.saturating_sub(1).max(1);
    let mut out: String = label.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::services::ViewId;

    fn dirty_tab(id: u64, label: &str, active: bool) -> TabView {
        TabView {
            view_id: ViewId::new(id),
            label: label.to_string(),
            path: label.to_string(),
            active,
            dirty: true,
            markdown: false,
        }
    }

    #[test]
    fn dirty_tab_reserves_dot_width_and_uses_filled_circle() {
        assert_eq!(DIRTY_TAB_DOT, "●");
        let clean = estimate_tab_width("main.rs", false);
        let dirty = estimate_tab_width("main.rs", true);
        assert!(dirty > clean);

        let tabs = vec![
            dirty_tab(1, "alpha.rs", true),
            dirty_tab(2, "beta.rs", false),
        ];
        // Tight budget that fits two clean tabs but forces overflow when dirty dots are present.
        let clean_total =
            estimate_tab_width("alpha.rs", false) + estimate_tab_width("beta.rs", false);
        let (range, hidden) = visible_tab_window(&tabs, clean_total + 4.0, 28);
        assert_eq!(range.len(), 1);
        assert_eq!(hidden, 1);
    }

    #[test]
    fn truncate_and_fit_preserve_unicode_boundaries() {
        assert_eq!(truncate_tab_label("你好世界.rs", 4), "你好世…");
        assert_eq!(truncate_tab_label("main.rs", 28), "main.rs");
        let fitted = fit_tab_label_chars("very_long_filename_here.rs", 28, 120.0);
        assert!((2..28).contains(&fitted));
    }
}
