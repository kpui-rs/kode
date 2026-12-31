// @author kongweiguang
#![deny(unsafe_code)]

//! Compact inline dropdown and context menus for the Commit panel toolbar, rows, and stashes.

use kode_git::StageCheckState;
use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::widgets::{FIXED_ICON_PX, MINI_CHEVRON_PX, emit_fixed_icon};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, command_action, g3_action, spacer};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};
use crate::workbench_app::shell_state::CommitGroup;

/// Active Commit-local dropdown or context menu rendered cleanly inside the sidebar bounds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum CommitMenuKind {
    #[default]
    None,
    GroupBy,
    More,
    StashList,
    PreCommitChecks,
    LastCommitHistory,
    FileHistory {
        path: String,
    },
    Row {
        path: String,
    },
    StashRow {
        index: usize,
    },
}

/// Emits the active toolbar menu as a floating overlay so the tree and composer never shift.
pub(crate) fn emit_toolbar_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let menu_w = (super::repo_palette::effective_commit_panel_width(context) - 16.0).clamp(190.0, 260.0);
    let menu_y = 32.0;
    match &context.shell.commit_drawers.active_menu {
        CommitMenuKind::GroupBy => emit_floating_menu_box(writer, context, node, (8.0, menu_y, menu_w, 96.0), |w| {
            emit_group_by_menu(w, context, node.child(100));
        }),
        CommitMenuKind::More => emit_floating_menu_box(writer, context, node, (8.0, menu_y, menu_w, 224.0), |w| {
            emit_more_menu(w, context, node.child(100));
        }),
        CommitMenuKind::StashList => {
            let extra = (context.shell.commit_drawers.stash_items.len().min(12) as f32) * 24.0;
            emit_floating_menu_box(writer, context, node, (8.0, menu_y, menu_w, (96.0 + extra).min(280.0)), |w| {
                super::menus_ext::emit_stash_list_menu(w, context, node.child(100));
            });
        }
        CommitMenuKind::PreCommitChecks => emit_floating_menu_box(writer, context, node, (8.0, menu_y, menu_w, 132.0), |w| {
            super::menus_ext::emit_pre_commit_checks_menu(w, context, node.child(100));
        }),
        CommitMenuKind::FileHistory { path } => emit_floating_menu_box(writer, context, node, (8.0, menu_y, menu_w, 220.0), |w| {
            super::menus_ext::emit_file_history_menu(w, context, node.child(100), path);
        }),
        CommitMenuKind::LastCommitHistory => {
            let count = context.shell.commit_drawers.recent_commits.len().clamp(1, 8);
            let menu_h = (36.0 + count as f32 * 26.0).min(260.0);
            let est_toolbar_y = (context.viewport.height.0 - 296.0).max(36.0);
            let y = (est_toolbar_y - menu_h).clamp(36.0, (context.viewport.height.0 - menu_h - 48.0).max(36.0));
            emit_floating_menu_box(writer, context, node, (8.0, y, menu_w.max(220.0), menu_h), |w| {
                emit_last_commit_history_menu(w, context, node.child(100));
            });
        }
        _ => {}
    }
}

/// Emits the active row context menu (`Row` or `StashRow`) as a floating overlay inside the panel.
pub(crate) fn emit_context_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if context.shell.commit_drawers.pending_discard_path.is_some() {
        return;
    }
    let menu_w = (super::repo_palette::effective_commit_panel_width(context) - 24.0).clamp(190.0, 250.0);
    let max_y = (context.viewport.height.0 - 260.0).max(60.0);
    let menu_y = context
        .shell
        .w6
        .last_pointer_pos
        .map_or(72.0, |p| p.y.0.clamp(36.0, max_y));
    match &context.shell.commit_drawers.active_menu {
        CommitMenuKind::Row { path } => emit_floating_menu_box(writer, context, node, (12.0, menu_y, menu_w, 240.0), |w| {
            emit_file_row_menu(w, context, node.child(100), path);
        }),
        CommitMenuKind::StashRow { index } => emit_floating_menu_box(writer, context, node, (12.0, menu_y, menu_w, 152.0), |w| {
            emit_stash_row_menu(w, context, node.child(100), *index);
        }),
        _ => {}
    }
}

