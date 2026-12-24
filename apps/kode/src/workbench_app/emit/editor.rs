// @author kongweiguang

//! Center editor card with real registry tabs, top-edge accent, and syntax paint spans.

use kpui::prelude::{IconId, SlotWriter, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::common::{RenderContext, command_action, icon_button, key, text_button};
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::{EditorLineView, TabView};
use crate::workbench_app::shell_state::{ActiveCenterSurface, CenterSurfaceInputs};

/// Emits the flexible center editor island and its independent 34px tab bar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    writer.container(
        key("kode/editor/card"),
        context.styles.shell.editor.card,
        |writer| {
            emit_tabbar(writer, context);
            let inputs = CenterSurfaceInputs {
                diff_active: context.view.diff.is_some(),
                has_preview_snapshot: context.view.preview_snapshot.is_some(),
            };
            match context.shell.active_center_surface(inputs) {
                ActiveCenterSurface::Diff => {
                    if let Some(diff_data) = &context.view.diff {
                        super::diff::emit(writer, context, diff_data);
                    }
                }
                ActiveCenterSurface::Preview => {
                    if let Some(snapshot) = context.view.preview_snapshot.as_ref() {
                        super::preview::emit(writer, context, snapshot);
                    }
                }
                ActiveCenterSurface::Editor => emit_code(writer, context),
            }
        },
    );
}

/// Emits unique real tabs inside a bounded window centered on the active tab.
fn emit_tabbar(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/tabbar");
    writer.container(node, context.styles.shell.editor.tabbar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.editor.tabs_scroll,
            |writer| {
                let tab_count = context.view.tabs.len().max(1);
                let label_cap = max_tab_label_chars(context.viewport.width.0, tab_count);
                let available = tab_rail_budget_px(context);
                let (range, hidden) = visible_tab_window(&context.view.tabs, available, label_cap);
                let active_rail = if hidden > 0 {
                    (available - 30.0).max(56.0)
                } else {
                    available
                };
                for tab in &context.view.tabs[range] {
                    let per_tab_cap = if tab.active {
                        fit_tab_label_chars(&tab.label, label_cap, active_rail)
                    } else {
                        label_cap
                    };
                    emit_tab(writer, context, tab, node.child(1), per_tab_cap);
                }
                if hidden > 0 {
                    let badge = format!("+{hidden}");
                    text_button(
                        writer,
                        node.child(1).child(999_999),
                        context.styles.shell.controls.button,
                        &badge,
                        context.styles.text.dim,
                        command_action(context, Command::ToggleTabOverflow),
                    );
                }
            },
        );
        writer.container(
            node.child(2),
            context.styles.shell.editor.tab_actions,
            |writer| {
                if context
                    .view
                    .tabs
                    .iter()
                    .any(|tab| tab.active && tab.markdown)
                {
                    icon_button(
                        writer,
                        node.child(3),
                        context.styles.shell.controls.icon_button,
                        IconId::Preview,
                        context.styles.text.muted,
                        command_action(context, Command::TogglePreview),
                    );
                }
                icon_button(
                    writer,
                    node.child(4),
                    context.styles.shell.controls.icon_button,
                    IconId::Plus,
                    context.styles.text.muted,
                    command_action(context, Command::NewTab),
                );
                icon_button(
                    writer,
                    node.child(5),
                    context.styles.shell.controls.icon_button,
                    IconId::DiffSideBySide,
                    context.styles.text.muted,
                    command_action(context, Command::SplitEditor),
                );
            },
        );
    });
}

