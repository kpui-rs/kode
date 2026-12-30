// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored Explorer right-click menu and Trash confirmation modals.
//!
//! Explorer `F2` rename uses the inline tree `NameInput` exclusively.

use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
use kpui::prelude::{NodeKey, Point, Px, SemanticRole, Size, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, key, spacer, text_button};
use super::super::statusbar::actions::StatusbarMsg;
use super::context_menu::{
    AnchorSlot, clamp_menu_placement, emit_anchored_popup, estimate_menu_height,
    status_bar_safe_viewport,
};
use crate::explorer::ops::{EXPLORER_CONTEXT_MENU, ExplorerMenuAction, ExplorerMenuDescriptor};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::messages::Command;

/// Fallback anchor used only when a context menu is opened without a recorded pointer position.
const FALLBACK_MENU_ANCHOR: (f32, f32) = (220.0, 74.0);

/// Computes the exact rendered height of the grouped Explorer context menu.
fn explorer_menu_height_px() -> f32 {
    let items: usize = MENU_GROUPS.iter().map(|g| g.len()).sum();
    estimate_menu_height(items, MENU_GROUPS.len().saturating_sub(1))
}

/// Clamps the Explorer context menu origin inside the status-bar-safe viewport.
fn clamp_explorer_menu_origin(anchor: (f32, f32), viewport: Size<Px>) -> Point<Px> {
    let anchor_rect = kpui::prelude::Rect {
        origin: Point::new(Px(anchor.0), Px(anchor.1)),
        size: Size::new(Px(0.0), Px(0.0)),
    };
    clamp_menu_placement(
        anchor_rect,
        Size::new(tokens::MENU_MAX_W, Px(explorer_menu_height_px())),
        status_bar_safe_viewport(viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|placement| placement.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)))
}

/// Resolves the logical origin for the currently open Explorer menu target.
fn resolve_menu_anchor(context: &RenderContext<'_>) -> (f32, f32) {
    context
        .shell
        .w6
        .explorer_menu_anchor
        .or_else(|| context.shell.w6.last_pointer_pos.map(|p| (p.x.0, p.y.0)))
        .unwrap_or(FALLBACK_MENU_ANCHOR)
}

/// Logical action groups separated by horizontal dividers in the Explorer context menu.
const MENU_GROUPS: &[&[ExplorerMenuAction]] = &[
    &[ExplorerMenuAction::NewFile, ExplorerMenuAction::NewFolder],
    &[
        ExplorerMenuAction::RevealInFileManager,
        ExplorerMenuAction::OpenInTerminal,
        ExplorerMenuAction::ShowFileHistory,
        ExplorerMenuAction::CompareWithBranch,
    ],
    &[
        ExplorerMenuAction::Cut,
        ExplorerMenuAction::Copy,
        ExplorerMenuAction::Paste,
        ExplorerMenuAction::Duplicate,
    ],
    &[
        ExplorerMenuAction::CopyPath,
        ExplorerMenuAction::CopyRelativePath,
        ExplorerMenuAction::CopyAsPrompt,
    ],
    &[ExplorerMenuAction::Rename, ExplorerMenuAction::Trash],
];

/// Emits Explorer context menu or Trash confirmation modal when active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if let Some(pending) = context
        .shell
        .statusbar_picker
        .permanent_delete_confirm
        .as_ref()
    {
        emit_permanent_delete_modal(writer, context, pending);
        return;
    }
    if let Some((path, is_dir)) = context.shell.w6.explorer_trash_confirm.as_ref() {
        emit_trash_confirm_modal(writer, context, path, *is_dir);
        return;
    }
    let Some(_target) = context.shell.w6.explorer_menu_target.as_deref() else {
        return;
    };
    let offset = clamp_explorer_menu_origin(resolve_menu_anchor(context), context.viewport);
    let scrim = key("kode/explorer_menu/scrim");
    let menu = key("kode/explorer_menu/menu");
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset,
    };
    let dismiss = command_action(context, Command::CloseOverlays);
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        writer.a11y(SemanticRole::Menu, "Explorer Context Menu");
        emit_items(writer, context, menu);
    });
}