fn emit_floating_menu_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    rect: (f32, f32, f32, f32),
    body: impl FnOnce(&mut SlotWriter),
) {
    let (x, y, w, h) = rect;
    let dismiss_label = tr("common-settings-sc-dismiss");
    writer.begin_container(node.child(50), context.styles.shell.controls.popup_scrim);
    let _ = Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.a11y(SemanticRole::Region, &dismiss_label);
    writer.on_click(context.routes.commit_e2.bind(CommitE2Msg::CloseMenu.encode()));
    writer.end();
    writer.begin_container(node, context.styles.shell.controls.popup_scrim);
    let _ = Anchored::apply_box(writer, x, y, w, h);
    body(writer);
    writer.end();
}

/// Emits the anchored `Last commit` popover listing recent commit messages for one-click recall.
fn emit_last_commit_history_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let e2 = &context.routes.commit_e2;
    let title = tr("git-commit-last-history-title");
    let close_lbl = tr("git-commit-close");
    let items = &context.shell.commit_drawers.recent_commits;
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(
            writer,
            context,
            node.child(1),
            &title,
            e2.bind(CommitE2Msg::CloseMenu.encode()),
            &close_lbl,
        );
        if items.is_empty() {
            let empty = tr("git-commit-last-history-empty");
            writer.text_styled(node.child(2), context.styles.text.dim, &empty);
            return;
        }
        for (idx, item) in items.iter().take(8).enumerate() {
            let row_node = node.child(10 + idx as u64);
            let label = if item.short_oid.is_empty() {
                item.subject.clone()
            } else {
                format!("{} · {}", item.short_oid, item.subject)
            };
            writer.begin_container(row_node, context.styles.shell.controls.menu_item);
            writer.on_click(e2.bind(CommitE2Msg::PickLastCommit(idx as u64).encode()));
            writer.a11y(SemanticRole::MenuItem, &label);
            if !item.short_oid.is_empty() {
                writer.text_styled(row_node.child(1), context.styles.text.dim, &item.short_oid);
            }
            writer.text_styled(row_node.child(2), context.styles.text.body, &item.subject);
            spacer(writer, context, row_node.child(3));
            writer.end();
        }
    });
}

/// Visual emphasis state for a menu row without colliding boolean parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuRowTone {
    Normal,
    Checked,
    Danger,
}

/// Emits the compact `Group By` checkmark menu (`Status`, `Directory`, `Flat`).
fn emit_group_by_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let active = context.shell.commit_group;
    let options = [
        (CommitGroup::Status, KodeIcon::GroupByStatus, tr("git-commit-group-by-status"), 0_u64),
        (CommitGroup::Directory, KodeIcon::GroupByDir, tr("git-commit-group-by-dir"), 1_u64),
        (CommitGroup::Flat, KodeIcon::ListFlat, tr("git-commit-group-by-flat"), 2_u64),
    ];
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        for (idx, (group, icon, label, mode_raw)) in options.into_iter().enumerate() {
            let tone = if active == group { MenuRowTone::Checked } else { MenuRowTone::Normal };
            emit_menu_row(
                writer, context, node.child(1 + idx as u64), icon, &label, tone,
                e2.bind(CommitE2Msg::SetGroupBy(mode_raw).encode()),
            );
        }
    });
}

