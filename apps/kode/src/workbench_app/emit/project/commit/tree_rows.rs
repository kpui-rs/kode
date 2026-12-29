// @author kongweiguang
#![deny(unsafe_code)]

//! Clean IDEA-style row emitters for Commit root buckets, folders, and changed files.

use kode_core::workspace::GitFileStatus;
use kode_git::{ChangeTreeEntry, FolderStateSummary, StageCheckState};
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::widgets::{
    BucketSummary, FIXED_ICON_PX, emit_checkbox, emit_fixed_icon, split_parent_and_name,
};
use crate::icons::KodeIcon;
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::emit::common::{RenderContext, git_style, spacer};
use crate::workbench_app::i18n::tr;

/// Presentation and action inputs for one top-level Commit bucket row.
pub(super) struct RootBucketSpec<'a> {
    pub(super) label: &'a str,
    pub(super) summary: BucketSummary,
    pub(super) collapsed: bool,
    pub(super) toggle_collapse: BoundAction,
    pub(super) toggle_stage: BoundAction,
}

/// Emits a top-level collapsible root group (`Changes (N)` or `Unversioned Files (N)`).
pub(super) fn emit_root_bucket_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    spec: RootBucketSpec<'_>,
) {
    let chevron = if spec.collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let title = format!("{} ({})", spec.label, spec.summary.total);
    let stage_lbl = tr("git-tree-stage-toggle");
    let stage_action =
        (spec.summary.state != StageCheckState::Conflict).then_some(spec.toggle_stage);
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(spec.toggle_collapse);
        writer.a11y(SemanticRole::Button, &title);
        emit_fixed_icon(
            writer,
            context,
            row.child(2),
            chevron.source(),
            context.styles.text.muted,
            FIXED_ICON_PX,
        );
        writer.end();

        emit_checkbox(
            writer,
            context,
            row.child(3),
            spec.summary.state,
            stage_action,
            &stage_lbl,
        );

        writer.begin_container(row.child(4), context.styles.shell.frame.topbar_group);
        writer.on_click(spec.toggle_collapse);
        writer.text_styled(row.child(5), context.styles.text.body, &title);
        writer.end();
    });
}

/// Emits one nested directory row with chevron, vector tri-state checkbox, and folder icon.
pub(super) fn emit_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    folder: &str,
    summary: FolderStateSummary,
    collapsed: bool,
) {
    let folder_id = context.intern(folder);
    let chevron = if collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let state = summary.state();
    let (_, short_name) = split_parent_and_name(folder);
    let title = format!("{short_name} ({})", summary.total());
    let stage_lbl = tr("git-tree-stage-toggle");
    let stage_action = (state != StageCheckState::Conflict)
        .then(|| context.routes.toggle_stage_folder.bind(folder_id));
    let (folder_src, folder_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        short_name,
        if collapsed {
            EntryKind::FolderCollapsed
        } else {
            EntryKind::FolderExpanded
        },
    );
    writer.container(row, context.styles.shell.dock.tree_row, |writer| {
        writer.begin_container(row.child(1), context.styles.shell.frame.topbar_group);
        writer.on_click(context.routes.toggle_commit_folder.bind(folder_id));
        emit_fixed_icon(
            writer,
            context,
            row.child(2),
            chevron.source(),
            context.styles.text.muted,
            FIXED_ICON_PX,
        );
        writer.end();

        emit_checkbox(
            writer,
            context,
            row.child(3),
            state,
            stage_action,
            &stage_lbl,
        );

        emit_fixed_icon(
            writer,
            context,
            row.child(4),
            folder_src,
            folder_style,
            FIXED_ICON_PX,
        );
        writer.text_styled(row.child(5), context.styles.text.dim, &title);
    });
}

/// Emits one clean IDEA file row: vector checkbox, `16x16` file icon, colored filename,
/// muted parent directory path (when requested), and right-aligned Git status badge.
///
/// Permanent per-row `File`/`Plus`/`Trash` buttons are intentionally removed; Open File,
/// Stage, Add to `.gitignore`, and Rollback live on double-click / `F4` / `Space` / `Delete`
/// and the right-click context menu.
pub(super) fn emit_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &ChangeTreeEntry,
    display_name: &str,
    show_parent_hint: bool,
) {
    let path_id = context.intern(entry.path());
    let state = entry.stage_state();
    let status = entry_file_status(entry);
    let status_fg = git_style(context, status);
    let stage_lbl = tr("git-tree-stage-toggle");
    let selected = context.shell.commit_drawers.tree_nav.selected_path() == Some(entry.path());
    let row_style = if selected {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.dock.tree_row
    };
    let (parent_dir, file_name) = if show_parent_hint {
        split_parent_and_name(entry.path())
    } else {
        ("", display_name)
    };
    let (file_icon_src, file_icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        file_name,
        EntryKind::File,
    );
    let e2 = &context.routes.commit_e2;
    writer.begin_container(row, row_style);
    // Primary click selects the file and opens Diff; double-click opens editable source.
    writer.on_click(e2.bind(CommitE2Msg::OpenDiff(path_id).encode()));
    writer.on_double_click(context.routes.open_file.bind(path_id));
    writer.on_secondary_click(e2.bind(CommitE2Msg::OpenRowContextMenu(path_id).encode()));
    writer.a11y(SemanticRole::TreeItem, entry.path());

    emit_checkbox(
        writer,
        context,
        row.child(1),
        state,
        Some(context.routes.toggle_stage_file.bind(path_id)),
        &stage_lbl,
    );
    emit_fixed_icon(
        writer,
        context,
        row.child(2),
        file_icon_src,
        file_icon_style,
        FIXED_ICON_PX,
    );
    writer.text_styled(row.child(3), status_fg, file_name);
    if !parent_dir.is_empty() {
        writer.text_styled(row.child(4), context.styles.text.dim, parent_dir);
    }
    spacer(writer, context, row.child(5));
    writer.text_static(row.child(6), status_fg, entry.badge());
    writer.end();
}

/// Converts a `ChangeTreeEntry` badge into the shared workspace status color token.
const fn entry_file_status(entry: &ChangeTreeEntry) -> GitFileStatus {
    if matches!(entry.stage_state(), StageCheckState::Conflict) {
        GitFileStatus::Conflict
    } else if entry.is_untracked() {
        GitFileStatus::Untracked
    } else if entry.is_deleted() {
        GitFileStatus::Deleted
    } else if entry.is_added() {
        GitFileStatus::Added
    } else {
        GitFileStatus::Modified
    }
}
