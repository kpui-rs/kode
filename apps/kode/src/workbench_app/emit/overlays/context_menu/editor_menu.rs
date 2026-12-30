// @author kongweiguang

//! Editor right-click context menu emitter with distinct icons and LSP readiness gating.

use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
use kpui::prelude::{NodeKey, Point, Px, SemanticRole, Size, SlotWriter};

use super::super::super::common::{RenderContext, spacer};
use super::{
    AnchorSlot, ContextMenuItem, clamp_menu_placement, emit_anchored_popup, emit_menu_items,
    estimate_menu_height, status_bar_safe_viewport, trigger_rect,
};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens;

/// Compact actions exposed by the editor right-click context menu (`MS-08`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorContextAction {
    Dismiss,
    Cut,
    Copy,
    Paste,
    SelectAll,
    GoToDefinition,
    GoToTypeDefinition,
    FormatDocument,
    ShowFileHistory,
    CompareWithBranch,
    CompareBranchDismiss,
    CompareBranchSelect(usize),
    PluginItem(usize),
}

const COMPARE_BRANCH_SELECT_BASE: u64 = 10_000;

impl EditorContextAction {
    /// Encodes an editor context action into a `Route<u64>` payload.
    #[must_use]
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::Dismiss => 0,
            Self::Cut => 1,
            Self::Copy => 2,
            Self::Paste => 3,
            Self::SelectAll => 4,
            Self::GoToDefinition => 5,
            Self::GoToTypeDefinition => 6,
            Self::FormatDocument => 7,
            Self::ShowFileHistory => 8,
            Self::CompareWithBranch => 9,
            Self::CompareBranchDismiss => 10,
            Self::CompareBranchSelect(idx) => COMPARE_BRANCH_SELECT_BASE + idx as u64,
            Self::PluginItem(idx) => 100 + idx as u64,
        }
    }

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
            7 => Self::FormatDocument,
            8 => Self::ShowFileHistory,
            9 => Self::CompareWithBranch,
            10 => Self::CompareBranchDismiss,
            n if n >= COMPARE_BRANCH_SELECT_BASE => {
                Self::CompareBranchSelect((n - COMPARE_BRANCH_SELECT_BASE) as usize)
            }
            n if n >= 100 => Self::PluginItem((n - 100) as usize),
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

/// Fixed built-in row count (4 edit rows + 5 LSP/Git rows) before optional plugin entries.
pub(super) const EDITOR_BASE_ITEM_COUNT: usize = 9;

/// Collects active plugin-contributed entries targeting the editor context menu.
fn collect_plugin_editor_items<'a>(
    context: &'a RenderContext<'_>,
) -> Vec<(usize, &'a kode_core::plugins::ActivePluginContextMenuItem)> {
    let Some(snap) = context.plugin_snapshot else {
        return Vec::new();
    };
    snap.contributions
        .context_menu_items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.menu == kode_core::plugins::ContextMenuTarget::Editor)
        .collect()
}

/// Emits the editor right-click context menu (`Cut`, `Copy`, `Paste`, `Select All`, `Go to Definition`).
pub(crate) fn emit_editor_menu(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some((x, y)) = context.shell.w6.editor_context_menu else {
        return;
    };
    let plugin_items = collect_plugin_editor_items(context);
    let separator_count = 1 + usize::from(!plugin_items.is_empty());
    let menu_height = estimate_menu_height(
        EDITOR_BASE_ITEM_COUNT + plugin_items.len(),
        separator_count,
    );
    // Anchor the card at the right-click point using the exact rendered menu height and a
    // status-bar-safe viewport so bottom-edge clamping never covers the status bar or clips rows.
    let anchor = clamp_menu_placement(
        trigger_rect(x, y, 0.0, 0.0),
        Size::new(tokens::MENU_MAX_W, Px(menu_height)),
        status_bar_safe_viewport(context.viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|placement| placement.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)));
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset: anchor,
    };
    let scrim = NodeKey::from_str("kode/editor_menu/scrim");
    let menu = NodeKey::from_str("kode/editor_menu/menu");
    let route = context.routes.editor_context_action;
    let dismiss = route.bind(EditorContextAction::Dismiss.encode());
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        writer.a11y(SemanticRole::Menu, "Editor Context Menu");
        emit_edit_rows(writer, context, menu, route);
        emit_lsp_and_git_rows(writer, context, menu);
        emit_plugin_editor_items(writer, context, menu, &plugin_items);
    });
}

