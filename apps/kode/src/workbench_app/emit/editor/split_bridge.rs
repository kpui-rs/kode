// @author kongweiguang
#![deny(unsafe_code)]

//! Thin bridge adapting `RenderContext::split_secondary` into `emit_split_editor`.

use kpui::prelude::SlotWriter;

use super::split::{SplitEditorProps, SplitPaneProps, emit_split_editor};
use crate::workbench_app::controller::SecondaryPaneView;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::TabView;

/// Emits the real 2-pane split editor directly from `RenderContext::split_secondary`.
pub(crate) fn emit_from_context(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    sec: &SecondaryPaneView,
) {
    let primary_tabs: Vec<TabView> = sec
        .primary_view_ids
        .iter()
        .filter_map(|vid| {
            context
                .view
                .tabs
                .iter()
                .find(|t| t.view_id == *vid)
                .cloned()
        })
        .collect();
    let primary_tabs_slice = if primary_tabs.is_empty() {
        context.view.tabs.as_slice()
    } else {
        primary_tabs.as_slice()
    };
    let props = SplitEditorProps {
        ratio: sec.ratio,
        primary: SplitPaneProps {
            group_id: EditorGroupId::Primary,
            focused: sec.active_group == EditorGroupId::Primary,
            tabs: primary_tabs_slice,
            active_path: &context.view.active_path,
            lines: &context.view.editor_lines,
            total_lines: context.view.editor_display_rows,
            scroll_col: context.view.editor_scroll_col,
            cursor_line: context.view.cursor_line,
            has_document: context.view.has_active_document,
            error: context.view.editor_error.as_deref(),
            selection: context.editor_selection,
            find_matches: context.editor_find_matches,
            active_find: context.editor_active_find,
            bracket_pair: context.editor_bracket_pair,
            git_gutter: super::gutter_diff::active_git_gutter(context),
            active_doc_rev: 0,
            active_repo_gen: 0,
            focus_action: Some(
                context
                    .routes
                    .focus_split_group
                    .bind(EditorGroupId::Primary.raw()),
            ),
            tab_context_route: Some(context.routes.open_tab_menu),
            pane_width_px: None,
        },
        secondary: SplitPaneProps {
            group_id: EditorGroupId::Secondary,
            focused: sec.active_group == EditorGroupId::Secondary,
            tabs: &sec.secondary_tabs,
            active_path: &sec.secondary_active_path,
            lines: &sec.secondary_lines,
            total_lines: sec.secondary_total_lines,
            scroll_col: sec.secondary_scroll_col,
            cursor_line: sec.secondary_cursor_line,
            has_document: sec.secondary_has_doc,
            error: sec.secondary_error.as_deref(),
            selection: sec.secondary_selection,
            find_matches: &[],
            active_find: None,
            bracket_pair: None,
            git_gutter: super::gutter_diff::active_git_gutter_for_path(context, &sec.secondary_active_path),
            active_doc_rev: 0,
            active_repo_gen: 0,
            focus_action: Some(
                context
                    .routes
                    .focus_split_group
                    .bind(EditorGroupId::Secondary.raw()),
            ),
            tab_context_route: Some(context.routes.open_tab_menu),
            pane_width_px: None,
        },
        highlight_styles: Some(&context.styles.editor_highlights),
        divider_style: None,
        divider_action: None,
    };
    emit_split_editor(writer, context, &props);
}
