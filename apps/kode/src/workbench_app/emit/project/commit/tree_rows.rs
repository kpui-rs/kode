// @author kongweiguang
#![deny(unsafe_code)]

//! Clean 1:1 row emitters for Commit root buckets, multi-repo headers, compacted folders,
//! and changed file rows (zero right-aligned M/D/U badges).

use kode_git::{ChangeTreeEntry, StageCheckState};
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};
use kpui::types::{Color, VectorCommand};

use super::actions::CommitE2Msg;
use super::repo_palette::{
    COMMIT_SELECTED_UNFOCUSED_BLUE, branch_pill_bg,
    effective_commit_panel_width, emit_indent_spacer, emit_repo_color_square,
    estimate_label_width, files_count_label, format_compacted_dir_display, rounded_rect_poly,
};
use super::widgets::{
    BucketSummary, CHECKBOX_HIT_PX, FIXED_ICON_PX, apply_fixed_size, emit_checkbox, emit_fixed_icon,
};
use crate::icons::KodeIcon;
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::chrome::tokens::{CONTROL_GAP, spacing, ui_scale_metrics};
use crate::workbench_app::controller::git_multi_repo::entry_file_status;
use crate::workbench_app::emit::common::{RenderContext, git_style};
use crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::ActiveInput;
use crate::workbench_app::theme::UiTheme;

/// Right-edge safety margin kept clear so Commit tree labels never touch the dock edge or scrollbar.
const COMMIT_LABEL_RIGHT_MARGIN_PX: f32 = 12.0;

/// Returns the scaled UI font size in logical pixels for Commit tree label fitting.
pub(super) fn commit_ui_font_px(context: &RenderContext<'_>) -> f32 {
    f32::from(ui_scale_metrics(context.shell.settings.v5.ui_font_size).ui_font_px)
}

/// Computes the horizontal pixel budget available for a Commit tree file label.
pub(super) fn file_label_budget_px(panel_w: f32, indent_px: f32, selected: bool) -> f32 {
    let row_w = if selected { (panel_w - 8.0).max(80.0) } else { panel_w };
    let pad_x = spacing().s6().0 * 2.0;
    let gap = CONTROL_GAP.0;
    let indent_cost = if indent_px > 0.0 { indent_px + gap } else { 0.0 };
    let fixed = pad_x
        + indent_cost
        + (CHECKBOX_HIT_PX + gap)
        + (FIXED_ICON_PX + gap)
        + COMMIT_LABEL_RIGHT_MARGIN_PX;
    (row_w - fixed).max(0.0)
}

/// Computes the horizontal pixel budget available for a compacted Commit tree folder label.
pub(super) fn folder_label_budget_px(
    panel_w: f32,
    indent_px: f32,
    count_text: &str,
    font_px: f32,
) -> f32 {
    let pad_x = spacing().s6().0 * 2.0;
    let gap = CONTROL_GAP.0;
    let indent_cost = if indent_px > 0.0 { indent_px + gap } else { 0.0 };
    let count_cost = 6.0 + gap * 2.0 + estimate_label_width(count_text, font_px);
    let fixed = pad_x
        + indent_cost
        + (FIXED_ICON_PX + gap)
        + (CHECKBOX_HIT_PX + gap)
        + (FIXED_ICON_PX + gap)
        + count_cost
        + COMMIT_LABEL_RIGHT_MARGIN_PX;
    (panel_w - fixed).max(0.0)
}

/// Truncates a Commit tree label with a trailing Unicode ellipsis when wider than `budget_px`.
pub(super) fn truncate_commit_label(label: &str, budget_px: f32, font_px: f32) -> String {
    truncate_prefix_with_ellipsis(label, budget_px.max(0.0), font_px)
}

/// Row height shared across all Commit tree levels (`24px`).
pub(super) const COMMIT_ROW_H_PX: f32 = 24.0;

/// Resolves the selected-row highlight fill so both Dark and Light modes meet WCAG AA contrast.
///
/// Dark mode uses the theme's `accent_fill` (`>= 4.75:1` against white across all 6 dark themes),
/// while Light mode uses the pale `list_selected_focused` / `list_selected_unfocused` surface so
/// dark text, checkboxes, icons, and git-status labels stay crisp and harmonious.
fn selected_row_fill(context: &RenderContext<'_>, focused: bool) -> Color {
    let colors = context.shell.theme.colors();
    if context.shell.theme == UiTheme::Dark {
        if focused {
            colors.accent_fill
        } else {
            COMMIT_SELECTED_UNFOCUSED_BLUE
        }
    } else if focused {
        colors.active_row
    } else {
        colors.list_selected_unfocused
    }
}

