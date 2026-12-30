// @author kongweiguang
#![deny(unsafe_code)]

//! Docked full-width inline Find & Replace bar emission directly below the editor tab bar.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{RenderContext, command_action, icon_button_a11y, text_button};
use super::find_bar_layout::{budget_find_row, budget_replace_row, find_ui_font_px};
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::ActiveInput;

/// Optional route bindings for interactive Find & Replace controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindBarActions {
    pub(crate) focus_query: Option<BoundAction>,
    pub(crate) focus_replace: Option<BoundAction>,
    pub(crate) toggle_case: Option<BoundAction>,
    pub(crate) toggle_whole_word: Option<BoundAction>,
    pub(crate) toggle_regex: Option<BoundAction>,
    pub(crate) toggle_preserve_case: Option<BoundAction>,
    pub(crate) toggle_in_selection: Option<BoundAction>,
    pub(crate) prev_match: Option<BoundAction>,
    pub(crate) next_match: Option<BoundAction>,
    pub(crate) replace_one: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) close: Option<BoundAction>,
}

/// View projection for the docked full-width Find & Replace bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FindBarProps<'a> {
    pub(crate) query: &'a str,
    pub(crate) replacement: &'a str,
    pub(crate) replace_open: bool,
    pub(crate) focus_replace: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
    pub(crate) preserve_case: bool,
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
            preserve_case: false,
            in_selection: false,
            match_status: context.shell.w6.find_match_status.as_deref(),
            error: None,
            actions: FindBarActions::default(),
        }
    }
}

/// Emits the docked full-width Find & Replace bar in normal vertical flow below the tab bar.
///
/// Rendering as a normal `FlexCol` child inside `kode/editor/card` pushes the code canvas
/// down by `32px` (Find) or `62px` (Find + Replace) so line 1 of code is never covered and
/// pointer hit-testing stays pixel-accurate via committed row bounds.
pub(crate) fn emit_find_replace_bar_docked(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    bar_width_px: f32,
) {
    let es = &context.styles.shell.editor;
    let find_owns_ime = context.shell.active_input == ActiveInput::EditorFind;
    let show_in_selection = bar_width_px >= 400.0;
    let control_count = if show_in_selection { 7 } else { 6 };
    let status = if props.error.is_none() {
        props.match_status
    } else {
        None
    };
    let budget = budget_find_row(bar_width_px, props.query, status, control_count);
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
    let query_input_style = if find_owns_ime && !props.focus_replace {
        es.find_bar_input_focused
    } else {
        es.find_bar_input
    };

    writer.begin_container(find_node, es.find_bar);
    // Row 1 (32px): leading search icon | recessed Find input | Cc W .* | X/Y | up down | x.
    writer.container(find_node.child(20), es.find_bar_row, |writer| {
        writer.container(find_node.child(2), es.find_bar_leading_slot, |writer| {
            writer.icon_source(
                find_node.child(2).child(1),
                KodeIcon::Search.source(),
                context.styles.text.muted,
            );
        });
        writer.begin_container(find_node.child(1), query_input_style);
        writer.a11y(SemanticRole::TextBox, &find_placeholder);
        if let Some(bound) = props.actions.focus_query {
            writer.on_click(bound);
        }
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
        emit_option_chips(writer, context, find_node, props, show_in_selection);
        if let Some(status_text) = budget.status.as_deref() {
            let status_style = find_bar_status_style(context, props.query, status);
            writer.text_styled(find_node.child(4), status_style, status_text);
        }
        emit_action_icon(writer, context, find_node.child(13), KodeIcon::ArrowUp, "editor-find-prev", props.actions.prev_match);
        emit_action_icon(writer, context, find_node.child(14), KodeIcon::ArrowDown, "editor-find-next", props.actions.next_match);
        emit_action_icon(writer, context, find_node.child(17), KodeIcon::Close, "editor-find-close", props.actions.close);
    });
    if props.replace_open {
        emit_find_replace_row(
            writer,
            context,
            find_replace_row_key(find_node),
            props,
            bar_width_px,
            find_owns_ime && props.focus_replace,
        );
    }
    if let Some(error) = props.error {
        emit_find_error_row(writer, context, find_error_row_key(find_node), error);
    }
    writer.end();
}

