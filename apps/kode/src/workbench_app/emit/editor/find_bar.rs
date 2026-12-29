// @author kongweiguang
#![deny(unsafe_code)]

//! Inline Find & Replace bar emission with compact Chinese labels and optional action hooks.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{RenderContext, command_action, icon_button_a11y, spacer, text_button};
use super::find_bar_layout::{budget_find_row, budget_replace_row, find_ui_font_px};
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

/// Optional route bindings for interactive Find & Replace controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindBarActions {
    pub(crate) focus_query: Option<BoundAction>,
    pub(crate) toggle_case: Option<BoundAction>,
    pub(crate) toggle_whole_word: Option<BoundAction>,
    pub(crate) toggle_regex: Option<BoundAction>,
    pub(crate) toggle_in_selection: Option<BoundAction>,
    pub(crate) prev_match: Option<BoundAction>,
    pub(crate) next_match: Option<BoundAction>,
    pub(crate) replace_one: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) close: Option<BoundAction>,
}

/// View projection for the inline Find & Replace bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FindBarProps<'a> {
    pub(crate) query: &'a str,
    pub(crate) replacement: &'a str,
    pub(crate) replace_open: bool,
    pub(crate) focus_replace: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
    pub(crate) in_selection: bool,
    pub(crate) match_status: Option<&'a str>,
    pub(crate) error: Option<&'a str>,
    pub(crate) actions: FindBarActions,
}

impl<'a> FindBarProps<'a> {
    /// Builds minimal find-only props from the existing `Wave6ShellState` fields.
    pub(crate) fn from_wave6_shell(context: &'a RenderContext<'_>) -> Self {
        Self {
            query: context.shell.w6.find_query.as_str(),
            replacement: "",
            replace_open: false,
            focus_replace: false,
            case_sensitive: context.shell.w6.find_case_sensitive,
            whole_word: false,
            regex: false,
            in_selection: false,
            match_status: context.shell.w6.find_match_status.as_deref(),
            error: None,
            actions: FindBarActions::default(),
        }
    }
}

/// Emits the compact rounded Find bar anchored directly at `(x, y, width, height)` with zero
/// outer dialog padding.
pub(crate) fn emit_find_replace_bar_anchored(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    box_rect: (f32, f32, f32, f32),
) {
    emit_find_replace_bar_inner(writer, context, find_node, props, Some(box_rect));
}