/// Resolves primary/secondary/icon foregrounds for a selected Commit tree row.
fn selected_row_styles(
    context: &RenderContext<'_>,
) -> (kpui::prelude::StyleId, kpui::prelude::StyleId, kpui::prelude::StyleId) {
    let t = &context.styles.text;
    if context.shell.theme == UiTheme::Dark {
        (t.white, t.white, t.white)
    } else {
        (t.body, t.muted, t.muted)
    }
}

/// Resolves base-sized filename style for a selected Commit file row.
fn selected_file_label_style(
    context: &RenderContext<'_>,
    status: kode_core::workspace::GitFileStatus,
) -> kpui::prelude::StyleId {
    let t = &context.styles.text;
    if context.shell.theme == UiTheme::Dark {
        return t.white;
    }
    match status {
        kode_core::workspace::GitFileStatus::Added
        | kode_core::workspace::GitFileStatus::Untracked => t.explorer_git_added,
        kode_core::workspace::GitFileStatus::Modified => t.explorer_git_modified,
        kode_core::workspace::GitFileStatus::Deleted => t.explorer_git_deleted,
        kode_core::workspace::GitFileStatus::Conflict => t.explorer_git_conflict,
        _ => t.body,
    }
}

/// Presentation and action inputs for one top-level Commit bucket row (`Changes` / `Unversioned Files`).
pub(super) struct RootBucketSpec<'a> {
    pub(super) label: &'a str,
    pub(super) summary: BucketSummary,
    pub(super) collapsed: bool,
    pub(super) selected: bool,
    pub(super) toggle_collapse: BoundAction,
    pub(super) toggle_stage: BoundAction,
}

/// Begins a `24px` tree row container, painting a full-width blue inset highlight when `selected`.
fn begin_selectable_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    selected: bool,
) -> bool {
    if !selected {
        writer.begin_container(row, context.styles.shell.dock.tree_row);
        return false;
    }
    let panel_w = effective_commit_panel_width(context);
    let pill_w = (panel_w - 8.0).max(80.0);
    let focused = context.shell.active_input != ActiveInput::Commit;
    let fill = selected_row_fill(context, focused);
    writer.begin_container(row, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, panel_w, COMMIT_ROW_H_PX);
    emit_indent_spacer(writer, context, row.child(90), 4.0);
    writer.begin_container(row.child(91), context.styles.shell.controls.popup_scrim);
    apply_fixed_size(writer, pill_w, COMMIT_ROW_H_PX);
    writer.canvas(
        row.child(92),
        context.styles.shell.frame.topbar_group,
        vec![VectorCommand::FillPolygon {
            points: rounded_rect_poly(0.0, 1.0, pill_w, COMMIT_ROW_H_PX - 2.0, 4.0, false),
            color: fill,
        }],
    );
    apply_fixed_size(writer, pill_w, COMMIT_ROW_H_PX);
    writer.begin_container(row.child(93), context.styles.shell.dock.tree_row);
    apply_fixed_size(writer, pill_w, COMMIT_ROW_H_PX);
    true
}

fn end_selectable_row(writer: &mut SlotWriter, wrapped: bool) {
    writer.end();
    if wrapped {
        writer.end();
        writer.end();
    }
}

/// Emits a top-level collapsible root group (`Changes` + muted `N files`).
pub(super) fn emit_root_bucket_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    spec: RootBucketSpec<'_>,
) {
    let chevron = if spec.collapsed { KodeIcon::ChevronRight } else { KodeIcon::ChevronDown };
    let count_text = files_count_label(spec.summary.total);
    let stage_lbl = tr("git-tree-stage-toggle");
    let stage_action = (spec.summary.state != StageCheckState::Conflict).then_some(spec.toggle_stage);
    let (sel_text, sel_count, sel_icon) = selected_row_styles(context);
    let text_style = if spec.selected { sel_text } else { context.styles.text.body };
    let count_style = if spec.selected { sel_count } else { context.styles.text.dim };
    let icon_style = if spec.selected { sel_icon } else { context.styles.text.muted };

    let wrapped = begin_selectable_row(writer, context, row, spec.selected);
    writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
    writer.on_click(spec.toggle_collapse);
    writer.a11y(SemanticRole::Button, &format!("{} {}", spec.label, count_text));
    emit_fixed_icon(writer, context, row.child(2), chevron.source(), icon_style, FIXED_ICON_PX);
    writer.end();
    emit_checkbox(writer, context, row.child(3), spec.summary.state, stage_action, &stage_lbl);
    writer.begin_container(row.child(4), context.styles.shell.frame.topbar_group);
    writer.on_click(spec.toggle_collapse);
    writer.text_styled(row.child(5), text_style, spec.label);
    emit_indent_spacer(writer, context, row.child(6), 6.0);
    writer.text_styled(row.child(7), count_style, &count_text);
    writer.end();
    end_selectable_row(writer, wrapped);
}