/// Returns the dedicated child `NodeKey` for the second-row Replace bar.
#[must_use]
pub(crate) const fn find_replace_row_key(find_node: NodeKey) -> NodeKey {
    find_node.child(31)
}

/// Emits the second-row Replace input and `Replace` / `Replace All` buttons aligned under Row 1.
fn emit_find_replace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    repl_node: NodeKey,
    props: &FindBarProps<'_>,
    row_w: f32,
    owns_ime: bool,
) {
    let es = &context.styles.shell.editor;
    writer.container(repl_node, es.find_bar_replace_row, |writer| {
        // Reserve leading search icon width so Replace input aligns vertically with Find input.
        writer.begin_container(repl_node.child(5), es.find_bar_leading_slot);
        writer.end();

        let repl_clipped: String = props.replacement.chars().take(80).collect();
        let repl_placeholder = tr("search-replace-placeholder");
        let replace_one = tr("search-replace-one");
        let replace_all = tr("search-replace-all-short");
        let labels = ["AA", replace_one.as_str(), replace_all.as_str()];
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
        let repl_input_style = if owns_ime {
            es.find_bar_input_focused
        } else {
            es.find_bar_input
        };
        writer.begin_container(repl_node.child(1), repl_input_style);
        writer.a11y(SemanticRole::TextBox, &repl_placeholder);
        writer.on_click(
            props
                .actions
                .focus_replace
                .unwrap_or_else(|| command_action(context, Command::Noop)),
        );
        emit_find_input_text(
            writer,
            context,
            repl_node.child(1).child(1),
            repl_clipped.as_str(),
            repl_text,
            repl_fg,
            owns_ime,
        );
        writer.end();
        emit_toggle_chip_role(writer, context, repl_node.child(2), ("AA", "editor-find-preserve-case"), SemanticRole::CheckBox, props.preserve_case, props.actions.toggle_preserve_case);
        emit_replace_button(writer, context, repl_node.child(3), &replace_one, props.actions.replace_one);
        emit_replace_button(writer, context, repl_node.child(4), &replace_all, props.actions.replace_all);
    });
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

/// Returns the dedicated child `NodeKey` for the inline regex/search error row.
#[must_use]
pub(crate) const fn find_error_row_key(find_node: NodeKey) -> NodeKey {
    find_node.child(30)
}

/// Emits long regex/search errors cleanly below the input rows without clipping controls.
fn emit_find_error_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    err_node: NodeKey,
    error: &str,
) {
    let clipped = truncate_find_error(error, 96);
    writer.container(err_node, context.styles.shell.editor.find_bar_error_row, |writer| {
        writer.text_styled(err_node.child(1), context.styles.text.error, &clipped);
    });
}

/// Returns `true` when the Find bar counter represents a zero-match state for a non-empty query.
#[must_use]
pub(crate) fn is_no_results_status(query: &str, status: Option<&str>) -> bool {
    if query.is_empty() {
        return false;
    }
    let Some(text) = status.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if matches!(text, "0/0" | "0 / 0") {
        return true;
    }
    let zero_label = crate::workbench_app::input::find_no_results_label();
    text == zero_label || text == tr("search-no-results")
}

/// Selects error ink for zero-match Find counters and muted ink for normal `X/Y` counters.
#[inline]
#[must_use]
pub(crate) fn find_bar_status_style(
    context: &RenderContext<'_>,
    query: &str,
    status: Option<&str>,
) -> kpui::prelude::StyleId {
    if is_no_results_status(query, status) {
        context.styles.text.error
    } else {
        context.styles.text.muted
    }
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

/// Emits `Cc`, `W`, `.*`, and optional `In Selection` toggle chips.
fn emit_option_chips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    show_in_selection: bool,
) {
    emit_toggle_chip(writer, context, find_node.child(10), ("Cc", "editor-find-case-sensitive"), props.case_sensitive, props.actions.toggle_case);
    emit_toggle_chip(writer, context, find_node.child(11), ("W", "editor-find-whole-word"), props.whole_word, props.actions.toggle_whole_word);
    emit_toggle_chip(writer, context, find_node.child(12), (".*", "editor-find-regex"), props.regex, props.actions.toggle_regex);
    if show_in_selection {
        emit_toggle_chip_role(
            writer,
            context,
            find_node.child(18),
            (&tr("search-in-selection-short"), "editor-find-in-selection"),
            SemanticRole::CheckBox,
            props.in_selection,
            props.actions.toggle_in_selection,
        );
    }
}