#[allow(
    clippy::too_many_lines,
    reason = "Anchored find bar layout plus query, replace, and error rows in one emission pass"
)]
fn emit_find_replace_bar_inner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    box_rect: Option<(f32, f32, f32, f32)>,
) {
    let (row_x, row_y, row_w, row_h) = match box_rect {
        Some((x, y, w, total_h)) => {
            let single_h = if props.replace_open {
                (total_h * 0.5).max(crate::workbench_app::chrome::tokens::FIND_INPUT_BASE_H)
            } else {
                total_h
            };
            (x, y, w, single_h)
        }
        None => (0.0, 0.0, 0.0, 0.0),
    };
    writer.begin_container(find_node, context.styles.shell.editor.find_bar);
    if box_rect.is_some() {
        let _ = kpui::kit::Anchored::apply_box(writer, row_x, row_y, row_w, row_h);
    }
    if let Some(bound) = props.actions.focus_query {
        writer.on_click(bound);
    }
    // The anchored card has a fixed width: budget the free text so the action chips
    // stay inside the card at both standard and narrow editor widths.
    let show_in_selection = row_w >= 420.0;
    let control_count = if show_in_selection { 7 } else { 6 };
    let status = if props.error.is_none() {
        props.match_status
    } else {
        None
    };
    let budget = budget_find_row(row_w, props.query, status, control_count);
    let clipped: String = props.query.chars().take(120).collect();
    let find_placeholder = tr("search-find-short");
    let placeholder_text =
        truncate_prefix_with_ellipsis(&find_placeholder, budget.query_width_px, find_ui_font_px());
    let query_text = if props.query.is_empty() {
        placeholder_text.as_str()
    } else {
        budget.query.as_str()
    };
    let query_fg = if props.query.is_empty() {
        context.styles.text.dim
    } else if !props.focus_replace {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.begin_container(find_node.child(1), context.styles.shell.frame.fit_row);
    writer.a11y(SemanticRole::TextBox, &find_placeholder);
    if let Some(bound) = props.actions.focus_query {
        writer.on_click(bound);
    }
    let find_owns_ime =
        context.shell.active_input == crate::workbench_app::shell_state::ActiveInput::EditorFind;
    emit_find_input_text(
        writer,
        context,
        find_node.child(1).child(1),
        clipped.as_str(),
        query_text,
        query_fg,
        find_owns_ime && !props.focus_replace,
    );
    writer.end();
    spacer(writer, context, find_node.child(3));
    if props.error.is_none()
        && let Some(status) = budget.status.as_deref()
    {
        writer.text_styled(find_node.child(4), context.styles.text.muted, status);
    }
    emit_find_bar_controls(writer, context, find_node, props, show_in_selection);
    writer.end();
    if props.replace_open {
        let repl_y = row_y + row_h;
        emit_find_replace_row(
            writer,
            context,
            find_replace_row_key(find_node),
            props,
            row_w,
            find_owns_ime && props.focus_replace,
            box_rect.is_some().then_some((row_x, repl_y, row_w, row_h)),
        );
    }
    if let Some(error) = props.error
        && box_rect.is_some()
    {
        let err_y = if props.replace_open {
            row_y + row_h * 2.0
        } else {
            row_y + row_h
        };
        emit_find_error_row(
            writer,
            context,
            find_error_row_key(find_node),
            error,
            (row_x, err_y, row_w),
        );
    }
}

/// Returns the dedicated sibling `NodeKey` for the second-row Replace bar (`BUG-P78-FIND-REPLACE-OVERFLOW`).
#[must_use]
pub(crate) const fn find_replace_row_key(find_node: NodeKey) -> NodeKey {
    find_node.child(31)
}

/// Emits the second-row Replace input and `Replace` / `All` buttons so Row 1 never overflows.
fn emit_find_replace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    repl_node: NodeKey,
    props: &FindBarProps<'_>,
    row_w: f32,
    owns_ime: bool,
    rect: Option<(f32, f32, f32, f32)>,
) {
    writer.begin_container(repl_node, context.styles.shell.editor.find_bar);
    writer.on_click(command_action(context, Command::Noop));
    if let Some((x, y, w, h)) = rect {
        let _ = kpui::kit::Anchored::apply_box(writer, x, y, w, h);
    }
    let repl_clipped: String = props.replacement.chars().take(80).collect();
    let repl_placeholder = tr("search-replace-placeholder");
    let replace_one = tr("search-replace-one");
    let replace_all = tr("search-replace-all-short");
    let labels = [replace_one.as_str(), replace_all.as_str()];
    let placeholder_text = budget_replace_row(row_w, &repl_placeholder, &labels);
    let repl_display = budget_replace_row(row_w, &repl_clipped, &labels);
    let repl_text = if props.replacement.is_empty() {
        placeholder_text.as_str()
    } else {
        repl_display.as_str()
    };
    let repl_fg = if props.replacement.is_empty() {
        context.styles.text.dim
    } else if props.focus_replace {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    emit_find_input_text(
        writer,
        context,
        repl_node.child(1),
        repl_clipped.as_str(),
        repl_text,
        repl_fg,
        owns_ime,
    );
    spacer(writer, context, repl_node.child(2));
    emit_compact_button(
        writer,
        context,
        repl_node.child(3),
        &replace_one,
        props.actions.replace_one,
    );
    emit_compact_button(
        writer,
        context,
        repl_node.child(4),
        &replace_all,
        props.actions.replace_all,
    );
    writer.end();
}

/// Emits a Find/Replace text field with inline IME preedit when that field owns composition.
fn emit_find_input_text(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    raw_value: &str,
    display_text: &str,
    fg: kpui::prelude::StyleId,
    owns_ime: bool,
) {
    if owns_ime && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty()) {
        crate::workbench_app::emit::editor::ime_preedit::emit_field_with_preedit(
            writer,
            context,
            node,
            raw_value,
            context.styles.text.body,
            ime,
        );
    } else {
        writer.text_styled(node, fg, display_text);
    }
}

/// Returns the dedicated sibling `NodeKey` for the second-row Find error banner.
#[must_use]
pub(crate) const fn find_error_row_key(find_node: NodeKey) -> NodeKey {
    find_node.child(30)
}

/// Emits long regex/search errors on a dedicated row below the Find bar so buttons never clip.
fn emit_find_error_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    err_node: NodeKey,
    error: &str,
    pos_and_width: (f32, f32, f32),
) {
    let (x, y, w) = pos_and_width;
    let err_h = crate::workbench_app::chrome::tokens::FIND_INPUT_BASE_H;
    let clipped = truncate_find_error(error, 64);
    writer.begin_container(err_node, context.styles.shell.editor.find_bar);
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, w, err_h);
    writer.text_styled(err_node.child(1), context.styles.text.error, &clipped);
    writer.end();
}

