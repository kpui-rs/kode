// @author kongweiguang
#![deny(unsafe_code)]

//! Rows 1, 2, 3, 4, and 7 for the compact 7-row Find/Replace in Files modal.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::search_panel::modal_state::{FindModalScope, SearchModalField};
use crate::search_panel::single_line_input::SingleLineInput;
use crate::workbench_app::emit::common::{RenderContext, command_action, icon_button_a11y, spacer};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

use super::actions::FindModalAction;
use super::footer::{active_scope_pill_label, emit_checkbox};
use super::{FindInFilesDialogState, format_header_match_summary, modal_action};

/// Applies an in-flow fixed height override without setting `OVERLAY_OFFSET`.
pub(super) fn apply_fixed_h(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(ov) =
        LayoutOverride::new_checked(0.0, height_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(ov);
    }
}

/// Applies an in-flow fixed width and height override in a single `set_layout_override` call.
pub(super) fn apply_fixed_size(writer: &mut SlotWriter, width_px: f32, height_px: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        width_px,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Applies an in-flow fixed width override so measured labels never spill into siblings.
pub(super) fn apply_fixed_w(writer: &mut SlotWriter, width_px: f32) {
    if let Ok(ov) =
        LayoutOverride::new_checked(width_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(ov);
    }
}

/// Computes the horizontal pixel width needed for a tab, pill, or footer button label.
pub(super) fn measured_pill_width(label: &str, pad_total_px: f32, min_px: f32) -> f32 {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let text_w = crate::workbench_app::font_metrics::text_width_px(label, font_px);
    (text_w + pad_total_px).ceil().max(min_px)
}

/// Emits Row 1: bold title + inline match count + `File mask:` checkbox/glob input + funnel + pin.
pub(super) fn emit_compact_header_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    focus_include: Option<BoundAction>,
) {
    let modal = &state.view_state.modal;
    let title = tr(if state.replace_mode {
        "common-find-title-replace"
    } else {
        "common-find-title-find"
    });
    let summary = format_header_match_summary(state, context.view.search.state);
    writer.begin_container(node.child(1), context.styles.shell.dock.header);
    apply_fixed_h(writer, 36.0);
    // Left: title + inline muted match/file count right next to it.
    writer.container(node.child(2), context.styles.shell.frame.fit_row, |lw| {
        lw.text_styled(node.child(3), context.styles.text.title, &title);
        lw.begin_container(node.child(15), context.styles.shell.frame.fit_row);
        apply_fixed_w(lw, 6.0);
        lw.end();
        lw.text_styled(node.child(16), context.styles.text.dim, &summary);
    });
    spacer(writer, context, node.child(4));
    // Right: File mask checkbox + editable/dropdown glob box + filter funnel + pin icon.
    writer.container(node.child(13), context.styles.shell.frame.fit_row, |rw| {
        emit_checkbox(
            rw,
            context,
            node.child(14),
            modal.file_mask_enabled,
            &tr("search-file-mask-label"),
            modal_action(context, FindModalAction::ToggleFileMask),
            &tr("search-file-mask-a11y"),
        );
        emit_file_mask_box(rw, context, node.child(17), state, focus_include);

        let funnel_active = modal.filter_menu_open
            || state.view_state.scope.include_ignored
            || !state.view_state.filters.exclude_spec.trim().is_empty();
        icon_button_a11y(
            rw,
            node.child(12),
            if funnel_active {
                context.styles.search_panel.chip_active
            } else {
                context.styles.shell.controls.header_icon_button
            },
            KodeIcon::Sliders,
            if funnel_active {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            modal_action(context, FindModalAction::ToggleFilterMenu),
            (SemanticRole::ToggleButton, &tr("search-filter-popover-a11y")),
        );
        icon_button_a11y(
            rw,
            node.child(49),
            if modal.pinned {
                context.styles.search_panel.chip_active
            } else {
                context.styles.shell.controls.header_icon_button
            },
            KodeIcon::Pin,
            if modal.pinned {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            modal_action(context, FindModalAction::TogglePin),
            (SemanticRole::ToggleButton, &tr("search-pin-a11y")),
        );
    });
    writer.end();
}

/// Emits the compact header file mask glob input and dropdown chevron trigger.
fn emit_file_mask_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    mask_box: NodeKey,
    state: &FindInFilesDialogState<'_>,
    focus_include: Option<BoundAction>,
) {
    let modal = &state.view_state.modal;
    let mask_focused = modal.file_mask_enabled && modal.focused_field == SearchModalField::Include;
    let box_style = if mask_focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(mask_box, box_style);
    apply_fixed_size(writer, 152.0, 22.0);
    if let Some(act) = focus_include
        && modal.file_mask_enabled
    {
        writer.on_click(act);
    } else {
        writer.on_click(modal_action(context, FindModalAction::ToggleFileMask));
    }
    if mask_focused {
        emit_editable_text(
            writer,
            context,
            mask_box.child(1),
            &state.view_state.filters.include_spec,
            &modal.include_input,
            true,
            "*.rs",
        );
    } else {
        let mask_text = if state.view_state.filters.include_spec.is_empty() {
            "*.rs"
        } else {
            state.view_state.filters.include_spec.as_str()
        };
        let fg = if !modal.file_mask_enabled || state.view_state.filters.include_spec.is_empty() {
            context.styles.text.dim
        } else {
            context.styles.text.body
        };
        writer.text_styled(mask_box.child(1), fg, mask_text);
    }
    spacer(writer, context, mask_box.child(2));
    let dd_node = mask_box.child(3);
    writer.begin_container(dd_node, context.styles.shell.controls.header_icon_button);
    apply_fixed_size(writer, 16.0, 18.0);
    writer.on_click(modal_action(context, FindModalAction::ToggleFileMaskMenu));
    writer.a11y(SemanticRole::Button, &tr("search-file-mask-dropdown-a11y"));
    writer.icon_source(dd_node.child(1), KodeIcon::ChevronDown.source(), context.styles.text.muted);
    writer.end();
    writer.end();
}

/// Emits Row 2: full-width Find input box with left history trigger and inline `x | Cc | W | .*`.
pub(super) fn emit_query_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
) {
    let modal = &state.view_state.modal;
    let query_focused = modal.focused_field == SearchModalField::Query;
    writer.begin_container(node.child(5), context.styles.shell.dock.header);
    apply_fixed_h(writer, 34.0);
    let box_style = if query_focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node.child(6), box_style);
    apply_fixed_h(writer, 28.0);
    writer.on_click(command_action(context, Command::SearchFocusQuery));
    writer.a11y(SemanticRole::TextBox, &tr("search-query-a11y"));
    let a11y_val = if modal.query_input.text().is_empty() && !state.query.is_empty() {
        state.query
    } else {
        modal.query_input.text()
    };
    writer.a11y_value(a11y_val);
    let hist_node = node.child(7);
    writer.begin_container(hist_node, context.styles.shell.frame.fit_row);
    writer.on_click(modal_action(context, FindModalAction::CycleHistoryPrev));
    writer.a11y(SemanticRole::Button, &tr("search-history-a11y"));
    writer.icon_source(hist_node.child(1), KodeIcon::Search.source(), context.styles.text.muted);
    writer.icon_source(hist_node.child(2), KodeIcon::ChevronDown.source(), context.styles.text.dim);
    writer.end();
    emit_editable_text(
        writer,
        context,
        node.child(8),
        state.query,
        &modal.query_input,
        query_focused,
        &tr("common-find-placeholder"),
    );
    spacer(writer, context, node.child(9));
    // Inline clear (`x`) + `Cc` (Match Case) + `W` (Whole Word) + `.*` (Regex).
    if !a11y_val.is_empty() {
        icon_button_a11y(
            writer,
            node.child(55),
            context.styles.shell.controls.header_icon_button,
            KodeIcon::Close,
            context.styles.text.muted,
            modal_action(context, FindModalAction::ClearQuery),
            (SemanticRole::Button, &tr("search-clear-query-a11y")),
        );
    }
    let chips = [
        ("Cc", context.shell.search_case_sensitive, Command::ToggleSearchCase),
        ("W", context.shell.search_whole_word, Command::ToggleSearchWholeWord),
        (".*", context.shell.search_regex, Command::ToggleSearchRegex),
    ];
    for (idx, (label, active, cmd)) in chips.into_iter().enumerate() {
        let chip_node = node.child(50 + idx as u64);
        let style = if active {
            context.styles.search_panel.chip_active
        } else {
            context.styles.search_panel.chip_idle
        };
        let fg = if active { context.styles.text.white } else { context.styles.text.muted };
        writer.begin_container(chip_node, style);
        apply_fixed_h(writer, 20.0);
        writer.on_click(command_action(context, cmd));
        writer.text_styled(chip_node.child(1), fg, label);
        writer.end();
    }
    writer.end();
    writer.end();

    if let Some(err) = state.regex_error {
        let banner = crate::workbench_app::emit::project::search::format_regex_error_banner(err);
        writer.begin_container(node.child(60), context.styles.shell.dock.header);
        apply_fixed_h(writer, 20.0);
        writer.text_styled(node.child(61), context.styles.text.error, &banner);
        writer.end();
    }
}