/// Presentation and action inputs for one multi-repository Commit tree row (`indent: 16px`).
pub(super) struct RepoRowSpec<'a> {
    pub(super) repo_name: &'a str,
    pub(super) branch: &'a str,
    pub(super) summary: BucketSummary,
    pub(super) collapsed: bool,
    pub(super) indent_px: f32,
    pub(super) toggle_collapse: BoundAction,
    pub(super) toggle_stage: BoundAction,
}

/// Emits one multi-repo group row: `v [checkbox] [12x12 color square] <repo>  N files  [branch]`.
pub(super) fn emit_repo_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    spec: RepoRowSpec<'_>,
) {
    let chevron = if spec.collapsed { KodeIcon::ChevronRight } else { KodeIcon::ChevronDown };
    let count_text = files_count_label(spec.summary.total);
    let stage_lbl = tr("git-tree-stage-toggle");
    let stage_action = (spec.summary.state != StageCheckState::Conflict).then_some(spec.toggle_stage);

    writer.begin_container(row, context.styles.shell.dock.tree_row);
    emit_indent_spacer(writer, context, row.child(1), spec.indent_px);
    writer.begin_container(row.child(2), context.styles.shell.frame.topbar_group);
    writer.on_click(spec.toggle_collapse);
    writer.a11y(SemanticRole::Button, &format!("{} {}", spec.repo_name, count_text));
    emit_fixed_icon(writer, context, row.child(3), chevron.source(), context.styles.text.muted, FIXED_ICON_PX);
    writer.end();
    emit_checkbox(writer, context, row.child(4), spec.summary.state, stage_action, &stage_lbl);
    emit_repo_color_square(writer, context, row.child(5), spec.repo_name);
    emit_indent_spacer(writer, context, row.child(6), 4.0);
    writer.begin_container(row.child(7), context.styles.shell.frame.topbar_group);
    writer.on_click(spec.toggle_collapse);
    writer.text_styled(row.child(8), context.styles.text.body, spec.repo_name);
    emit_indent_spacer(writer, context, row.child(9), 6.0);
    writer.text_styled(row.child(10), context.styles.text.dim, &count_text);
    writer.end();
    if !spec.branch.is_empty() {
        emit_indent_spacer(writer, context, row.child(11), 6.0);
        emit_branch_pill(writer, context, row.child(12), spec.branch);
    }
    writer.end();
}

/// Emits a subtle rounded grey branch pill (`bg: #393B40`, `px: 5`, `py: 1`, `radius: 3`).
fn emit_branch_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    branch: &str,
) {
    let pill_w = (estimate_label_width(branch, 11.0) + 10.0).clamp(24.0, 108.0);
    let pill_h = 16.0_f32;
    let bg = branch_pill_bg(context);
    writer.begin_container(node, context.styles.shell.controls.popup_scrim);
    apply_fixed_size(writer, pill_w, pill_h);
    writer.canvas(
        node.child(1),
        context.styles.shell.frame.topbar_group,
        vec![VectorCommand::FillPolygon {
            points: rounded_rect_poly(0.0, 0.0, pill_w, pill_h, 3.0, false),
            color: bg,
        }],
    );
    apply_fixed_size(writer, pill_w, pill_h);
    writer.begin_container(node.child(2), context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, pill_w, pill_h);
    emit_indent_spacer(writer, context, node.child(3), 5.0);
    writer.text_styled(node.child(4), context.styles.text.muted, branch);
    writer.end();
    writer.end();
}

/// Presentation and action inputs for one compacted directory row.
pub(super) struct FolderRowSpec<'a> {
    pub(super) folder: &'a str,
    pub(super) display_label: &'a str,
    pub(super) summary: BucketSummary,
    pub(super) collapsed: bool,
    pub(super) indent_px: f32,
}

