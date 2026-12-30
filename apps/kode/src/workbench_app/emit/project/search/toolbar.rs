// @author kongweiguang
#![deny(unsafe_code)]

//! Compact search toolbar, `Aa`/`\b`/`.*` chips, `GlobFilter` inputs, and expandable Replace row.

use crate::icons::KodeIcon;
use kode_core::i18n::ArgValue;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::{
    RenderContext, command_action, icon_button_a11y, spacer, text_button,
};
use super::SearchPanelActions;
use super::styles::SearchPanelStyles;
use crate::search_panel::modal_state::SearchModalState;
use crate::search_panel::single_line_input::SingleLineInput;
use crate::search_panel::view_state::{SearchFilterState, SearchReplaceUiState};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Compact option chip descriptor sized around `24x22px` for search matching toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SearchOptionChip {
    pub(crate) label: &'static str,
    pub(crate) active: bool,
    pub(crate) wide: bool,
}

/// Matching toggle flags controlling the three compact search option chips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchMatchFlags {
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
}

/// Returns the three compact matching chips in canonical visual order.
#[must_use]
pub(crate) fn option_chips(flags: SearchMatchFlags) -> [SearchOptionChip; 3] {
    [
        SearchOptionChip {
            label: "Aa",
            active: flags.case_sensitive,
            wide: false,
        },
        SearchOptionChip {
            label: "\\b",
            active: flags.whole_word,
            wide: false,
        },
        SearchOptionChip {
            label: ".*",
            active: flags.regex,
            wide: false,
        },
    ]
}

/// Emits the query input bar with inline compact `Aa`/`\b`/`.*` chips and filter/replace toggles.
#[allow(
    clippy::too_many_arguments,
    reason = "Flat toolbar emitter passes borrowed search state and summary string directly"
)]
pub(super) fn emit_query_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    panel_styles: &SearchPanelStyles,
    filters: &SearchFilterState,
    replace: &SearchReplaceUiState,
    actions: &SearchPanelActions,
    inline_summary: Option<&str>,
) {
    writer.container(
        node.child(1),
        context.styles.shell.frame.fit_row,
        |writer| {
            emit_optional_icon(
                writer,
                context,
                node.child(10),
                if replace.expanded {
                    KodeIcon::ChevronDown
                } else {
                    KodeIcon::ChevronRight
                },
                replace.expanded,
                actions.toggle_replace,
                "Toggle Replace",
            );
            writer.begin_container(node.child(2), context.styles.shell.dock.input);
            writer.on_click(command_action(context, Command::FocusSearch));
            writer.icon_source(node.child(3), KodeIcon::Search.source(), context.styles.text.muted);
            if context.shell.active_input == crate::workbench_app::shell_state::ActiveInput::Search
                && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty())
            {
                crate::workbench_app::emit::editor::ime_preedit::emit_field_with_preedit(
                    writer,
                    context,
                    node.child(4),
                    &context.shell.search_query,
                    context.styles.text.body,
                    ime,
                );
            } else if context.shell.search_query.is_empty() {
                let placeholder = tr("search-in-project-placeholder");
                writer.text_styled(node.child(4), context.styles.text.dim, &placeholder);
            } else {
                writer.text_styled(
                    node.child(4),
                    context.styles.text.body,
                    &context.shell.search_query,
                );
            }
            writer.end();
        },
    );
    emit_option_chip_row(
        writer,
        context,
        node,
        panel_styles,
        filters,
        actions,
        inline_summary,
    );
}

/// Emits the compact `Aa`/`\b`/`.*` chips alongside filter, Expand/Collapse All, and summary.
fn emit_option_chip_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    panel_styles: &SearchPanelStyles,
    filters: &SearchFilterState,
    actions: &SearchPanelActions,
    inline_summary: Option<&str>,
) {
    let chips = option_chips(SearchMatchFlags {
        case_sensitive: context.shell.search_case_sensitive,
        whole_word: context.shell.search_whole_word,
        regex: context.shell.search_regex,
    });
    let commands = [
        Command::ToggleSearchCase,
        Command::ToggleSearchWholeWord,
        Command::ToggleSearchRegex,
    ];
    let filter_a11y = tr("search-filter-popover-a11y");
    writer.container(
        node.child(5),
        context.styles.shell.frame.fit_row,
        |writer| {
            for (index, (chip, command)) in chips.into_iter().zip(commands).enumerate() {
                emit_compact_chip(
                    writer,
                    context,
                    node.child(6 + index as u64),
                    panel_styles,
                    chip,
                    command_action(context, command),
                );
            }
            emit_compact_chip(
                writer,
                context,
                node.child(15),
                panel_styles,
                SearchOptionChip { label: "Ign", active: context.shell.w6.search_view.scope.include_ignored, wide: true },
                command_action(context, Command::SearchToggleIncludeIgnored),
            );
            emit_optional_icon(writer, context, node.child(11), KodeIcon::Sliders, filters.open || filters.has_active_filter(), actions.toggle_filters, &filter_a11y);
            emit_optional_icon(writer, context, node.child(12), KodeIcon::CollapseAll, false, actions.collapse_all, "Collapse All");
            emit_optional_icon(writer, context, node.child(13), KodeIcon::ExpandAll, false, actions.expand_all, "Expand All");
            emit_optional_icon(writer, context, node.child(14), KodeIcon::ListFlat, false, actions.toggle_view_mode, "Toggle Flat View");
            if let Some(summary) = inline_summary {
                spacer(writer, context, node.child(16));
                writer.text_styled(node.child(60), context.styles.text.dim, summary);
            }
        },
    );
}