/// Emits standard clipboard and selection edit items at the top of the editor menu.
fn emit_edit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    route: kpui::prelude::Route<u64>,
) {
    let cut_lbl = crate::workbench_app::i18n::tr("editor-menu-cut");
    let copy_lbl = crate::workbench_app::i18n::tr("editor-menu-copy");
    let paste_lbl = crate::workbench_app::i18n::tr("editor-menu-paste");
    let select_all_lbl = crate::workbench_app::i18n::tr("editor-menu-select-all");
    let edit_items = [
        ContextMenuItem::new(KodeIcon::Cut, &cut_lbl, "Ctrl+X", route.bind(EditorContextAction::Cut.encode())),
        ContextMenuItem::new(KodeIcon::Copy, &copy_lbl, "Ctrl+C", route.bind(EditorContextAction::Copy.encode())),
        ContextMenuItem::new(KodeIcon::Paste, &paste_lbl, "Ctrl+V", route.bind(EditorContextAction::Paste.encode())),
        ContextMenuItem::new(KodeIcon::SelectAll, &select_all_lbl, "Ctrl+A", route.bind(EditorContextAction::SelectAll.encode())),
    ];
    emit_menu_items(writer, context, menu, &edit_items);
}

/// Emits LSP navigation, formatting, and Git file history rows beneath the edit group.
fn emit_lsp_and_git_rows(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let goto_ready = lsp_ready_for_navigation(context);
    // `OverlayView` omits `has_active_document` and only populates `tabs` for tab popups,
    // while always carrying `editor_total_lines` for the active document (matching `gutter_menu`).
    let has_doc = context.view.has_active_document
        || context.view.editor_total_lines > 0
        || context.view.tabs.iter().any(|t| t.active);
    let goto_lbl = crate::workbench_app::i18n::tr("cmd-lsp-goto-definition");
    let goto_type_lbl = crate::workbench_app::i18n::tr("cmd-lsp-goto-type-definition");
    let format_lbl = crate::workbench_app::i18n::tr("km-act-format-document");
    let file_history_lbl = crate::workbench_app::i18n::tr("git-show-file-history");
    let compare_branch_lbl = crate::workbench_app::i18n::tr("git-compare-with-branch");
    writer.begin_container(menu.child(99), context.styles.shell.controls.menu_separator);
    writer.end();
    emit_goto_definition_row(writer, context, menu.child(5), &goto_lbl, has_doc);
    emit_lsp_nav_row(
        writer, context, menu.child(6), KodeIcon::SymbolType, &goto_type_lbl,
        "Ctrl+Shift+B", EditorContextAction::GoToTypeDefinition, goto_ready,
    );
    emit_lsp_nav_row(
        writer, context, menu.child(7), KodeIcon::Refresh, &format_lbl,
        "Shift+Alt+F", EditorContextAction::FormatDocument, has_doc,
    );
    emit_lsp_nav_row(
        writer, context, menu.child(8), KodeIcon::GitLog, &file_history_lbl,
        "", EditorContextAction::ShowFileHistory, has_doc,
    );
    emit_lsp_nav_row(
        writer, context, menu.child(9), KodeIcon::DiffSideBySide, &compare_branch_lbl,
        "", EditorContextAction::CompareWithBranch, has_doc,
    );
}

/// Appends active plugin-contributed editor context menu items after a separator.
fn emit_plugin_editor_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    items: &[(usize, &kode_core::plugins::ActivePluginContextMenuItem)],
) {
    if items.is_empty() {
        return;
    }
    writer.begin_container(menu.child(199), context.styles.shell.controls.menu_separator);
    writer.end();
    for &(idx, item) in items {
        let row = menu.child(200 + idx as u64);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(
            context
                .routes
                .editor_context_action
                .bind(EditorContextAction::PluginItem(idx).encode()),
        );
        writer.a11y(SemanticRole::MenuItem, &item.title);
        writer.icon_source(row.child(1), KodeIcon::Plugins.source(), context.styles.text.muted);
        writer.text_styled(row.child(2), context.styles.text.body, &item.title);
        writer.end();
    }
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
    let action = context.routes.editor_context_action.bind(variant.encode());
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(
        SemanticRole::MenuItem,
        &if shortcut.is_empty() {
            label.to_owned()
        } else {
            format!("{label} {shortcut}")
        },
    );
    writer.icon_source(row.child(1), icon.source(), context.styles.text.muted);
    writer.text_styled(row.child(2), context.styles.text.body, label);
    if !shortcut.is_empty() {
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), context.styles.text.dim, shortcut);
    }
    writer.end();
}
