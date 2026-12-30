// @author kongweiguang
#![deny(unsafe_code)]

//! Grouped Git Log commit right-click context menu emitter with icons, dividers, and shortcut hints.

use kpui::prelude::{NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::bottom::git_log::GitLogW9Routes;
use super::super::bottom::git_log::log_models::{CommitContextMenuState, CommitMenuAction};
use super::super::common::{RenderContext, command_action, spacer};
use super::context_menu::{AnchorSlot, emit_anchored_popup, solve_anchor_point};
use crate::icons::KodeIcon;
use crate::workbench_app::messages::Command;

/// Fixed popup footprint used for viewport clamping/flip calculations.
const COMMIT_MENU_WIDTH_PX: f32 = 280.0;
const COMMIT_MENU_HEIGHT_PX: f32 = 382.0;

/// Emits the 6-group divided commit context menu anchored at the last pointer position.
pub(crate) fn emit_commit_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    menu_state: &CommitContextMenuState,
    routes: GitLogW9Routes,
) {
    let origin = context.shell.w6.last_pointer_pos.unwrap_or_else(|| {
        Point::new(
            Px((context.viewport.width.0 * 0.45).max(160.0)),
            Px((context.viewport.height.0 - 280.0).max(80.0)),
        )
    });
    let clamped = solve_anchor_point(
        Rect {
            origin,
            size: Size::new(Px(1.0), Px(1.0)),
        },
        Size::new(Px(COMMIT_MENU_WIDTH_PX), Px(COMMIT_MENU_HEIGHT_PX)),
        context.viewport,
        context.shell.scale_factor,
    );
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset: clamped,
    };
    let menu = node.child(1);
    let dismiss = command_action(context, Command::CloseOverlays);
    emit_anchored_popup(writer, context, node, menu, slot, dismiss, |writer| {
        writer.a11y(SemanticRole::Menu, "Git Commit Context Menu");
        emit_menu_groups(writer, context, menu, menu_state, routes);
    });
}

fn emit_menu_groups(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    menu_state: &CommitContextMenuState,
    routes: GitLogW9Routes,
) {
    for (group_idx, group) in CommitMenuAction::GROUPS.iter().enumerate() {
        if group_idx > 0 {
            writer.begin_container(
                menu.child(200 + group_idx as u64),
                context.styles.shell.controls.menu_separator,
            );
            writer.end();
        }
        let parent = menu.child(100 + group_idx as u64);
        for (item_idx, &action) in group.iter().enumerate() {
            let enabled = menu_state.is_action_enabled(action);
            emit_menu_row(
                writer,
                context,
                parent.child(1 + item_idx as u64),
                action,
                enabled,
                routes,
            );
        }
    }
}

fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    action: CommitMenuAction,
    enabled: bool,
    routes: GitLogW9Routes,
) {
    let label = action.label();
    let shortcut = action.shortcut();
    let icon_style = if enabled {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    let text_style = if enabled {
        context.styles.text.body
    } else {
        context.styles.text.dim
    };
    let bound = match (enabled, routes.commit_menu_action) {
        (true, Some(route)) => route.bind(action.raw()),
        _ => command_action(context, Command::Noop),
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    let a11y_label = if shortcut.is_empty() {
        label.clone()
    } else {
        format!("{label} {shortcut}")
    };
    writer.a11y(SemanticRole::MenuItem, &a11y_label);
    if !enabled {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
    }
    writer.on_click(bound);
    writer.icon_source(row.child(1), icon_for_commit_action(action).source(), icon_style);
    writer.text_styled(row.child(2), text_style, &label);
    if !shortcut.is_empty() {
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), context.styles.text.dim, shortcut);
    }
    writer.end();
}

/// Maps every grouped commit menu action to a crisp semantic icon.
const fn icon_for_commit_action(action: CommitMenuAction) -> KodeIcon {
    match action {
        CommitMenuAction::CopyRevision => KodeIcon::Copy,
        CommitMenuAction::CreatePatch => KodeIcon::Plus,
        CommitMenuAction::CherryPick => KodeIcon::GitPull,
        CommitMenuAction::CheckoutRevision => KodeIcon::GitBranch,
        CommitMenuAction::CompareWithLocal => KodeIcon::DiffSideBySide,
        CommitMenuAction::ResetBranch => KodeIcon::Undo,
        CommitMenuAction::RevertCommit => KodeIcon::Redo,
        CommitMenuAction::UndoCommit => KodeIcon::Trash,
        CommitMenuAction::EditCommitMessage => KodeIcon::Rename,
        CommitMenuAction::NewBranch => KodeIcon::GitBranch,
        CommitMenuAction::NewTag => KodeIcon::Tag,
        CommitMenuAction::GoToChild => KodeIcon::ArrowLeft,
        CommitMenuAction::GoToParent => KodeIcon::ArrowRight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_menu_covers_all_thirteen_actions_in_six_groups() {
        assert_eq!(CommitMenuAction::GROUPS.len(), 6);
        let flattened: Vec<CommitMenuAction> = CommitMenuAction::GROUPS
            .iter()
            .flat_map(|g| g.iter().copied())
            .collect();
        assert_eq!(flattened.len(), CommitMenuAction::ALL.len());
        assert_eq!(flattened.as_slice(), &CommitMenuAction::ALL);
        assert_eq!(CommitMenuAction::CopyRevision.shortcut(), "Ctrl+Alt+Shift+C");
        assert_eq!(CommitMenuAction::EditCommitMessage.shortcut(), "F2");
        assert_eq!(CommitMenuAction::NewBranch.shortcut(), "Ctrl+Alt+N");
        assert_eq!(CommitMenuAction::GoToChild.shortcut(), "Left");
        assert_eq!(CommitMenuAction::GoToParent.shortcut(), "Right");
    }

    #[test]
    fn commit_menu_disables_head_and_nav_actions_when_ineligible() {
        let state = CommitContextMenuState {
            handle: kode_git::CommitHandle::new(1),
            oid: "0123456789abcdef".to_owned(),
            short_oid: "0123456".to_owned(),
            subject: "sample".to_owned(),
            repo_gen: 1,
            is_head: false,
            has_parent: false,
            has_child: true,
            can_undo: false,
            can_edit_message: false,
            repo_name: "repo".to_owned(),
            repo_root: std::path::PathBuf::new(),
        };
        assert!(!state.is_action_enabled(CommitMenuAction::UndoCommit));
        assert!(!state.is_action_enabled(CommitMenuAction::EditCommitMessage));
        assert!(!state.is_action_enabled(CommitMenuAction::GoToParent));
        assert!(state.is_action_enabled(CommitMenuAction::GoToChild));
        assert!(state.is_action_enabled(CommitMenuAction::ResetBranch));
        assert!(state.is_action_enabled(CommitMenuAction::CreatePatch));
    }
}