/// Returns true when `target` refers to the workspace root row.
pub(crate) fn is_root_target(target: &str) -> bool {
    target.trim().trim_matches('/').is_empty()
}

/// Target and clipboard flags controlling Explorer context-menu item eligibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MenuEnableContext {
    pub(crate) is_root: bool,
    pub(crate) has_clipboard: bool,
}

/// Evaluates whether an Explorer context-menu item should be interactive for the current target.
pub(crate) const fn is_menu_action_enabled(
    desc: &ExplorerMenuDescriptor,
    ctx: MenuEnableContext,
) -> bool {
    (!desc.requires_non_root || !ctx.is_root) && (!desc.requires_clipboard || ctx.has_clipboard)
}

/// Emits all Explorer context menu entries organized into logical groups with dividers.
fn emit_items(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let target = context.shell.w6.explorer_menu_target.as_deref().unwrap_or("");
    let enable_ctx = MenuEnableContext {
        is_root: is_root_target(target),
        has_clipboard: context.shell.w6.explorer_clipboard_count > 0,
    };
    for (group_idx, actions) in MENU_GROUPS.iter().enumerate() {
        if group_idx > 0 {
            writer.begin_container(
                menu.child(200 + group_idx as u64),
                context.styles.shell.controls.menu_separator,
            );
            writer.end();
        }
        let parent = menu.child(100 + group_idx as u64);
        for (index, action) in actions.iter().enumerate() {
            let Some(desc) = EXPLORER_CONTEXT_MENU.iter().find(|d| d.action == *action) else {
                continue;
            };
            let label = crate::workbench_app::i18n::tr(desc.label);
            let enabled = is_menu_action_enabled(desc, enable_ctx);
            emit_explorer_menu_row(
                writer,
                context,
                parent.child(1 + index as u64),
                desc,
                &label,
                enabled,
            );
        }
    }
}

/// Emits one Explorer menu item row, dimming and disabling click routing when ineligible.
fn emit_explorer_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    desc: &ExplorerMenuDescriptor,
    label: &str,
    enabled: bool,
) {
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
    let bound = if enabled {
        context.routes.explorer_menu_action.bind(desc.action as u64)
    } else {
        command_action(context, Command::Noop)
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    if !enabled {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
    }
    writer.on_click(bound);
    writer.icon_source(row.child(1), icon_for_action(desc.action).source(), icon_style);
    writer.text_styled(row.child(2), text_style, label);
    if !desc.shortcut.is_empty() {
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), context.styles.text.dim, desc.shortcut);
    }
    writer.end();
}

/// Emits the explicit OS Recycle Bin confirmation dialog (never silent hard-delete).
fn emit_trash_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    path: &str,
    is_dir: bool,
) {
    let scrim = key("kode/explorer_trash/scrim");
    let card = key("kode/explorer_trash/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(command_action(context, Command::ExplorerTrashCancel));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let kind = crate::workbench_app::i18n::tr(if is_dir {
        "explorer-trash-kind-dir"
    } else {
        "explorer-trash-kind-file"
    });
    let msg = crate::workbench_app::i18n::tr_args(
        "explorer-trash-confirm-msg",
        &[
            ("label", kode_core::i18n::ArgValue::Str(&kind)),
            ("path", kode_core::i18n::ArgValue::Str(path)),
        ],
    );
    let safe_note = crate::workbench_app::i18n::tr("explorer-trash-safe-note");
    writer.text_styled(card.child(1), context.styles.text.title, &msg);
    writer.text_styled(card.child(2), context.styles.text.dim, &safe_note);
    writer.container(
        card.child(3),
        context.styles.shell.frame.fit_row,
        |writer| {
            let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
            let trash_lbl = crate::workbench_app::i18n::tr("explorer-menu-trash");
            text_button(
                writer,
                card.child(4),
                context.styles.shell.controls.button,
                &cancel_lbl,
                context.styles.text.muted,
                command_action(context, Command::ExplorerTrashCancel),
            );
            text_button(
                writer,
                card.child(5),
                context.styles.shell.controls.button_for(&trash_lbl, true),
                &trash_lbl,
                context.styles.text.white,
                command_action(context, Command::ExplorerTrashConfirm),
            );
        },
    );
    writer.end();
    writer.end();
}