/// Emits Row 3: full-width Replace input box with inline `AA` (`Preserve Case`) toggle.
pub(super) fn emit_replace_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    replace_action: Option<BoundAction>,
) {
    let modal = &state.view_state.modal;
    let focused = modal.focused_field == SearchModalField::Replace;
    let box_style = if focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node.child(80), context.styles.shell.dock.header);
    apply_fixed_h(writer, 34.0);
    writer.begin_container(node.child(81), box_style);
    apply_fixed_h(writer, 28.0);
    if let Some(action) = replace_action {
        writer.on_click(action);
    }
    writer.icon_source(
        node.child(82),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    emit_editable_text(
        writer,
        context,
        node.child(83),
        &state.view_state.replace.replacement,
        &modal.replace_input,
        focused,
        &tr("search-replace-placeholder-short"),
    );
    spacer(writer, context, node.child(84));
    let pc_active = state.view_state.replace.preserve_case;
    let pc_style = if pc_active {
        context.styles.search_panel.chip_active
    } else {
        context.styles.search_panel.chip_idle
    };
    let pc_fg = if pc_active { context.styles.text.white } else { context.styles.text.muted };
    writer.begin_container(node.child(85), pc_style);
    apply_fixed_h(writer, 20.0);
    writer.on_click(command_action(context, Command::SearchTogglePreserveCase));
    writer.a11y(SemanticRole::Button, &tr("search-preserve-case-a11y"));
    writer.text_styled(node.child(85).child(1), pc_fg, "AA");
    writer.end();
    writer.end();
    writer.end();
}

