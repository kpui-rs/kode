// @author kongweiguang
#![deny(unsafe_code)]

//! Editable single-line inputs, 4-way scope bar, matching chips, and regex error banner
//! for the floating Find/Replace in Files dialog.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::search_panel::modal_state::{FindModalScope, SearchModalField};
use crate::search_panel::single_line_input::SingleLineInput;
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::messages::Command;

use super::FindInFilesDialogState;

/// Applies an in-flow fixed height override without setting `OVERLAY_OFFSET`.
pub(super) fn apply_fixed_h(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(ov) =
        LayoutOverride::new_checked(0.0, height_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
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

/// Computes the horizontal pixel width needed for a scope pill or footer button label.
///
/// Uses the `base` (`13px`) UI font size matching `text.body` inside footer buttons so long
/// English labels like `Open in Find Window` never crowd or touch their button border.
pub(super) fn measured_pill_width(label: &str, pad_total_px: f32, min_px: f32) -> f32 {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let text_w = crate::workbench_app::font_metrics::text_width_px(label, font_px);
    (text_w + pad_total_px).ceil().max(min_px)
}

/// Emits the 4-way scope pill bar (`Project` / `Directory` / `Open Files` / `Current File`).
pub(super) fn emit_scope_pills(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    active_scope: FindModalScope,
    scope_actions: [Option<BoundAction>; 4],
) {
    writer.container(node, context.styles.shell.frame.fit_row, |sw| {
        for (idx, scope) in FindModalScope::ALL.into_iter().enumerate() {
            let active = scope == active_scope;
            let style = if active {
                context.styles.search_panel.chip_wide_active
            } else {
                context.styles.search_panel.chip_wide_idle
            };
            let fg = if active {
                context.styles.text.white
            } else {
                context.styles.text.muted
            };
            let label = scope.localized_label();
            let width = measured_pill_width(&label, 18.0, 48.0);
            let pill_node = node.child(idx as u64);
            sw.begin_container(pill_node, style);
            apply_fixed_w(sw, width);
            if let Some(action) = scope_actions[idx] {
                sw.on_click(action);
            }
            sw.text_styled(pill_node.child(1), fg, &label);
            sw.end();
        }
    });
}

/// Emits the query input bar with caret indicator, `Aa` / `\b` / `.*` chips, and regex error banner.
pub(super) fn emit_query_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
) {
    let modal = &state.view_state.modal;
    let query_focused = modal.focused_field == SearchModalField::Query;
    writer.begin_container(node.child(5), context.styles.shell.dock.header);
    apply_fixed_h(writer, 38.0);
    writer.begin_container(node.child(6), context.styles.shell.dock.input);
    writer.on_click(command_action(context, Command::SearchFocusQuery));
    writer.a11y(SemanticRole::TextBox, &crate::workbench_app::i18n::tr("search-query-a11y"));
    let query_a11y_value = if modal.query_input.text().is_empty() && !state.query.is_empty() {
        state.query
    } else {
        modal.query_input.text()
    };
    writer.a11y_value(query_a11y_value);
    writer.icon_source(
        node.child(7),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    let placeholder = crate::workbench_app::i18n::tr("common-find-placeholder");
    emit_editable_text(
        writer,
        context,
        node.child(8),
        state.query,
        &modal.query_input,
        query_focused,
        &placeholder,
    );
    writer.end();

    let chips = [
        ("Aa", context.shell.search_case_sensitive, Command::ToggleSearchCase),
        ("\\b", context.shell.search_whole_word, Command::ToggleSearchWholeWord),
        (".*", context.shell.search_regex, Command::ToggleSearchRegex),
        ("Ign", state.view_state.scope.include_ignored, Command::SearchToggleIncludeIgnored),
    ];
    writer.container(node.child(9), context.styles.shell.frame.fit_row, |cw| {
        for (idx, (label, active, cmd)) in chips.into_iter().enumerate() {
            let style = if active { context.styles.search_panel.chip_active } else { context.styles.search_panel.chip_idle };
            let text_style = if active { context.styles.text.white } else { context.styles.text.muted };
            let chip_node = node.child(50 + idx as u64);
            cw.begin_container(chip_node, style);
            cw.on_click(command_action(context, cmd));
            if cmd == Command::SearchToggleIncludeIgnored {
                cw.a11y(SemanticRole::Button, &crate::workbench_app::i18n::tr("search-include-ignored-a11y"));
            }
            cw.text_styled(chip_node.child(1), text_style, label);
            cw.end();
        }
    });
    writer.end();

    if let Some(err) = state.regex_error {
        writer.begin_container(node.child(60), context.styles.shell.dock.header);
        apply_fixed_h(writer, 22.0);
        writer.text_styled(node.child(61), context.styles.text.warn, err);
        writer.end();
    }
    if let Some(hint) = crate::workbench_app::emit::project::search::scope::empty_active_scope_hint(
        modal.scope,
        Some(context.view.active_path.as_str()),
    ) {
        writer.begin_container(node.child(62), context.styles.shell.dock.header);
        apply_fixed_h(writer, 22.0);
        writer.text_styled(node.child(63), context.styles.text.warn, &hint);
        writer.end();
    }
}

/// Emits the built-in Replace input directly below Find when `replace_mode` is active,
/// followed by the Include/Exclude glob filter row.
pub(super) fn emit_filter_and_replace_bars(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    include_action: Option<BoundAction>,
    exclude_action: Option<BoundAction>,
    replace_action: Option<BoundAction>,
) {
    let modal = &state.view_state.modal;
    if state.replace_mode {
        writer.begin_container(node.child(80), context.styles.shell.dock.header);
        apply_fixed_h(writer, 34.0);
        let replace_label = crate::workbench_app::i18n::tr("search-label-replace");
        let replace_hint = crate::workbench_app::i18n::tr("search-replace-regex-hint");
        emit_labeled_field(
            writer,
            context,
            node.child(81),
            &replace_label,
            &state.view_state.replace.replacement,
            &modal.replace_input,
            modal.focused_field == SearchModalField::Replace,
            &replace_hint,
            replace_action,
        );
        let pc_active = state.view_state.replace.preserve_case;
        let pc_style = if pc_active { context.styles.search_panel.chip_active } else { context.styles.search_panel.chip_idle };
        let pc_fg = if pc_active { context.styles.text.white } else { context.styles.text.muted };
        writer.begin_container(node.child(85), pc_style);
        writer.on_click(command_action(context, Command::SearchTogglePreserveCase));
        writer.a11y(SemanticRole::Button, &crate::workbench_app::i18n::tr("search-preserve-case-a11y"));
        writer.text_styled(node.child(85).child(1), pc_fg, "AB");
        writer.end();
        writer.end();
    }

    if modal.show_filters
        || !state.view_state.filters.include_spec.is_empty()
        || !state.view_state.filters.exclude_spec.is_empty()
    {
        writer.begin_container(node.child(70), context.styles.shell.dock.header);
        apply_fixed_h(writer, 32.0);
        let include_label = crate::workbench_app::i18n::tr("search-label-include");
        emit_labeled_field(
            writer,
            context,
            node.child(71),
            &include_label,
            &state.view_state.filters.include_spec,
            &modal.include_input,
            modal.focused_field == SearchModalField::Include,
            "*.rs, src/**",
            include_action,
        );
        let exclude_label = crate::workbench_app::i18n::tr("search-label-exclude");
        emit_labeled_field(
            writer,
            context,
            node.child(75),
            &exclude_label,
            &state.view_state.filters.exclude_spec,
            &modal.exclude_input,
            modal.focused_field == SearchModalField::Exclude,
            "target/**, *.lock",
            exclude_action,
        );
        writer.end();
    }
}

#[allow(clippy::too_many_arguments, reason = "Flat single-line field emitter avoids heap props struct per frame")]
fn emit_labeled_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    text: &str,
    input: &SingleLineInput,
    focused: bool,
    placeholder: &str,
    focus_action: Option<BoundAction>,
) {
    writer.begin_container(node, context.styles.shell.dock.input);
    if let Some(action) = focus_action {
        writer.on_click(action);
    }
    writer.text_styled(node.child(1), context.styles.text.dim, label);
    emit_editable_text(
        writer,
        context,
        node.child(2),
        text,
        input,
        focused,
        placeholder,
    );
    writer.end();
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

/// Emits a footer button sized to its measured label width so long strings never overlap.
pub(super) fn emit_measured_btn(
    writer: &mut SlotWriter,
    node: NodeKey,
    controls: &crate::workbench_app::chrome::layout::ControlStyles,
    label_key: &str,
    fg: kpui::prelude::StyleId,
    action: BoundAction,
    primary: bool,
) {
    let label = crate::workbench_app::i18n::tr(label_key);
    writer.begin_container(node, controls.button_for(&label, primary));
    apply_fixed_w(writer, measured_pill_width(&label, 42.0, 72.0));
    writer.on_click(action);
    writer.text_styled(node.child(1), fg, &label);
    writer.end();
}

/// Emits compact footer `Replace` (selected match) and `Replace All` buttons side by side.
#[allow(clippy::too_many_arguments, reason = "Flat footer emitter passes borrowed state and keys")]
pub(super) fn emit_footer_replace_buttons(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    replace_one_node: NodeKey,
    gap_node: NodeKey,
    replace_all_node: NodeKey,
    can_replace: bool,
    replace_current: Option<BoundAction>,
    replace_all: Option<BoundAction>,
) {
    let controls = &context.styles.shell.controls;
    let one_label = crate::workbench_app::i18n::tr("search-replace-one");
    let one_enabled = can_replace && replace_current.is_some();
    writer.begin_container(replace_one_node, controls.button_for(&one_label, false));
    apply_fixed_w(writer, measured_pill_width(&one_label, 28.0, 62.0));
    if one_enabled && let Some(act) = replace_current {
        writer.on_click(act);
        writer.a11y(SemanticRole::Button, &one_label);
    }
    let one_fg = if one_enabled { context.styles.text.body } else { context.styles.text.dim };
    writer.text_styled(replace_one_node.child(1), one_fg, &one_label);
    writer.end();

    writer.begin_container(gap_node, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, 0.0);
    writer.end();

    let all_label = crate::workbench_app::i18n::tr("common-find-replace-all");
    let all_enabled = can_replace && replace_all.is_some();
    writer.begin_container(replace_all_node, controls.button_for(&all_label, all_enabled));
    apply_fixed_w(writer, measured_pill_width(&all_label, 30.0, 72.0));
    if all_enabled && let Some(act) = replace_all {
        writer.on_click(act);
        writer.a11y(SemanticRole::Button, &all_label);
    }
    let all_fg = if all_enabled { context.styles.text.white } else { context.styles.text.dim };
    writer.text_styled(replace_all_node.child(1), all_fg, &all_label);
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_pills_and_footer_buttons_get_non_overlapping_measured_widths() {
        let project = measured_pill_width("Project", 18.0, 48.0);
        let directory = measured_pill_width("Directory", 18.0, 48.0);
        let open_files = measured_pill_width("Open Files", 18.0, 48.0);
        let current = measured_pill_width("Current File", 18.0, 48.0);
        assert!(project >= 48.0 && directory > project && current > project);
        assert!(open_files + directory + project + current + 12.0 < 460.0);

        let dock_btn = measured_pill_width("Open in Find Window", 42.0, 72.0);
        let tab_btn = measured_pill_width("Open in Editor Tab", 42.0, 72.0);
        let close_btn = measured_pill_width("Close", 42.0, 72.0);
        assert!(dock_btn > 140.0, "must leave generous padding around button label: {dock_btn}");
        assert!(tab_btn > 130.0, "must leave generous padding around button label: {tab_btn}");
        assert!(dock_btn + tab_btn + close_btn + 24.0 < 600.0);
    }

    #[test]
    fn footer_status_and_search_editor_header_pluralize_match_counts() {
        use crate::search_panel::view_state::SearchPanelViewState;
        use crate::workbench_app::emit::overlays::find_in_files_dialog::{
            build_search_editor_snapshot, format_dialog_footer_status,
        };
        use kode_core::search::SearchHit;
        use std::sync::Arc;

        let _guard = crate::workbench_app::i18n::test_locale_guard();
        let prev = crate::workbench_app::i18n::app_locale();
        crate::workbench_app::i18n::set_app_locale(kode_core::i18n::LocaleId::EnUs);
        let mk_hit = |line: u64| SearchHit {
            path: "a.rs".to_owned(),
            line,
            column: 1,
            matched_text: "alpha".to_owned(),
            snippet: Arc::from("alpha"),
            snippet_match_bytes: 0..5,
        };
        let view_state = SearchPanelViewState::default();
        let footer = |hits: &[SearchHit], stale: bool| {
            format_dialog_footer_status(&FindInFilesDialogState {
                open: true,
                replace_mode: false,
                query: "alpha",
                selected_index: 0,
                hits,
                view_state: &view_state,
                requested_size: (760.0, 560.0),
                regex_error: None,
                results_stale: stale,
                replace_enabled: false,
                preview_context: None,
            })
        };
        let (f0, f1, f2, f1s) = (
            footer(&[], false),
            footer(&[mk_hit(1)], false),
            footer(&[mk_hit(1), mk_hit(2)], false),
            footer(&[mk_hit(1)], true),
        );
        let (_, one_doc) = build_search_editor_snapshot("alpha", &[mk_hit(1)]);
        let (_, two_doc) = build_search_editor_snapshot("alpha", &[mk_hit(1), mk_hit(2)]);
        crate::workbench_app::i18n::set_app_locale(prev);
        assert_eq!(f0, "0 matches");
        assert_eq!(f1, "1 match");
        assert_eq!(f2, "2 matches");
        assert!(f1s.starts_with("1 match (refreshing "));
        assert!(one_doc.starts_with("# Search: alpha (1 match)\n"));
        assert!(two_doc.starts_with("# Search: alpha (2 matches)\n"));
    }

    #[test]
    fn find_in_files_scopes_and_filter_labels_localize_in_zh_cn() {
        use crate::workbench_app::i18n::tr_in;
        use kode_core::i18n::LocaleId;

        let labels: Vec<String> = FindModalScope::ALL
            .into_iter()
            .map(|scope| tr_in(LocaleId::ZhCn, scope.label_key()))
            .collect();
        assert_eq!(labels, vec!["项目", "目录", "打开的文件", "当前文件"]);
        assert_eq!(tr_in(LocaleId::ZhCn, "search-label-include"), "包含:");
        assert_eq!(tr_in(LocaleId::ZhCn, "search-label-exclude"), "排除:");
        assert_eq!(tr_in(LocaleId::ZhCn, "search-label-replace"), "替换:");
    }
}
