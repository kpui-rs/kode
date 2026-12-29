// @author kongweiguang
#![deny(unsafe_code)]

//! Bridge adapting `RenderContext::split_secondary` into `emit_split_editor`.
//!
//! Reads Primary exclusively from `sec.primary` and Secondary exclusively from
//! `sec.secondary_*` so focusing one pane never bleeds `registry.active_view()` into the other.

use kpui::prelude::SlotWriter;

use super::split::{SplitEditorProps, SplitPaneProps, emit_split_editor, folding_ref};
use crate::workbench_app::controller::SecondaryPaneView;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::emit::common::RenderContext;

/// Emits the split editor directly from `RenderContext::split_secondary`.
pub(crate) fn emit_from_context(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    sec: &SecondaryPaneView,
) {
    let props = SplitEditorProps {
        axis: sec.axis,
        ratio: sec.ratio,
        primary: primary_pane_props(context, sec),
        secondary: secondary_pane_props(context, sec),
        highlight_styles: Some(&context.styles.editor_highlights),
        divider_style: None,
        divider_action: None,
        drop_preview_pane: None,
    };
    emit_split_editor(writer, context, &props);
}

fn primary_pane_props<'a>(
    context: &'a RenderContext<'a>,
    sec: &'a SecondaryPaneView,
) -> SplitPaneProps<'a> {
    let focused = sec.active_group == EditorGroupId::Primary;
    SplitPaneProps {
        pane_id: EditorGroupId::Primary.raw() as u32,
        group_id: EditorGroupId::Primary,
        focused,
        tabs: &sec.primary.tabs,
        active_path: &sec.primary.active_path,
        lines: &sec.primary.lines,
        total_lines: sec.primary.total_lines,
        display_rows: sec.primary.display_rows,
        scroll_line: sec.primary.scroll_line,
        scroll_col: sec.primary.scroll_col,
        cursor_line: sec.primary.cursor_line,
        has_document: sec.primary.has_doc,
        error: sec.primary.error.as_deref(),
        selection: sec.primary.selection,
        folding: folding_ref(sec.primary.folding.as_ref()),
        find_matches: if focused {
            context.editor_find_matches
        } else {
            &[]
        },
        active_find: focused.then_some(context.editor_active_find).flatten(),
        bracket_pair: focused.then_some(context.editor_bracket_pair).flatten(),
        git_gutter: super::gutter_diff::active_git_gutter_for_path(
            context,
            &sec.primary.active_path,
        ),
        active_doc_rev: sec.primary.doc_rev,
        active_repo_gen: 0,
        focus_action: Some(
            context
                .routes
                .focus_split_group
                .bind(EditorGroupId::Primary.raw()),
        ),
        tab_context_route: Some(context.routes.open_tab_menu),
        pane_width_px: None,
        pane_height_px: None,
    }
}

fn secondary_pane_props<'a>(
    context: &'a RenderContext<'a>,
    sec: &'a SecondaryPaneView,
) -> SplitPaneProps<'a> {
    let focused = sec.active_group == EditorGroupId::Secondary;
    SplitPaneProps {
        pane_id: EditorGroupId::Secondary.raw() as u32,
        group_id: EditorGroupId::Secondary,
        focused,
        tabs: &sec.secondary_tabs,
        active_path: &sec.secondary_active_path,
        lines: &sec.secondary_lines,
        total_lines: sec.secondary_total_lines,
        display_rows: sec.secondary_display_rows,
        scroll_line: sec.secondary_scroll_line,
        scroll_col: sec.secondary_scroll_col,
        cursor_line: sec.secondary_cursor_line,
        has_document: sec.secondary_has_doc,
        error: sec.secondary_error.as_deref(),
        selection: sec.secondary_selection,
        folding: folding_ref(sec.secondary_folding.as_ref()),
        find_matches: if focused {
            context.editor_find_matches
        } else {
            &[]
        },
        active_find: focused.then_some(context.editor_active_find).flatten(),
        bracket_pair: focused.then_some(context.editor_bracket_pair).flatten(),
        git_gutter: super::gutter_diff::active_git_gutter_for_path(
            context,
            &sec.secondary_active_path,
        ),
        active_doc_rev: sec.secondary_doc_rev,
        active_repo_gen: 0,
        focus_action: Some(
            context
                .routes
                .focus_split_group
                .bind(EditorGroupId::Secondary.raw()),
        ),
        tab_context_route: Some(context.routes.open_tab_menu),
        pane_width_px: None,
        pane_height_px: None,
    }
}