/// Truncates a Find error message safely on Unicode scalar boundaries with an ellipsis.
#[must_use]
pub(crate) fn truncate_find_error(error: &str, max_chars: usize) -> String {
    if error.chars().count() <= max_chars {
        return error.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = error.chars().take(keep).collect();
    out.push('…');
    out
}

/// Emits option toggle chips and navigation/replace/close action buttons.
fn emit_find_bar_controls(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    show_in_selection: bool,
) {
    // Compact 22px chips keep the anchored card from overflowing: wide generic
    // pills previously pushed the trailing navigation buttons out of the card.
    emit_toggle_chip_compact(writer, context, find_node.child(10), ("Aa", "editor-find-case-sensitive"), props.case_sensitive, props.actions.toggle_case);
    emit_toggle_chip_compact(writer, context, find_node.child(11), ("ab", "editor-find-whole-word"), props.whole_word, props.actions.toggle_whole_word);
    emit_toggle_chip_compact(writer, context, find_node.child(12), (".*", "editor-find-regex"), props.regex, props.actions.toggle_regex);
    if show_in_selection {
        emit_optional_text_button(
            writer,
            context,
            find_node.child(18),
            &tr("search-in-selection-short"),
            props.in_selection,
            props.actions.toggle_in_selection,
        );
    }
    emit_action_icon(writer, context, find_node.child(13), KodeIcon::ArrowUp, "editor-find-prev", props.actions.prev_match);
    emit_action_icon(writer, context, find_node.child(14), KodeIcon::ArrowDown, "editor-find-next", props.actions.next_match);
    emit_action_icon(writer, context, find_node.child(17), KodeIcon::Close, "editor-find-close", props.actions.close);
}

/// Emits one compact 22px toggle chip with a localized accessible name when wired.
fn emit_toggle_chip_compact(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    labels: (&str, &str),
    active: bool,
    action: Option<BoundAction>,
) {
    let (label, a11y_key) = labels;
    let fg = if active { context.styles.text.accent } else { context.styles.text.dim };
    if let Some(bound) = action {
        writer.begin_container(node, context.styles.shell.controls.header_icon_button);
        writer.on_click(bound);
        writer.a11y(SemanticRole::Button, &tr(a11y_key));
        writer.text_styled(node.child(1), fg, label);
        writer.end();
    } else if active {
        writer.text_styled(node, fg, label);
    }
}

/// Emits one compact square action icon (prev/next/close) with a localized button name.
fn emit_action_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    a11y_key: &str,
    action: Option<BoundAction>,
) {
    if let Some(bound) = action {
        icon_button_a11y(
            writer,
            node,
            context.styles.shell.controls.header_icon_button,
            icon,
            context.styles.text.muted,
            bound,
            (SemanticRole::Button, &tr(a11y_key)),
        );
    }
}

/// Emits a compact fit-content text button when its route binding is wired.
fn emit_optional_text_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    action: Option<BoundAction>,
) {
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    if let Some(bound) = action {
        text_button(
            writer,
            node,
            context.styles.shell.frame.fit_row,
            label,
            fg,
            bound,
        );
    }
}

/// Emits a compact fit-content Replace/All button so the row never overflows.
fn emit_compact_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    action: Option<BoundAction>,
) {
    if let Some(bound) = action {
        text_button(
            writer,
            node,
            context.styles.shell.frame.fit_row,
            label,
            context.styles.text.body,
            bound,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_error_row_uses_separate_key_and_truncates_safely() {
        let base = NodeKey::from_str("kode/editor/find-card");
        assert_ne!(find_error_row_key(base), base);
        assert_ne!(find_error_row_key(base), base.child(4));
        assert_ne!(find_replace_row_key(base), base);
        assert_ne!(find_replace_row_key(base), find_error_row_key(base));

        let long_err = "Invalid regex or document exceeds limit: search pattern is malformed with trailing bracket";
        let clipped = truncate_find_error(long_err, 64);
        assert!(clipped.ends_with('…'));
        assert_eq!(clipped.chars().count(), 64);

        let cjk_err = "正则表达式无效：请检查方括号与转义字符是否完整闭合再重试";
        let clipped_cjk = truncate_find_error(cjk_err, 10);
        assert!(clipped_cjk.ends_with('…'));
        assert_eq!(clipped_cjk.chars().count(), 10);
    }
}