/// Emits one tab with a 2px top-edge active marker, bounded label, and uniform close gap.
fn emit_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: kpui::prelude::NodeKey,
    label_cap: usize,
) {
    let node = parent.child(tab.view_id.raw());
    let style = if tab.active {
        context.styles.shell.editor.tab_active
    } else {
        context.styles.shell.editor.tab
    };
    let display_label = truncate_tab_label(&tab.label, label_cap);
    writer.begin_container(node, style);
    writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
    let accent = if tab.active {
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
                if tab.active {
                    context.styles.text.body
                } else {
                    context.styles.text.muted
                },
                &display_label,
            );
            icon_button(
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

/// Emits only the controller-provided visible line slice and restores editor focus on click.
fn emit_code(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/surface");
    writer.begin_container(node, context.styles.shell.editor.surface);
    writer.on_click(command_action(context, Command::FocusEditor));
    if !context.view.has_active_document {
        writer.text_static(
            node.child(1),
            context.styles.text.dim,
            "Open a file to begin.",
        );
    } else if let Some(error) = &context.view.editor_error {
        writer.text_styled(node.child(2), context.styles.text.error, error);
    } else if context.view.editor_lines.is_empty() {
        writer.text_static(node.child(3), context.styles.text.dim, "Empty file");
    } else {
        for line in &context.view.editor_lines {
            emit_line(writer, context, line, node);
        }
    }
    writer.end();
}

/// Emits one 22px editor row with active-line background and validated syntax spans.
fn emit_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    line: &EditorLineView,
    parent: kpui::prelude::NodeKey,
) {
    let active = line.number == context.view.cursor_line;
    let node = parent.child(100 + line.number);
    let row_style = if active {
        context.styles.shell.editor.row_active
    } else {
        context.styles.shell.editor.row
    };
    writer.begin_container(node, row_style);
    writer.container(
        node.child(1),
        context.styles.shell.editor.gutter,
        |writer| {
            if context.shell.settings.line_numbers {
                let number = line.number.to_string();
                let style = if active {
                    context.styles.text.gutter_active
                } else {
                    context.styles.text.gutter_dim
                };
                writer.text_styled(node.child(2), style, &number);
            }
        },
    );
    let max_cols = visible_editor_columns(context);
    let scroll_col = resolve_line_scroll_col(line, context.view.editor_scroll_col, max_cols);
    let (visible_text, visible_spans) =
        clip_line_window(&line.text, &line.spans, scroll_col, max_cols);
    writer.container(
        node.child(3),
        context.styles.shell.editor.code_layer,
        |writer| {
            if visible_text.is_empty() {
                writer.text_static(node.child(4), context.styles.syntax.body, "");
            } else if let Some(spans) =
                paint_spans(visible_text, &visible_spans, &context.styles.syntax)
            {
                writer.text_spans(
                    node.child(4),
                    visible_text,
                    &spans,
                    context.styles.syntax.body,
                );
            } else {
                writer.text_styled(node.child(4), context.styles.syntax.body, visible_text);
            }
        },
    );
    writer.end();
}

/// Estimates visible monospace column capacity from the live logical viewport width.
pub(crate) fn visible_editor_columns(context: &RenderContext<'_>) -> usize {
    editor_columns_for(
        context.viewport.width.0,
        crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        },
    )
}

/// Computes visible monospace columns for a given width and effective side-dock flags.
pub(crate) fn editor_columns_for(
    viewport_width: f32,
    docks: crate::workbench_app::shell_state::SideDockVisibility,
) -> usize {
    let left_dock = if docks.left { 270.0 } else { 0.0 };
    let right_dock = if docks.right { 286.0 } else { 0.0 };
    let stripes = 76.0;
    let gutter_and_padding = 56.0 + 22.0 + 18.0;
    let available =
        (viewport_width - stripes - left_dock - right_dock - gutter_and_padding).max(120.0);
    (available / 8.4).floor().max(16.0) as usize
}