/// Emits include and exclude `GlobFilter` input descriptors when open or populated.
pub(super) fn emit_glob_filter_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    filters: &SearchFilterState,
    modal: &SearchModalState,
    actions: &SearchPanelActions,
) {
    if !filters.open && !filters.has_active_filter() {
        return;
    }
    use crate::workbench_app::shell_state::ActiveInput;
    emit_input_row(
        writer,
        context,
        node.child(30),
        &tr("search-glob-include"),
        &filters.include_spec,
        &modal.include_input,
        context.shell.active_input == ActiveInput::SearchInclude,
        actions.focus_include_glob,
    );
    emit_input_row(
        writer,
        context,
        node.child(35),
        &tr("search-glob-exclude"),
        &filters.exclude_spec,
        &modal.exclude_input,
        context.shell.active_input == ActiveInput::SearchExclude,
        actions.focus_exclude_glob,
    );
}

/// Emits the expandable Replace input row, action pills, confirmation prompt, and report banner.
#[allow(clippy::too_many_arguments, reason = "Flat toolbar emitter passes borrowed state without allocation")]
pub(super) fn emit_replace_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    replace: &SearchReplaceUiState,
    modal: &SearchModalState,
    actions: &SearchPanelActions,
    matched_files: usize,
    matched_hits: usize,
) {
    if replace.expanded {
        use crate::workbench_app::shell_state::ActiveInput;
        emit_input_row(
            writer,
            context,
            node.child(40),
            &tr("search-replace-placeholder"),
            &replace.replacement,
            &modal.replace_input,
            context.shell.active_input == ActiveInput::SearchReplace,
            actions.focus_replace,
        );
        let replace_allowed = modal.can_replace_all(matched_hits);
        let show_bar_buttons = actions.replace_current.is_some() || actions.replace_all.is_some();
        writer.container(
            node.child(45),
            context.styles.shell.frame.fit_row,
            |writer| {
                emit_compact_chip(
                    writer,
                    context,
                    node.child(48),
                    &context.styles.search_panel,
                    SearchOptionChip {
                        label: "AB",
                        active: replace.preserve_case,
                        wide: false,
                    },
                    command_action(context, Command::SearchTogglePreserveCase),
                );
                if show_bar_buttons {
                    emit_replace_action_button(
                        writer,
                        context,
                        node.child(46),
                        &tr("search-replace-one"),
                        false,
                        replace_allowed.then_some(actions.replace_current).flatten(),
                    );
                    emit_replace_action_button(
                        writer,
                        context,
                        node.child(47),
                        &tr("search-replace-all"),
                        replace_allowed,
                        replace_allowed.then_some(actions.replace_all).flatten(),
                    );
                }
            },
        );
        if let Some((files, hits)) = replace.confirm_pending {
            emit_replace_confirm(writer, context, node, replace, actions, files, hits);
        }
    }
    if let Some(status) = &replace.status_message {
        let style = if replace
            .last_report
            .as_ref()
            .is_some_and(|report| report.has_issues())
        {
            context.styles.text.warn
        } else {
            context.styles.text.muted
        };
        writer.text_styled(node.child(56), style, status);
    } else if replace.expanded && matched_files > 0 && matched_hits == 0 {
        let empty = tr("search-replace-no-matches");
        writer.text_styled(node.child(56), context.styles.text.dim, &empty);
    }
}