/// Emits Row 4: compact horizontal scope tabs (`In Project | Directory | Open Files | Scope`) + right pill.
pub(super) fn emit_scope_tabs_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    scope_actions: [Option<BoundAction>; 4],
) {
    let active_scope = state.view_state.modal.scope;
    let tab_keys = [
        "search-tab-in-project",
        "search-tab-directory",
        "search-tab-open-files",
        "search-tab-scope",
    ];
    writer.begin_container(node.child(11), context.styles.shell.dock.header);
    apply_fixed_h(writer, 30.0);
    writer.container(node.child(65), context.styles.shell.frame.fit_row, |sw| {
        for (idx, key_name) in tab_keys.into_iter().enumerate() {
            let scope = FindModalScope::ALL[idx];
            let active = scope == active_scope;
            let style = if active {
                context.styles.shell.settings.segment_btn_active
            } else {
                context.styles.shell.settings.segment_btn
            };
            let fg = if active { context.styles.text.white } else { context.styles.text.muted };
            let label = tr(key_name);
            let pill_node = node.child(66 + idx as u64);
            sw.begin_container(pill_node, style);
            apply_fixed_h(sw, 22.0);
            if let Some(action) = scope_actions[idx] {
                sw.on_click(action);
            }
            sw.a11y(SemanticRole::Tab, &label);
            sw.text_styled(pill_node.child(1), fg, &label);
            sw.end();
        }
    });
    spacer(writer, context, node.child(70));
    let scope_pill_label = active_scope_pill_label(active_scope, context.view.active_path.as_str());
    let pill_node = node.child(71);
    writer.begin_container(pill_node, context.styles.shell.settings.dropdown.trigger);
    apply_fixed_size(
        writer,
        measured_pill_width(&scope_pill_label, 34.0, 96.0).min(240.0),
        22.0,
    );
    writer.text_styled(pill_node.child(1), context.styles.text.muted, &scope_pill_label);
    spacer(writer, context, pill_node.child(2));
    writer.icon_source(
        pill_node.child(3),
        KodeIcon::ChevronDown.source(),
        context.styles.text.dim,
    );
    writer.end();
    writer.end();

    if let Some(hint) = crate::workbench_app::emit::project::search::scope::empty_active_scope_hint(
        active_scope,
        Some(context.view.active_path.as_str()),
    ) {
        writer.begin_container(node.child(62), context.styles.shell.dock.header);
        apply_fixed_h(writer, 20.0);
        writer.text_styled(node.child(63), context.styles.text.warn, &hint);
        writer.end();
    }
}

/// Emits single-line text with an inline caret marker when focused or placeholder when empty.
fn emit_editable_text(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    fallback_text: &str,
    input: &SingleLineInput,
    focused: bool,
    placeholder: &str,
) {
    let active_text = if input.text().is_empty() && !fallback_text.is_empty() {
        fallback_text
    } else {
        input.text()
    };
    if active_text.is_empty() {
        if focused {
            writer.text_static(node, context.styles.text.accent, "|");
        } else {
            writer.text_styled(node, context.styles.text.dim, placeholder);
        }
        return;
    }
    if focused {
        if input.text().is_empty() && !fallback_text.is_empty() {
            let with_caret = format!("{fallback_text}|");
            writer.text_styled(node, context.styles.text.body, &with_caret);
        } else {
            let (prefix, selected, suffix) = input.render_parts();
            if selected.is_empty() {
                let with_caret = format!("{prefix}|{suffix}");
                writer.text_styled(node, context.styles.text.body, &with_caret);
            } else {
                let with_sel = format!("{prefix}[{selected}]{suffix}");
                writer.text_styled(node, context.styles.text.accent, &with_sel);
            }
        }
    } else {
        writer.text_styled(node, context.styles.text.body, active_text);
    }
}