/// Computes the horizontal grapheme scroll offset relative to a projected line slice.
///
/// When the active cursor lies inside a bounded slice shifted forward past `view_scroll_col`,
/// advances the local clip offset so the active edit remains inside the emitted column window.
pub(crate) fn resolve_line_scroll_col(
    line: &EditorLineView,
    view_scroll_col: usize,
    max_cols: usize,
) -> usize {
    let base = view_scroll_col.saturating_sub(line.slice_start_col);
    if let Some(cursor_byte) = line.cursor_in_slice {
        let bounds = compute_grapheme_boundaries(&line.text);
        let cluster_count = bounds.len().saturating_sub(1);
        if cluster_count == 0 {
            return 0;
        }
        let raw_col = bounds
            .partition_point(|b| *b <= cursor_byte)
            .saturating_sub(1);
        let cursor_col = if cursor_byte >= line.text.len() {
            cluster_count.saturating_sub(1)
        } else {
            raw_col.min(cluster_count.saturating_sub(1))
        };
        let window = max_cols.max(1);
        if cursor_col >= base.saturating_add(window) {
            return cursor_col.saturating_add(1).saturating_sub(window);
        }
        if cursor_col < base {
            return cursor_col;
        }
    }
    base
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
fn tab_rail_budget_px(context: &RenderContext<'_>) -> f32 {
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
        .map(|tab| estimate_tab_width(&truncate_tab_label(&tab.label, label_cap)))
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

/// Conservatively estimates one tab's intrinsic pixel width including icon, padding, and close.
fn estimate_tab_width(display_label: &str) -> f32 {
    let text: f32 = display_label
        .chars()
        .map(|ch| if ch.is_ascii() { 7.5 } else { 13.0 })
        .sum();
    56.0 + text
}

/// Computes a compact tab-label character cap so trailing actions remain inside narrow windows.
fn max_tab_label_chars(viewport_width: f32, tab_count: usize) -> usize {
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
    let full_width = estimate_tab_width(&truncate_tab_label(label, max_chars));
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

/// Slices a horizontal window `[start_col, start_col + max_cols)` cleanly on grapheme boundaries.
pub(crate) fn clip_line_window<'a>(
    text: &'a str,
    spans: &[crate::workbench_app::model::SyntaxSpanView],
    start_col: usize,
    max_cols: usize,
) -> (&'a str, Vec<crate::workbench_app::model::SyntaxSpanView>) {
    if start_col == 0 && text.chars().count() <= max_cols {
        return (text, spans.to_vec());
    }
    let boundaries = compute_grapheme_boundaries(text);
    let cluster_count = boundaries.len().saturating_sub(1);
    let first = start_col.min(cluster_count);
    let last = first.saturating_add(max_cols).min(cluster_count);
    let byte_start = boundaries[first];
    let byte_end = boundaries[last];
    let clipped = &text[byte_start..byte_end];
    let start_u32 = u32::try_from(byte_start).unwrap_or(u32::MAX);
    let end_u32 = u32::try_from(byte_end).unwrap_or(u32::MAX);
    let remapped = spans
        .iter()
        .filter_map(|span| {
            if span.end_byte <= start_u32 || span.start_byte >= end_u32 {
                return None;
            }
            let s = span.start_byte.max(start_u32).saturating_sub(start_u32);
            let e = span.end_byte.min(end_u32).saturating_sub(start_u32);
            if s >= e {
                return None;
            }
            Some(crate::workbench_app::model::SyntaxSpanView {
                start_byte: s,
                end_byte: e,
                kind: span.kind,
            })
        })
        .collect();
    (clipped, remapped)
}

/// Converts semantic ranges to the 12B ABI and independently validates every cluster edge.
fn paint_spans(
    text: &str,
    source_spans: &[crate::workbench_app::model::SyntaxSpanView],
    styles: &SyntaxStyles,
) -> Option<Vec<TextPaintSpan>> {
    let spans: Vec<TextPaintSpan> = source_spans
        .iter()
        .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, styles.get(span.kind)))
        .collect();
    let boundaries = compute_grapheme_boundaries(text);
    validate_text_paint_spans(text, &spans, &boundaries)
        .ok()
        .map(|()| spans)
}