/// Emits the inline confirmation prompt and non-mutating before/after preview for Replace All.
fn emit_replace_confirm(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    replace: &SearchReplaceUiState,
    actions: &SearchPanelActions,
    files: usize,
    hits: usize,
) {
    let prompt = tr_args(
        "search-replace-confirm-prompt",
        &[
            ("files", ArgValue::Int(files as i64)),
            ("hits", ArgValue::Int(hits as i64)),
        ],
    );
    writer.container(node.child(50), context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(node.child(51), context.styles.text.warn, &prompt);
        if let Some(preview) = &replace.preview {
            let mut row_slot = 500_u64;
            for file in preview.files.iter().take(4) {
                writer.text_styled(
                    node.child(row_slot),
                    context.styles.text.dim,
                    &file.relative_path,
                );
                row_slot += 1;
                for diff in file.diffs.iter().take(2) {
                    let before = format!("{}: - {}", diff.line, diff.before);
                    let after = format!("{}: + {}", diff.line, diff.after);
                    writer.text_styled(node.child(row_slot), context.styles.text.error, &before);
                    writer.text_styled(node.child(row_slot + 1), context.styles.text.accent, &after);
                    row_slot += 2;
                }
            }
        }
        writer.container(node.child(52), context.styles.shell.frame.fit_row, |writer| {
            emit_optional_text_button(writer, context, node.child(53), &tr("search-replace-confirm"), true, actions.confirm_replace_all);
            emit_optional_text_button(writer, context, node.child(54), &tr("search-replace-cancel"), false, actions.cancel_replace_all);
        });
    });
}

/// Emits one compact `24x22px` toggle chip with crisp active contrast.
fn emit_compact_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    panel_styles: &SearchPanelStyles,
    chip: SearchOptionChip,
    action: BoundAction,
) {
    let style = match (chip.wide, chip.active) {
        (false, false) => panel_styles.chip_idle,
        (false, true) => panel_styles.chip_active,
        (true, false) => panel_styles.chip_wide_idle,
        (true, true) => panel_styles.chip_wide_active,
    };
    let foreground = if chip.active {
        context.styles.text.white
    } else {
        context.styles.text.muted
    };
    text_button(writer, node, style, chip.label, foreground, action);
}

/// Emits one optional compact icon control with button semantics when a route binding is supplied.
fn emit_optional_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    active: bool,
    action: Option<BoundAction>,
    a11y_label: &str,
) {
    let Some(bound) = action else {
        return;
    };
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    icon_button_a11y(
        writer,
        node,
        context.styles.shell.controls.header_icon_button,
        icon,
        fg,
        bound,
        (SemanticRole::Button, a11y_label),
    );
}

/// Emits one labeled glob or replace input row descriptor with caret/selection support.
#[allow(clippy::too_many_arguments, reason = "Flat input row emitter passes borrowed slices directly")]
fn emit_input_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    placeholder: &str,
    value: &str,
    input: &SingleLineInput,
    focused: bool,
    focus_action: Option<BoundAction>,
) {
    writer.begin_container(node, context.styles.shell.dock.input);
    if let Some(bound) = focus_action {
        writer.on_click(bound);
    }
    let display_val = if input.text().is_empty() && !value.is_empty() {
        value
    } else {
        input.text()
    };
    if display_val.is_empty() {
        if focused {
            writer.text_static(node.child(1), context.styles.text.accent, "|");
        } else {
            writer.text_styled(node.child(1), context.styles.text.dim, placeholder);
        }
    } else if focused {
        let (prefix, selected, suffix) = input.render_parts();
        if selected.is_empty() {
            let text = format!("{prefix}|{suffix}");
            writer.text_styled(node.child(1), context.styles.text.body, &text);
        } else {
            let text = format!("{prefix}[{selected}]{suffix}");
            writer.text_styled(node.child(1), context.styles.text.accent, &text);
        }
    } else {
        writer.text_styled(node.child(1), context.styles.text.body, display_val);
    }
    writer.end();
}

/// Emits a Replace action pill button, rendered dimmed without a click binding when `None`.
fn emit_replace_action_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    primary: bool,
    action: Option<BoundAction>,
) {
    if let Some(bound) = action {
        emit_optional_text_button(writer, context, node, label, primary, Some(bound));
        return;
    }
    writer.begin_container(node, context.styles.shell.controls.button_for(label, false));
    writer.text_styled(node.child(1), context.styles.text.dim, label);
    writer.end();
}

/// Emits a pill action button when its route binding is wired by the Integration Owner.
fn emit_optional_text_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    primary: bool,
    action: Option<BoundAction>,
) {
    let Some(bound) = action else {
        return;
    };
    let fg = if primary {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    text_button(
        writer,
        node,
        context.styles.shell.controls.button_for(label, primary),
        label,
        fg,
        bound,
    );
}