/// Emits one compacted directory row: chevron, checkbox, folder icon, path, muted `N files`.
pub(super) fn emit_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    spec: FolderRowSpec<'_>,
) {
    let folder_id = context.intern(spec.folder);
    let chevron = if spec.collapsed { KodeIcon::ChevronRight } else { KodeIcon::ChevronDown };
    let state = spec.summary.state;
    let count_text = files_count_label(spec.summary.total);
    let pretty_dir = format_compacted_dir_display(spec.display_label);
    let stage_lbl = tr("git-tree-stage-toggle");
    let stage_action =
        (state != StageCheckState::Conflict).then(|| context.routes.toggle_stage_folder.bind(folder_id));
    let (folder_src, folder_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        spec.folder.rsplit('/').next().unwrap_or(spec.folder),
        if spec.collapsed { EntryKind::FolderCollapsed } else { EntryKind::FolderExpanded },
    );
    writer.begin_container(row, context.styles.shell.dock.tree_row);
    emit_indent_spacer(writer, context, row.child(6), spec.indent_px);
    writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
    writer.on_click(context.routes.toggle_commit_folder.bind(folder_id));
    emit_fixed_icon(writer, context, row.child(2), chevron.source(), context.styles.text.muted, FIXED_ICON_PX);
    writer.end();
    emit_checkbox(writer, context, row.child(3), state, stage_action, &stage_lbl);
    emit_fixed_icon(writer, context, row.child(4), folder_src, folder_style, FIXED_ICON_PX);
    let font_px = commit_ui_font_px(context);
    let budget_px = folder_label_budget_px(
        effective_commit_panel_width(context),
        spec.indent_px,
        &count_text,
        font_px,
    );
    let display_dir = truncate_commit_label(&pretty_dir, budget_px, font_px);
    writer.text_styled(row.child(5), context.styles.text.body, &display_dir);
    emit_indent_spacer(writer, context, row.child(7), 6.0);
    writer.text_styled(row.child(8), context.styles.text.dim, &count_text);
    writer.end();
}

/// Resolves a repository-relative Commit path to a workspace-relative path for `open_file`.
///
/// Commit entries store paths relative to the active sub-repo (`beta.rs`), whereas `open_file`
/// resolves relative to the workspace root (`repo-beta/beta.rs`).
pub(super) fn workspace_open_path(
    git_multi: &crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi,
    repo_rel: &str,
) -> String {
    let normalized = repo_rel.replace('\\', "/");
    git_multi
        .active_repo()
        .map(|repo| {
            crate::workbench_app::controller::git_multi_repo::normalize_repo_prefix(
                &repo.relative_path,
            )
        })
        .filter(|prefix| !prefix.is_empty())
        .filter(|prefix| normalized != *prefix && !normalized.starts_with(&format!("{prefix}/")))
        .map_or_else(|| normalized.clone(), |prefix| format!("{prefix}/{normalized}"))
}

/// Interns the workspace-relative path backing `context.routes.open_file` actions.
pub(super) fn intern_workspace_open_path(context: &RenderContext<'_>, repo_rel: &str) -> u64 {
    context.intern(&workspace_open_path(&context.shell.w6.git_multi, repo_rel))
}

/// Emits one clean 1:1 file row: `[checkbox] [16x16 file icon] <colored filename>`.
///
/// Right-aligned `M`/`D`/`U` letter badges are intentionally omitted to match the reference panel.
pub(super) fn emit_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &ChangeTreeEntry,
    display_name: &str,
    indent_px: f32,
) {
    let path_id = context.intern(entry.path());
    let open_path_id = intern_workspace_open_path(context, entry.path());
    let state = entry.stage_state();
    let status = entry_file_status(entry);
    let selected = context.shell.commit_drawers.tree_nav.selected_path() == Some(entry.path());
    let status_fg = if selected {
        selected_file_label_style(context, status)
    } else {
        git_style(context, status)
    };
    let stage_lbl = tr("git-tree-stage-toggle");
    let (file_icon_src, file_icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        display_name,
        EntryKind::File,
    );
    let e2 = &context.routes.commit_e2;
    let wrapped = begin_selectable_row(writer, context, row, selected);
    writer.on_click(e2.bind(CommitE2Msg::OpenDiff(path_id).encode()));
    writer.on_double_click(context.routes.open_file.bind(open_path_id));
    writer.on_secondary_click(e2.bind(CommitE2Msg::OpenRowContextMenu(path_id).encode()));
    writer.a11y(SemanticRole::TreeItem, entry.path());

    emit_indent_spacer(writer, context, row.child(4), indent_px);
    emit_checkbox(writer, context, row.child(1), state, Some(context.routes.toggle_stage_file.bind(path_id)), &stage_lbl);
    emit_fixed_icon(writer, context, row.child(2), file_icon_src, file_icon_style, FIXED_ICON_PX);
    let font_px = commit_ui_font_px(context);
    let budget_px = file_label_budget_px(effective_commit_panel_width(context), indent_px, selected);
    let display_label = truncate_commit_label(display_name, budget_px, font_px);
    writer.text_styled(row.child(3), status_fg, &display_label);
    end_selectable_row(writer, wrapped);
}