/// Emits one compact toggle chip with a localized accessible name when wired.
fn emit_toggle_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    labels: (&str, &str),
    active: bool,
    action: Option<BoundAction>,
) {
    emit_toggle_chip_role(writer, context, node, labels, SemanticRole::Button, active, action);
}

/// Emits one compact toggle chip with an explicit semantic role and localized accessible name.
fn emit_toggle_chip_role(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    labels: (&str, &str),
    role: SemanticRole,
    active: bool,
    action: Option<BoundAction>,
) {
    let (label, a11y_key) = labels;
    let es = &context.styles.shell.editor;
    let style = if active { es.find_bar_chip_active } else { es.find_bar_chip };
    let fg = if active { context.styles.text.body } else { context.styles.text.muted };
    if let Some(bound) = action {
        writer.begin_container(node, style);
        writer.on_click(bound);
        writer.a11y(role, &tr(a11y_key));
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

/// Emits a compact bordered Replace / Replace All button.
fn emit_replace_button(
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
            context.styles.shell.editor.find_bar_btn,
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

    #[test]
    fn no_results_status_detection_distinguishes_zero_match_from_normal_counter() {
        let zero = crate::workbench_app::input::find_no_results_label();
        assert!(is_no_results_status("missing", Some(&zero)));
        assert!(is_no_results_status("missing", Some("0/0")));
        assert!(is_no_results_status("missing", Some("0 / 0")));
        assert!(!is_no_results_status("", Some(&zero)));
        assert!(!is_no_results_status("alpha", Some("3/17")));
        assert!(!is_no_results_status("alpha", None));
    }

    #[test]
    fn find_bar_tokens_meet_wcag_aa_in_dark_and_light_themes() {
        use crate::workbench_app::theme::{DARK, LIGHT};
        use kpui::types::Color;
        let lum = |c: Color| {
            let [r, g, b, _] = c.to_rgba8_premul();
            let chan = |v: u8| {
                let s = f64::from(v) / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
        };
        let blend = |fg: Color, bg: Color| {
            let [fr, fg_, fb, fa] = fg.to_rgba8_premul();
            let [br, bg_, bb, _] = bg.to_rgba8_premul();
            let inv = 1.0 - f64::from(fa) / 255.0;
            let mix = |f: u8, b: u8| (f64::from(f) + f64::from(b) * inv).round().clamp(0.0, 255.0) as u8;
            Color::from_rgba8_premul(mix(fr, br), mix(fg_, bg_), mix(fb, bb), 255)
        };
        let ratio = |a: Color, b: Color| {
            let (l1, l2) = (lum(a), lum(b));
            (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
        };
        for (name, c) in [("dark", DARK), ("light", LIGHT)] {
            let chip_bg = blend(c.accent_soft, c.dock);
            let err_r = ratio(c.err, c.dock);
            let chip_active_r = ratio(c.text_body, chip_bg);
            let chip_r = ratio(c.text_muted, c.dock);
            let input_r = ratio(c.text_body, c.input_bg);
            assert!(err_r >= 4.5, "{name} error_row contrast {err_r:.2}");
            assert!(chip_active_r >= 4.5, "{name} chip_active contrast {chip_active_r:.2}");
            assert!(chip_r >= 4.5, "{name} chip contrast {chip_r:.2}");
            assert!(input_r >= 4.5, "{name} input contrast {input_r:.2}");
        }
    }
}
