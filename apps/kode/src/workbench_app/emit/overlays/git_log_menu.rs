// @author kongweiguang
#![deny(unsafe_code)]

//! Grouped Git Log commit right-click context menu emitter with icons, dividers, and shortcut hints.

use kpui::prelude::{NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::bottom::git_log::GitLogW9Routes;
use super::super::bottom::git_log::log_models::{CommitContextMenuState, CommitMenuAction};
use super::super::common::{RenderContext, command_action};
use super::context_menu::{AnchorSlot, emit_anchored_popup, estimate_menu_height};
use super::menu_kit::{MenuRowSpec, clamp_origin, emit_separator};
use crate::icons::KodeIcon;
use crate::workbench_app::messages::Command;

/// Fixed popup width used for viewport clamping/flip calculations.
const COMMIT_MENU_WIDTH_PX: f32 = 280.0;

/// Exact rendered outer height of the 6-group, 13-item commit context menu.
fn commit_menu_height_px() -> f32 {
    estimate_menu_height(
        CommitMenuAction::ALL.len(),
        CommitMenuAction::GROUPS.len().saturating_sub(1),
    )
}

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
    let menu_h = commit_menu_height_px();
    let clamped = clamp_origin(
        Rect {
            origin,
            size: Size::new(Px(1.0), Px(1.0)),
        },
        Size::new(Px(COMMIT_MENU_WIDTH_PX), Px(menu_h)),
        context.viewport,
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
            emit_separator(writer, context, menu.child(200 + group_idx as u64));
        }
        let parent = menu.child(100 + group_idx as u64);
        for (item_idx, &action) in group.iter().enumerate() {
            let enabled = menu_state.is_action_enabled(action);
            emit_menu_row(
                writer,
                context,
                parent.child(1 + item_idx as u64),
                action,
                &menu_state.short_oid,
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
    short_oid: &str,
    enabled: bool,
    routes: GitLogW9Routes,
) {
    let label = action.label_for(short_oid);
    let bound = match (enabled, routes.commit_menu_action) {
        (true, Some(route)) => route.bind(action.raw()),
        _ => command_action(context, Command::Noop),
    };
    let spec = MenuRowSpec::item(
        icon_for_commit_action(action).source(),
        &label,
        action.shortcut(),
        bound,
    )
    .with_enabled(enabled)
    .with_disabled_a11y_value();
    super::menu_kit::emit_menu_row(writer, context, row, spec);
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
    use super::super::context_menu::{clamp_menu_placement, status_bar_safe_viewport};
    use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;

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

    fn sample_menu_state() -> CommitContextMenuState {
        CommitContextMenuState {
            handle: kode_git::CommitHandle::new(7),
            oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            short_oid: "0123456".to_owned(),
            subject: "feat: commit row menu".to_owned(),
            repo_gen: 1,
            is_head: false,
            has_parent: true,
            has_child: true,
            can_undo: false,
            can_edit_message: false,
            repo_name: "repo_b".to_owned(),
            repo_root: std::path::PathBuf::from("repo_b"),
        }
    }

    fn emit_sample_menu(
        writer: &mut SlotWriter,
        ctx: &RenderContext<'_>,
        _state: &crate::workbench_app::messages::WorkbenchState,
    ) {
        let mut shell = ctx.shell.clone();
        shell.w6.last_pointer_pos = Some(Point::new(Px(1270.0), Px(810.0)));
        let patched = super::super::test_kit::empty_render_context(
            ctx.styles,
            ctx.editor_font_tier,
            ctx.routes,
            ctx.view,
            &shell,
            ctx.paths,
            ctx.viewport,
        );
        let menu_state = sample_menu_state();
        emit_commit_context_menu(
            writer,
            &patched,
            NodeKey::from_str("kode/git_log/commit_menu_overlay"),
            &menu_state,
            ctx.routes.git_log_w9,
        );
    }

    #[test]
    fn commit_menu_emits_six_core_items_clamps_viewport_and_marks_scrim_region() {
        let (_ws, rt, root) = super::super::test_kit::run_emit_probe("w46-commit-menu", emit_sample_menu);
        let kernel = rt.kernel();
        let slots = kernel.committed_scope_slots(root).unwrap_or(&[]);

        let scrim_key = NodeKey::from_str("kode/git_log/commit_menu_overlay");
        let scrim_idx = slots
            .iter()
            .position(|slot| slot.key == scrim_key)
            .unwrap_or_else(|| panic!("missing commit menu scrim"));
        assert_eq!(
            kernel.committed_a11y(root, scrim_idx as u32).map(|(r, _)| r),
            Some(SemanticRole::Region),
            "commit menu scrim must expose SemanticRole::Region, never Button"
        );

        let a11y_items = super::super::test_kit::a11y_names(kernel, root, SemanticRole::MenuItem);
        for action in [
            CommitMenuAction::CopyRevision,
            CommitMenuAction::CheckoutRevision,
            CommitMenuAction::NewBranch,
            CommitMenuAction::CherryPick,
            CommitMenuAction::ResetBranch,
            CommitMenuAction::CompareWithLocal,
        ] {
            let expected = action.label_for("0123456");
            assert!(
                a11y_items.iter().any(|name| name.starts_with(&expected)),
                "missing menu item {expected:?} in {a11y_items:?}"
            );
        }

        assert_commit_menu_bottom_right_clamp(kernel, root);
    }

    fn assert_commit_menu_bottom_right_clamp(
        kernel: &kpui::kernel::Kernel,
        root: kpui::types::ScopeId,
    ) {
        let menu_h = commit_menu_height_px();
        assert!((menu_h - 417.0).abs() < 0.01, "expected exact 13-item/5-sep height 417px, got {menu_h}");
        let menu_key = NodeKey::from_str("kode/git_log/commit_menu_overlay").child(1);
        let over = kernel
            .committed_layout_override(root, kpui::types::LocalNodeKey::semantic(menu_key))
            .unwrap_or_else(|| panic!("missing commit menu layout override"));
        let max_bottom = 820.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
        assert!(
            over.offset_y_px() + menu_h <= max_bottom + 0.01,
            "commit menu overlapped status bar: y={} + h={menu_h} > {max_bottom}",
            over.offset_y_px()
        );
        let clamped = clamp_menu_placement(
            Rect { origin: Point::new(Px(1270.0), Px(810.0)), size: Size::new(Px(1.0), Px(1.0)) },
            Size::new(Px(COMMIT_MENU_WIDTH_PX), Px(menu_h)),
            status_bar_safe_viewport(Size::new(Px(1280.0), Px(820.0))),
            Px(DEFAULT_POPOVER_MARGIN_PX),
        )
        .unwrap_or_else(|| panic!("expected valid popover placement"));
        let origin = clamped.origin();
        assert!(clamped.flipped_above() && clamped.flipped_left());
        assert!(origin.x.0 >= DEFAULT_POPOVER_MARGIN_PX);
        assert!(origin.x.0 + COMMIT_MENU_WIDTH_PX <= 1280.0 - DEFAULT_POPOVER_MARGIN_PX);
        assert!(origin.y.0 >= DEFAULT_POPOVER_MARGIN_PX);
        assert!(origin.y.0 + menu_h <= max_bottom + 0.01);
    }

    #[test]
    fn commit_menu_clamps_inside_viewport_across_all_four_corners() {
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let safe_vp = status_bar_safe_viewport(viewport);
        let menu_h = commit_menu_height_px();
        let menu_size = Size::new(Px(COMMIT_MENU_WIDTH_PX), Px(menu_h));
        let margin = Px(DEFAULT_POPOVER_MARGIN_PX);
        let max_bottom = viewport.height.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - margin.0;
        for (x, y, expect_left, expect_above) in [
            (0.0, 0.0, false, false),
            (1278.0, 2.0, true, false),
            (2.0, 818.0, false, true),
            (1278.0, 818.0, true, true),
        ] {
            let placement = clamp_menu_placement(
                Rect {
                    origin: Point::new(Px(x), Px(y)),
                    size: Size::new(Px(1.0), Px(1.0)),
                },
                menu_size,
                safe_vp,
                margin,
            )
            .unwrap_or_else(|| panic!("missing placement for corner ({x}, {y})"));
            let origin = placement.origin();
            assert_eq!(placement.flipped_left(), expect_left, "corner ({x}, {y})");
            assert_eq!(placement.flipped_above(), expect_above, "corner ({x}, {y})");
            assert!(origin.x.0 >= margin.0, "left overflow at ({x}, {y}): {}", origin.x.0);
            assert!(
                origin.x.0 + COMMIT_MENU_WIDTH_PX <= viewport.width.0 - margin.0,
                "right overflow at ({x}, {y}): {}",
                origin.x.0
            );
            assert!(origin.y.0 >= margin.0, "top overflow at ({x}, {y}): {}", origin.y.0);
            assert!(
                origin.y.0 + menu_h <= max_bottom + 0.01,
                "status-bar overlap at ({x}, {y}): y={} + {menu_h} > {max_bottom}",
                origin.y.0
            );
        }
    }
}