/// Emits the E0-009 second-stage permanent delete confirmation modal when Recycle Bin is unavailable.
///
/// Default focus is strictly placed on Cancel so accidental Enter never causes irreversible loss.
fn emit_permanent_delete_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &super::super::statusbar::pickers::PermanentDeleteConfirmState,
) {
    let path = pending.path.as_str();
    let is_dir = pending.is_dir;
    let focused_cancel = pending.focused_cancel;
    let sb = &context.routes.statusbar;
    let scrim = key("kode/explorer_permanent_delete/scrim");
    let card = key("kode/explorer_permanent_delete/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(sb.bind(StatusbarMsg::PermanentDeleteCancel.encode()));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    let kind = if is_dir { "folder" } else { "file" };
    let title = format!("Permanently delete {kind} \"{path}\"?");
    let warning = "Recycle Bin is unavailable on this volume. Deleting permanently cannot be undone.";
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.text_styled(card.child(2), context.styles.text.dim, warning);
    writer.container(card.child(3), context.styles.shell.frame.fit_row, |writer| {
        let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
        let delete_lbl = "Permanently Delete";
        text_button(
            writer,
            card.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(&cancel_lbl, focused_cancel),
            &cancel_lbl,
            if focused_cancel {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            sb.bind(StatusbarMsg::PermanentDeleteCancel.encode()),
        );
        text_button(
            writer,
            card.child(5),
            context
                .styles
                .shell
                .controls
                .button_for(delete_lbl, !focused_cancel),
            delete_lbl,
            if focused_cancel {
                context.styles.text.body
            } else {
                context.styles.text.white
            },
            sb.bind(StatusbarMsg::PermanentDeleteConfirm.encode()),
        );
    });
    writer.end();
    writer.end();
}

/// Maps each Explorer context menu action to a crisp semantic icon (zero `File` fallbacks).
const fn icon_for_action(action: ExplorerMenuAction) -> KodeIcon {
    match action {
        ExplorerMenuAction::NewFile => KodeIcon::NewFile,
        ExplorerMenuAction::NewFolder => KodeIcon::NewFolder,
        ExplorerMenuAction::RevealInFileManager => KodeIcon::FolderOpen,
        ExplorerMenuAction::ShowFileHistory => KodeIcon::GitLog,
        ExplorerMenuAction::CompareWithBranch => KodeIcon::DiffSideBySide,
        ExplorerMenuAction::OpenInTerminal => KodeIcon::Terminal,
        ExplorerMenuAction::Cut => KodeIcon::Cut,
        ExplorerMenuAction::Copy => KodeIcon::Copy,
        ExplorerMenuAction::Paste => KodeIcon::Paste,
        ExplorerMenuAction::Duplicate => KodeIcon::Copy,
        ExplorerMenuAction::CopyPath => KodeIcon::CopyPath,
        ExplorerMenuAction::CopyRelativePath => KodeIcon::ListFlat,
        ExplorerMenuAction::CopyAsPrompt => KodeIcon::Code,
        ExplorerMenuAction::Rename => KodeIcon::Rename,
        ExplorerMenuAction::Trash => KodeIcon::Trash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_menu_maps_every_action_without_generic_file_fallback() {
        for desc in EXPLORER_CONTEXT_MENU {
            let icon = icon_for_action(desc.action);
            assert_ne!(
                icon,
                KodeIcon::File,
                "{:?} must use a dedicated action icon",
                desc.action
            );
        }
        let total: usize = MENU_GROUPS.iter().map(|group| group.len()).sum();
        assert_eq!(total, EXPLORER_CONTEXT_MENU.len());
    }

    #[test]
    fn explorer_menu_anchor_defaults_without_recorded_pointer() {
        let state = crate::workbench_app::shell_state::Wave6ShellState::default();
        assert_eq!(state.explorer_menu_anchor, None);
    }

    #[test]
    fn explorer_rename_uses_inline_tree_input_without_legacy_modal() {
        let src = include_str!("explorer_menu.rs");
        assert!(!src.contains(concat!("fn ", "emit_rename_modal")));
        assert!(!src.contains(concat!("kode/explorer_rename", "/card")));
    }

    #[test]
    fn explorer_context_menu_emits_menu_and_menu_item_semantic_roles() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};
        use kpui::prelude::{Px, SemanticRole, WindowId};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-w96-explorer-menu-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("sample.rs"), "pub fn s() {}\n")
            .unwrap_or_else(|e| panic!("write: {e}"));
        let host = kpui::host::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::default(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
        let id = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .paths
            .borrow_mut()
            .intern("sample.rs");
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenExplorerMenu(id))
            .unwrap_or_else(|e| panic!("open explorer menu: {e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
        assert_explorer_menu_roles(&session, SemanticRole::Menu, SemanticRole::MenuItem);
        drop(session);
        let _ = fs::remove_dir_all(&dir);
    }

    fn assert_explorer_menu_roles(
        session: &crate::fixture::WorkbenchSession<kpui::host::HeadlessHost>,
        menu_role: SemanticRole,
        item_role: SemanticRole,
    ) {
        let overlay = session.scopes.overlay;
        let slots = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
        let menu_key = key("kode/explorer_menu/menu");
        let (card_idx, _) = slots
            .iter()
            .enumerate()
            .find(|(_, slot)| slot.key == menu_key)
            .unwrap_or_else(|| panic!("missing explorer menu card slot"));
        assert_eq!(
            session.runtime.kernel().committed_a11y(overlay, card_idx as u32),
            Some((menu_role, "Explorer Context Menu")),
            "explorer context menu card must expose SemanticRole::Menu"
        );
        let items: Vec<String> = slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.key != menu_key)
            .filter_map(|(idx, _)| match session.runtime.kernel().committed_a11y(overlay, idx as u32) {
                Some((role, name)) if role == item_role => Some(name.to_owned()),
                _ => None,
            })
            .collect();
        assert_eq!(items.len(), EXPLORER_CONTEXT_MENU.len(), "unexpected items: {items:?}");
        for desc in EXPLORER_CONTEXT_MENU {
            let expected = crate::workbench_app::i18n::tr(desc.label);
            assert!(items.iter().any(|name| name == &expected), "missing MenuItem {expected:?}");
        }
    }

    #[test]
    fn explorer_menu_bottom_right_clamps_strictly_above_status_bar() {
        let vp = Size::new(Px(1440.0), Px(930.0));
        let h = explorer_menu_height_px();
        assert!((h - 474.0).abs() < 0.01, "expected 15-item/4-sep height 474px, got {h}");
        let max_bottom = vp.height.0 - tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
        for anchor in [(1430.0, 920.0), (1400.0, 880.0), (10.0, 920.0)] {
            let pt = clamp_explorer_menu_origin(anchor, vp);
            assert!(pt.x.0 >= DEFAULT_POPOVER_MARGIN_PX);
            assert!(pt.x.0 + tokens::MENU_MAX_W.0 <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01);
            assert!(pt.y.0 >= DEFAULT_POPOVER_MARGIN_PX);
            assert!(
                pt.y.0 + h <= max_bottom + 0.01,
                "anchor={anchor:?} overlaps status bar: y={} + h={h} > {max_bottom}",
                pt.y.0
            );
        }
    }
}

#[cfg(test)]
#[path = "explorer_menu/w24_tests.rs"]
mod w24_tests;
