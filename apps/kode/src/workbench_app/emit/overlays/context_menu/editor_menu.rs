// @author kongweiguang

//! Editor right-click context menu emitter with distinct icons and LSP readiness gating.

use kpui::prelude::{NodeKey, SemanticRole, Size, SlotWriter};

use super::super::super::common::{RenderContext, spacer};
use super::{
    AnchorSlot, ContextMenuItem, emit_anchored_popup, emit_menu_items, solve_anchor_point,
    trigger_rect,
};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens;

/// Compact actions exposed by the editor right-click context menu (`MS-08`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum EditorContextAction {
    Dismiss = 0,
    Cut = 1,
    Copy = 2,
    Paste = 3,
    SelectAll = 4,
    GoToDefinition = 5,
    GoToTypeDefinition = 6,
}

impl EditorContextAction {
    /// Decodes a `Route<u64>` payload into an editor context action.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Self {
        match raw {
            1 => Self::Cut,
            2 => Self::Copy,
            3 => Self::Paste,
            4 => Self::SelectAll,
            5 => Self::GoToDefinition,
            6 => Self::GoToTypeDefinition,
            _ => Self::Dismiss,
        }
    }
}

/// Returns whether the active language server can answer navigation requests right now.
fn lsp_ready_for_navigation(context: &RenderContext<'_>) -> bool {
    context.lsp_bridge.is_some_and(|bridge| {
        matches!(
            bridge.status_pill(0, 0).kind,
            kode_lsp::LspPillKind::Ready | kode_lsp::LspPillKind::Issues
        )
    })
}

/// Emits a dimmed, non-interactive menu row when a command is currently unavailable.
fn emit_disabled_menu_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    icon: KodeIcon,
    label: &str,
    shortcut: &str,
) {
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    let a11y_name = if shortcut.is_empty() {
        label.to_owned()
    } else {
        format!("{label} {shortcut}")
    };
    writer.a11y(SemanticRole::MenuItem, &a11y_name);
    writer.icon_source(row.child(1), icon.source(), context.styles.text.dim);
    writer.text_styled(row.child(2), context.styles.text.dim, label);
    if !shortcut.is_empty() {
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), context.styles.text.dim, shortcut);
    }
    writer.end();
}

/// Emits the editor right-click context menu (`Cut`, `Copy`, `Paste`, `Select All`, `Go to Definition`).
pub(crate) fn emit_editor_menu(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some((x, y)) = context.shell.w6.editor_context_menu else {
        return;
    };
    // Anchor the card exactly at the right-click point: `solve_anchor_point` clamps and flips
    // against the viewport so the menu is never shoved back to the top-left Explorer corner.
    let anchor = solve_anchor_point(
        trigger_rect(x, y, 0.0, 0.0),
        Size::new(tokens::MENU_MAX_W, tokens::POPUP_MENU_ANCHOR_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset: anchor,
    };
    let scrim = super::super::super::common::key("kode/editor_menu/scrim");
    let menu = super::super::super::common::key("kode/editor_menu/menu");
    let route = context.routes.editor_context_action;
    let dismiss = route.bind(EditorContextAction::Dismiss as u64);
    let cut_lbl = crate::workbench_app::i18n::tr("editor-menu-cut");
    let copy_lbl = crate::workbench_app::i18n::tr("editor-menu-copy");
    let paste_lbl = crate::workbench_app::i18n::tr("editor-menu-paste");
    let select_all_lbl = crate::workbench_app::i18n::tr("editor-menu-select-all");
    let goto_lbl = crate::workbench_app::i18n::tr("cmd-lsp-goto-definition");
    let goto_type_lbl = crate::workbench_app::i18n::tr("cmd-lsp-goto-type-definition");
    let edit_items = [
        ContextMenuItem::new(
            KodeIcon::Cut,
            &cut_lbl,
            "Ctrl+X",
            route.bind(EditorContextAction::Cut as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::Copy,
            &copy_lbl,
            "Ctrl+C",
            route.bind(EditorContextAction::Copy as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::Paste,
            &paste_lbl,
            "Ctrl+V",
            route.bind(EditorContextAction::Paste as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::SelectAll,
            &select_all_lbl,
            "Ctrl+A",
            route.bind(EditorContextAction::SelectAll as u64),
        ),
    ];
    let goto_ready = lsp_ready_for_navigation(context);
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        emit_menu_items(writer, context, menu, &edit_items);
        writer.begin_container(menu.child(99), context.styles.shell.controls.menu_separator);
        writer.end();
        emit_goto_definition_row(writer, context, menu.child(5), &goto_lbl, goto_ready);
        emit_lsp_nav_row(
            writer,
            context,
            menu.child(6),
            KodeIcon::SymbolType,
            &goto_type_lbl,
            "Ctrl+Shift+B",
            EditorContextAction::GoToTypeDefinition,
            goto_ready,
        );
    });
}

/// Emits the `Go to Definition` row enabled only when the active language server is ready.
fn emit_goto_definition_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    goto_row: NodeKey,
    goto_lbl: &str,
    goto_ready: bool,
) {
    emit_lsp_nav_row(
        writer,
        context,
        goto_row,
        KodeIcon::GoToDef,
        goto_lbl,
        "F12",
        EditorContextAction::GoToDefinition,
        goto_ready,
    );
}

/// Emits one LSP navigation menu row enabled only when the active language server is ready.
#[allow(clippy::too_many_arguments, reason = "Independent menu row identity and label")]
fn emit_lsp_nav_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    icon: KodeIcon,
    label: &str,
    shortcut: &str,
    variant: EditorContextAction,
    ready: bool,
) {
    if !ready {
        emit_disabled_menu_item(writer, context, row, icon, label, shortcut);
        return;
    }
    let action = context.routes.editor_context_action.bind(variant as u64);
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, &format!("{label} {shortcut}"));
    writer.icon_source(row.child(1), icon.source(), context.styles.text.muted);
    writer.text_styled(row.child(2), context.styles.text.body, label);
    spacer(writer, context, row.child(3));
    writer.text_styled(row.child(4), context.styles.text.dim, shortcut);
    writer.end();
}
