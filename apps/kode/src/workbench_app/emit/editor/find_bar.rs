// @author kongweiguang
#![deny(unsafe_code)]

//! Inline Find & Replace bar emission with compact Chinese labels and optional action hooks.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::super::common::{RenderContext, spacer, text_button};
use crate::workbench_app::i18n::tr;

/// Optional route bindings for interactive Find & Replace controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindBarActions {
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

fn emit_find_replace_bar_inner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
    box_rect: Option<(f32, f32, f32, f32)>,
) {
    writer.begin_container(find_node, context.styles.shell.editor.find_bar);
    if let Some((x, y, w, h)) = box_rect {
        let _ = kpui::kit::Anchored::apply_box(writer, x, y, w, h);
    }
    let clipped: String = props.query.chars().take(120).collect();
    let find_placeholder = tr("search-find-short");
    let query_text = if props.query.is_empty() {
        find_placeholder.as_str()
    } else {
        clipped.as_str()
    };
    let query_fg = if props.query.is_empty() {
        context.styles.text.dim
    } else if !props.focus_replace {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.text_styled(find_node.child(1), query_fg, query_text);
    if props.replace_open {
        let repl_clipped: String = props.replacement.chars().take(80).collect();
        let repl_placeholder = tr("search-replace-placeholder");
        let repl_text = if props.replacement.is_empty() {
            repl_placeholder.as_str()
        } else {
            repl_clipped.as_str()
        };
        let repl_fg = if props.replacement.is_empty() {
            context.styles.text.dim
        } else if props.focus_replace {
            context.styles.text.body
        } else {
            context.styles.text.muted
        };
        writer.text_styled(find_node.child(2), repl_fg, repl_text);
    }
    spacer(writer, context, find_node.child(3));
    if let Some(error) = props.error {
        writer.text_styled(find_node.child(4), context.styles.text.error, error);
    } else if let Some(status) = props.match_status {
        writer.text_styled(find_node.child(4), context.styles.text.muted, status);
    }
    emit_find_bar_controls(writer, context, find_node, props);
    writer.end();
}

/// Emits option toggle chips and navigation/replace/close action buttons.
fn emit_find_bar_controls(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: NodeKey,
    props: &FindBarProps<'_>,
) {
    emit_toggle_chip(
        writer,
        context,
        find_node.child(10),
        "Aa",
        props.case_sensitive,
        props.actions.toggle_case,
    );
    emit_toggle_chip(
        writer,
        context,
        find_node.child(11),
        "ab",
        props.whole_word,
        props.actions.toggle_whole_word,
    );
    emit_toggle_chip(
        writer,
        context,
        find_node.child(12),
        ".*",
        props.regex,
        props.actions.toggle_regex,
    );
    emit_toggle_chip(
        writer,
        context,
        find_node.child(18),
        &tr("search-in-selection-short"),
        props.in_selection,
        props.actions.toggle_in_selection,
    );
    emit_optional_button(
        writer,
        context,
        find_node.child(13),
        "↑",
        props.actions.prev_match,
    );
    emit_optional_button(
        writer,
        context,
        find_node.child(14),
        "↓",
        props.actions.next_match,
    );
    if props.replace_open {
        emit_optional_button(
            writer,
            context,
            find_node.child(15),
            &tr("search-replace-one"),
            props.actions.replace_one,
        );
        emit_optional_button(
            writer,
            context,
            find_node.child(16),
            &tr("search-replace-all-short"),
            props.actions.replace_all,
        );
    }
    emit_optional_button(
        writer,
        context,
        find_node.child(17),
        "×",
        props.actions.close,
    );
}

/// Emits an active/inactive toggle chip, clickable when a route binding is supplied.
fn emit_toggle_chip(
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
            context.styles.shell.controls.button_for(label, active),
            label,
            fg,
            bound,
        );
    } else if active {
        writer.text_styled(node, fg, label);
    }
}

/// Emits a compact action button only when the Integration Owner wired its route binding.
fn emit_optional_button(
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
            context.styles.shell.controls.button_for(label, false),
            label,
            context.styles.text.muted,
            bound,
        );
    }
}