/// Emits the `[⋮]` overflow menu keeping Stash, Blame, Mode, Pull, Push, and Fetch reachable.
fn emit_more_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let e2 = &context.routes.commit_e2;
    let blame_tone = if context.shell.w6.blame_visible {
        MenuRowTone::Checked
    } else {
        MenuRowTone::Normal
    };
    let mode_lbl = match context.shell.commit_composer.mode {
        kode_git::CommitPanelMode::Changelist => "Switch to Staging Mode", // I18N-ALLOW: compact menu label
        kode_git::CommitPanelMode::Staging => "Switch to Changelist Mode", // I18N-ALLOW: compact menu label
    };
    let stash_count = context.shell.commit_drawers.stash_items.len();
    let stashes_lbl = crate::workbench_app::i18n::tr_args(
        "git-commit-stashes-menu",
        &[("count", kode_core::i18n::ArgValue::Int(stash_count as i64))],
    );
    let rows = [
        (1, KodeIcon::Plus, tr("git-stash-save"), MenuRowTone::Normal, e2.bind(CommitE2Msg::StashSave.encode())),
        (2, KodeIcon::Refresh, tr("git-stash-pop"), MenuRowTone::Normal, e2.bind(CommitE2Msg::StashPop.encode())),
        (3, KodeIcon::ListFlat, stashes_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::OpenStashListMenu.encode())),
        (5, KodeIcon::Info, tr("git-toolbar-blame"), blame_tone, e2.bind(CommitE2Msg::ToggleBlame.encode())),
        (6, KodeIcon::Sliders, mode_lbl.to_owned(), MenuRowTone::Normal, e2.bind(CommitE2Msg::ToggleMode.encode())),
        (8, KodeIcon::GitPull, tr("git-branch-pull"), MenuRowTone::Normal, command_action(context, Command::UpdateProject)),
        (9, KodeIcon::GitPush, tr("git-branch-push"), MenuRowTone::Normal, e2.bind(CommitE2Msg::OpenPushPreview.encode())),
        (10, KodeIcon::Refresh, tr("git-branch-fetch"), MenuRowTone::Normal, g3_action(context, G3Command::GitLogFetch)),
    ];
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        for (idx, (child_id, icon, label, tone, action)) in rows.into_iter().enumerate() {
            if idx == 3 || idx == 5 {
                emit_menu_sep(writer, context, node.child(child_id - 1));
            }
            emit_menu_row(writer, context, node.child(child_id), icon, &label, tone, action);
        }
    });
}

/// Emits the right-click context menu for one Commit file row with zero lost actions.
fn emit_file_row_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let Some(entry) = context
        .view
        .commit_entries
        .iter()
        .find(|item| item.path() == path)
        .or_else(|| {
            context
                .shell
                .w6
                .git_multi
                .commit_groups
                .iter()
                .flat_map(|g| g.entries.iter())
                .find(|item| item.path() == path)
        })
    else {
        return;
    };
    let e2 = &context.routes.commit_e2;
    let path_id = context.intern(path);
    let diff_lbl = tr("git-commit-ctx-show-diff");
    let open_lbl = tr("git-commit-jump-to-source-a11y");
    let copy_lbl = tr("git-commit-copy-path");
    let history_lbl = tr("git-commit-show-history");
    let stash_lbl = tr("git-commit-stash-file");
    let state = entry.stage_state();
    let stage_lbl = if state == StageCheckState::FullyStaged {
        tr("git-commit-ctx-unstage-file")
    } else {
        tr("git-commit-ctx-stage-file")
    };
    let gitignore_lbl = tr("git-tree-gitignore");
    let rollback_lbl = tr("git-commit-ctx-rollback");
    let close_lbl = tr("git-commit-close");
    let stage_tone = if state == StageCheckState::FullyStaged {
        MenuRowTone::Checked
    } else {
        MenuRowTone::Normal
    };
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(writer, context, node.child(1), path, e2.bind(CommitE2Msg::CloseMenu.encode()), &close_lbl);
        emit_menu_row_spec(writer, context, node.child(2), MenuRowSpec { icon: KodeIcon::DiffSideBySide, label: &diff_lbl, shortcut: Some("Ctrl+D"), tone: MenuRowTone::Normal, action: e2.bind(CommitE2Msg::OpenDiff(path_id).encode()) });
        emit_menu_row(writer, context, node.child(3), KodeIcon::GoToDef, &open_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::JumpToSourcePath(path_id).encode()));
        emit_menu_row(writer, context, node.child(9), KodeIcon::CopyPath, &copy_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::CopyFilePath(path_id).encode()));
        emit_menu_row(writer, context, node.child(10), KodeIcon::Refresh, &history_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::ShowFileHistory(path_id).encode()));
        emit_menu_sep(writer, context, node.child(4));
        emit_menu_row(writer, context, node.child(5), KodeIcon::Check, &stage_lbl, stage_tone, context.routes.toggle_stage_file.bind(path_id));
        emit_menu_row(writer, context, node.child(11), KodeIcon::ListFlat, &stash_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::StashFile(path_id).encode()));
        if entry.is_untracked() {
            emit_menu_row(writer, context, node.child(6), KodeIcon::Plus, &gitignore_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::AddToGitignore(path_id).encode()));
        }
        if state != StageCheckState::Conflict {
            emit_menu_sep(writer, context, node.child(7));
            emit_menu_row(writer, context, node.child(8), KodeIcon::Trash, &rollback_lbl, MenuRowTone::Danger, context.routes.extra_w9.commit_discard_file.bind(path_id));
        }
    });
}

/// Emits the right-click context menu for one Stash entry row.
fn emit_stash_row_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    index: usize,
) {
    let e2 = &context.routes.commit_e2;
    let idx = index as u64;
    let title = format!("stash@{{{index}}}");
    let apply_lbl = tr("git-stash-apply");
    let pop_lbl = tr("git-stash-pop");
    let diff_lbl = tr("git-stash-diff");
    let drop_lbl = tr("git-stash-drop");
    let close_lbl = tr("git-commit-close");
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(
            writer,
            context,
            node.child(1),
            &title,
            e2.bind(CommitE2Msg::CloseMenu.encode()),
            &close_lbl,
        );
        emit_menu_row(writer, context, node.child(2), KodeIcon::Check, &apply_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::StashApply(idx).encode()));
        emit_menu_row(writer, context, node.child(3), KodeIcon::Refresh, &pop_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::StashPopAt(idx).encode()));
        emit_menu_row(writer, context, node.child(4), KodeIcon::DiffSideBySide, &diff_lbl, MenuRowTone::Normal, e2.bind(CommitE2Msg::StashDiff(idx).encode()));
        emit_menu_sep(writer, context, node.child(5));
        emit_menu_row(writer, context, node.child(6), KodeIcon::Trash, &drop_lbl, MenuRowTone::Danger, e2.bind(CommitE2Msg::StashDropPrompt(idx).encode()));
    });
}

pub(super) fn emit_menu_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    close_action: BoundAction,
    close_label: &str,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        let (_, short_name) = super::widgets::split_parent_and_name(title);
        writer.text_styled(node.child(1), context.styles.text.dim, short_name);
        spacer(writer, context, node.child(2));
        super::widgets::emit_compact_icon_action(
            writer,
            context,
            node.child(3),
            KodeIcon::Close,
            context.styles.text.dim,
            close_action,
            close_label,
        );
    });
}

pub(super) fn emit_menu_sep(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
}

struct MenuRowSpec<'a> {
    icon: KodeIcon,
    label: &'a str,
    shortcut: Option<&'a str>,
    tone: MenuRowTone,
    action: BoundAction,
}

pub(super) fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    tone: MenuRowTone,
    action: BoundAction,
) {
    emit_menu_row_spec(writer, context, node, MenuRowSpec { icon, label, shortcut: None, tone, action });
}

fn emit_menu_row_spec(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    spec: MenuRowSpec<'_>,
) {
    let fg = match spec.tone {
        MenuRowTone::Danger => context.styles.text.error,
        MenuRowTone::Checked => context.styles.text.accent,
        MenuRowTone::Normal => context.styles.text.body,
    };
    let icon_fg = match spec.tone {
        MenuRowTone::Danger => context.styles.text.error,
        MenuRowTone::Checked => context.styles.text.accent,
        MenuRowTone::Normal => context.styles.text.muted,
    };
    let a11y_label = match spec.shortcut {
        Some(sc) => format!("{} ({sc})", spec.label),
        None => spec.label.to_owned(),
    };
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(spec.action);
    writer.a11y(SemanticRole::MenuItem, &a11y_label);
    emit_fixed_icon(writer, context, node.child(1), spec.icon.source(), icon_fg, FIXED_ICON_PX);
    writer.text_styled(node.child(2), fg, spec.label);
    spacer(writer, context, node.child(3));
    if let Some(sc) = spec.shortcut {
        writer.text_styled(node.child(5), context.styles.text.dim, sc);
    }
    if spec.tone == MenuRowTone::Checked {
        emit_fixed_icon(writer, context, node.child(4), KodeIcon::Check.source(), context.styles.text.accent, MINI_CHEVRON_PX);
    }
    writer.end();
}
