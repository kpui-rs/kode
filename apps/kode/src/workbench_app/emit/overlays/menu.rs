// @author kongweiguang

//! Actionable stripe overflow, topbar (`☰`/project/branch), and Explorer `⋮` popups.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, key, panel_action, text_button};
use super::super::stripes::zone_raw;
use super::context_menu::{
    ContextMenuItem, emit_anchored_popup, emit_menu_items, popup_anchor_slot, stripe_anchor_slot,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, WindowAction, pack_panel_area};
use crate::workbench_app::shell_state::{DockArea, PanelId, PopupKind};
use crate::workbench_app::theme::UiTheme;

/// Emits either the active stripe overflow menu or the active topbar/Explorer popup.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    super::super::topbar_menu::emit_dropdown(writer, context);
    if let Some(zone) = context.shell.overflow_zone {
        emit_stripe_overflow(writer, context, zone);
        return;
    }
    if let Some(popup) = context.shell.open_popup {
        if popup == PopupKind::Menu && context.shell.menu_bar.expanded {
            return;
        }
        emit_popup(writer, context, popup);
        return;
    }
    emit_explorer_new_popup(writer, context);
}

/// Emits the compact `Alt+Insert` Explorer `New` popup anchored near the selected tree row.
fn emit_explorer_new_popup(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    use crate::workbench_app::emit::project::explorer::new_popup::{
        NewPopupItem, snapshot_new_popup,
    };
    use crate::workbench_app::messages::explorer_drag::{
        encode_new_popup_dismiss, encode_new_popup_select,
    };
    use kpui::prelude::{Point, Px, Rect, Size};
    if !context.shell.is_active(PanelId::Project) {
        return;
    }
    let Some(popup) = snapshot_new_popup() else {
        return;
    };
    let anchor = Rect {
        origin: Point::new(Px(popup.anchor_x_px), Px(popup.anchor_y_px)),
        size: Size::new(Px(120.0), Px(0.0)),
    };
    let offset = clamp_explorer_new_popup_origin(
        anchor,
        NewPopupItem::ALL.len(),
        context.viewport,
    );
    let scrim = key("kode/explorer_new/scrim");
    let menu = key("kode/explorer_new/menu");
    let slot = super::context_menu::AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset,
    };
    let dismiss = context.routes.explorer_drag.bind(encode_new_popup_dismiss());
    let title = tr("explorer-new-popup-title");
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        writer.a11y(SemanticRole::Menu, &title);
        popup_header(writer, context, menu.child(1), &title);
        let dark = context.shell.theme == UiTheme::Dark;
        for (idx, item) in NewPopupItem::ALL.into_iter().enumerate() {
            let selected = idx == popup.selected_index;
            let row = menu.child(10 + idx as u64);
            let row_style = if selected {
                context.styles.shell.dock.explorer_row_selected
            } else {
                context.styles.shell.controls.menu_item
            };
            let fg_style = if selected && dark {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            let icon_style = if selected && dark {
                context.styles.text.white
            } else {
                context.styles.text.muted
            };
            let label = item.label();
            writer.begin_container(row, row_style);
            writer.a11y(SemanticRole::MenuItem, &label);
            writer.on_click(context.routes.explorer_drag.bind(encode_new_popup_select(idx as u64)));
            writer.icon_source(row.child(1), item.icon().source(), icon_style);
            writer.text_styled(row.child(2), fg_style, &label);
            writer.end();
        }
    });
}

/// Emits the current zone's complete panel list, including hidden and overflowed tools.
fn emit_stripe_overflow(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    zone: crate::workbench_app::shell_state::StripeZone,
) {
    let scrim = key("kode/overflow/scrim");
    let menu = key("kode/overflow/menu");
    let slot = stripe_anchor_slot(context, zone);
    let dismiss = context.routes.toggle_overflow.bind(zone_raw(zone));
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        for panel in PanelId::ALL
            .into_iter()
            .filter(|panel| context.shell.placement(*panel).zone == zone)
        {
            emit_panel_row(writer, context, menu, panel);
        }
    });
}

/// Emits one tool row and its explicit presentation-only actions.
fn emit_panel_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    panel: PanelId,
) {
    let node = parent.child(panel.raw());
    let hidden = context.shell.placement(panel).hidden;
    writer.begin_container(node, context.styles.shell.dock.tree_row);
    writer.on_click(panel_action(context, panel));
    let panel_label = panel.label();
    writer.a11y(SemanticRole::MenuItem, &panel_label);
    writer.icon_source(
        node.child(1),
        panel.icon_source(),
        context.styles.text.muted,
    );
    writer.text_styled(node.child(2), context.styles.text.body, &panel_label);
    writer.container(
        node.child(3),
        context.styles.shell.frame.topbar_group,
        |writer| {
            for area in DockArea::ALL {
                let label = tr(match area {
                    DockArea::Left => "common-area-left",
                    DockArea::Right => "common-area-right",
                    DockArea::Bottom => "common-area-bottom",
                });
                text_button(
                    writer,
                    node.child(10 + area.raw()),
                    context.styles.shell.controls.button,
                    &label,
                    context.styles.text.muted,
                    context.routes.move_panel.bind(pack_panel_area(panel, area)),
                );
            }
            let (label_key, action) = if hidden {
                (
                    "common-restore",
                    context.routes.restore_panel.bind(panel.raw()),
                )
            } else {
                ("common-hide", context.routes.hide_panel.bind(panel.raw()))
            };
            let label = tr(label_key);
            text_button(
                writer,
                node.child(20),
                context.styles.shell.controls.button,
                &label,
                context.styles.text.muted,
                action,
            );
        },
    );
    writer.end();
}

/// Emits one anchored popup card with transparent click-outside dismissal.
#[cold]
#[inline(never)]
fn emit_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, popup: PopupKind) {
    let scrim = key("kode/popup/scrim");
    let menu = key("kode/popup/menu");
    let slot = popup_anchor_slot(context, popup);
    let dismiss = command_action(context, Command::CloseOverlays);
    emit_anchored_popup(
        writer,
        context,
        scrim,
        menu,
        slot,
        dismiss,
        |writer| match popup {
            PopupKind::Menu => emit_hamburger_menu(writer, context, menu),
            PopupKind::Project => emit_project_switcher(writer, context, menu),
            PopupKind::Branch => super::branch::emit(writer, context, menu),
            PopupKind::ExplorerMore => emit_explorer_popup(writer, context, menu),
            PopupKind::TabOverflow => emit_tab_overflow_popup(writer, context, menu),
        },
    );
}

/// Emits the topbar `☰` menu with real file, theme, panel, and negotiated exit actions.
fn emit_hamburger_menu(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let (next_theme, theme_key) = match context.shell.theme {
        UiTheme::Dark => (UiTheme::Light, "cmd-theme-switch-light"),
        UiTheme::Light => (UiTheme::Dark, "cmd-theme-switch-dark"),
    };
    let (new_file, save, settings, theme_label, left_dock, bottom_dock, quit) = (
        tr("cmd-file-new"),
        tr("cmd-file-save"),
        tr("cmd-view-settings"),
        tr(theme_key),
        tr("cmd-view-toggle-left-dock"),
        tr("cmd-view-toggle-bottom-dock"),
        tr("cmd-app-quit"),
    );
    let items = [
        ContextMenuItem::new(
            KodeIcon::NewFile,
            &new_file,
            "Ctrl+N",
            command_action(context, Command::NewFile),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &save,
            "Ctrl+S",
            command_action(context, Command::SaveActive),
        ),
        ContextMenuItem::new(
            KodeIcon::Settings,
            &settings,
            "Ctrl+Alt+S",
            command_action(context, Command::ToggleSettings),
        ),
        ContextMenuItem::new(
            KodeIcon::Palette,
            &theme_label,
            "",
            context.routes.set_theme.bind(next_theme.raw()),
        ),
        ContextMenuItem::new(
            KodeIcon::Folder,
            &left_dock,
            "Alt+1",
            command_action(context, Command::ToggleLeftDock),
        ),
        ContextMenuItem::from_source(
            KodeIcon::Terminal.source(),
            &bottom_dock,
            "Alt+F12",
            command_action(context, Command::ToggleBottomDock),
        ),
        ContextMenuItem::new(
            KodeIcon::Close,
            &quit,
            "",
            context.routes.window_action.bind(WindowAction::Close.raw()),
        ),
    ];
    emit_menu_items(writer, context, menu, &items);
}

/// Emits the topbar project switcher popup backed by recent workspaces and real host actions.
fn emit_project_switcher(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let routes = super::project_switcher::ProjectSwitcherRoutes {
        select_recent: context.routes.open_recent_project,
        new_project: command_action(context, Command::OpenFolderDialog),
        open_folder: command_action(context, Command::OpenFolderDialog),
        clone_repo: command_action(context, Command::NewTerminal),
    };
    super::project_switcher::emit_contents(
        writer,
        context,
        menu,
        context.recent_workspaces,
        context.workspace_root,
        routes,
    );
}

/// Emits the Explorer header `⋮` popup with filter, create, sort, dotfiles, ignored-file, and refresh.
fn emit_explorer_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
    use crate::workbench_app::messages::explorer_drag::{
        encode_filter_toggle, encode_toggle_auto_reveal, encode_toggle_dotfiles,
        encode_toggle_sort_mode,
    };
    let view_options = context.shell.w6.explorer_view_options;
    let filter_label = tr("explorer-menu-filter-files");
    let new_file_label = tr("explorer-menu-new-file");
    let new_folder_label = tr("explorer-menu-new-folder");
    let sort_label = tr(match view_options.sort_mode {
        ExplorerSortMode::Name => "explorer-menu-sort-type",
        ExplorerSortMode::Type => "explorer-menu-sort-name",
    });
    let dotfiles_label = tr(if view_options.show_dotfiles {
        "explorer-menu-hide-dotfiles"
    } else {
        "explorer-menu-show-dotfiles"
    });
    let auto_reveal = context.shell.settings.explorer_auto_reveal;
    let auto_reveal_label = tr("explorer-menu-always-select-opened");
    let ignored_label = tr(if context.shell.show_ignored_files {
        "explorer-menu-hide-ignored"
    } else {
        "explorer-menu-show-ignored"
    });
    let refresh_label = tr("common-refresh");
    let items = [
        ContextMenuItem::new(
            KodeIcon::Search,
            &filter_label,
            "Ctrl+Shift+E",
            context.routes.explorer_drag.bind(encode_filter_toggle()),
        ),
        ContextMenuItem::new(
            KodeIcon::NewFile,
            &new_file_label,
            "Ctrl+N",
            command_action(context, Command::NewFile),
        ),
        ContextMenuItem::new(
            KodeIcon::NewFolder,
            &new_folder_label,
            "",
            command_action(context, Command::NewFolder),
        ),
        ContextMenuItem::new(
            KodeIcon::ListFlat,
            &sort_label,
            "",
            context.routes.explorer_drag.bind(encode_toggle_sort_mode()),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &dotfiles_label,
            "",
            context.routes.explorer_drag.bind(encode_toggle_dotfiles()),
        ),
        ContextMenuItem::new(
            if auto_reveal { KodeIcon::Check } else { KodeIcon::Locate },
            &auto_reveal_label,
            "",
            context.routes.explorer_drag.bind(encode_toggle_auto_reveal()),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &ignored_label,
            "",
            command_action(context, Command::ToggleIgnoredFiles),
        ),
        ContextMenuItem::new(
            KodeIcon::Refresh,
            &refresh_label,
            "",
            command_action(context, Command::RefreshExplorer),
        ),
    ];
    emit_menu_items(writer, context, menu, &items);
}

/// Computes how many tab-overflow rows fit vertically inside the live viewport.
pub(crate) fn tab_overflow_max_rows(viewport_height: f32) -> usize {
    let raw = ((viewport_height - 24.0 - 12.0 - 32.0 - 32.0) / 30.0).floor();
    if !raw.is_finite() || raw < 1.0 {
        1
    } else {
        raw as usize
    }
}

/// Emits one viewport-bounded page of hidden tabs with `Prev` / `Next` controls when needed.
fn emit_tab_overflow_popup(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let overflow_title = tr("editor-tab-overflow");
    popup_header(writer, context, menu.child(1), &overflow_title);
    let hidden = super::super::editor::hidden_tabs(context);
    let max_rows = tab_overflow_max_rows(context.viewport.height.0);
    let total_pages = hidden.len().div_ceil(max_rows).max(1);
    let page = context
        .shell
        .tab_overflow_page
        .min(total_pages.saturating_sub(1));
    let start = page.saturating_mul(max_rows);
    for (slot, tab) in hidden.iter().skip(start).take(max_rows).enumerate() {
        let shown = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
        let label = if tab.dirty {
            format!("• {shown}")
        } else {
            shown
        };
        let row = menu.child(10 + slot as u64);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
        writer.a11y(SemanticRole::MenuItem, &label);
        let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
            context.shell.settings.v5.icon_theme.as_str(),
            context.styles,
            &tab.label,
            crate::icons::file_icons::EntryKind::File,
        );
        writer.icon_source(row.child(1), icon_src, icon_style);
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        writer.end();
    }
    if hidden.len() > max_rows {
        let pager = menu.child(2);
        writer.container(pager, context.styles.shell.dock.header, |writer| {
            let prev_cmd = if page > 0 {
                Command::TabOverflowPrev
            } else {
                Command::Noop
            };
            let prev_style = if page > 0 {
                context.styles.text.body
            } else {
                context.styles.text.dim
            };
            let prev_label = tr("common-prev-page");
            text_button(
                writer,
                pager.child(1),
                context.styles.shell.controls.button,
                &prev_label,
                prev_style,
                command_action(context, prev_cmd),
            );
            let indicator = format!("{}/{}", page + 1, total_pages);
            writer.text_styled(pager.child(2), context.styles.text.dim, &indicator);
            let next_cmd = if page + 1 < total_pages {
                Command::TabOverflowNext
            } else {
                Command::Noop
            };
            let next_style = if page + 1 < total_pages {
                context.styles.text.body
            } else {
                context.styles.text.dim
            };
            let next_label = tr("common-next-page");
            text_button(
                writer,
                pager.child(3),
                context.styles.shell.controls.button,
                &next_label,
                next_style,
                command_action(context, next_cmd),
            );
        });
    }
}

/// Emits one muted section header inside a popup menu.
fn popup_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, label: &str) {
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, label);
    });
}

/// Clamps the Explorer `New` popup origin inside the status-bar-safe viewport.
fn clamp_explorer_new_popup_origin(
    anchor: kpui::prelude::Rect<kpui::prelude::Px>,
    item_count: usize,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
) -> kpui::prelude::Point<kpui::prelude::Px> {
    use kpui::prelude::{Point, Px, Size};
    let h = super::context_menu::estimate_menu_height(1 + item_count, 0);
    super::context_menu::clamp_menu_placement(
        anchor,
        Size::new(Px(190.0), Px(h)),
        super::context_menu::status_bar_safe_viewport(viewport),
        Px(kpui::kit::DEFAULT_POPOVER_MARGIN_PX),
    )
    .map_or_else(|| Point::new(Px(0.0), Px(0.0)), |p| p.origin())
}

#[cfg(test)]
mod tests {
    #[test]
    fn hamburger_menu_source_uses_idea_shortcut_hints() {
        let src = include_str!("menu.rs");
        assert!(src.contains("\"Ctrl+Alt+S\"") && src.contains("\"Alt+1\"") && src.contains("\"Alt+F12\""));
        assert!(!src.contains("\"Ctrl+,\"") && !src.contains("\"Ctrl+B\"") && !src.contains("\"Ctrl+J\""));
    }

    #[test]
    fn explorer_new_popup_clamps_strictly_above_status_bar() {
        use kpui::prelude::{Point, Px, Rect, Size};
        let (vp, h) = (Size::new(Px(800.0), Px(600.0)), super::super::context_menu::estimate_menu_height(4, 0));
        let max_b = vp.height.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
        let pt = super::clamp_explorer_new_popup_origin(Rect { origin: Point::new(Px(790.0), Px(595.0)), size: Size::new(Px(120.0), Px(0.0)) }, 3, vp);
        assert!(pt.x.0 + 190.0 <= vp.width.0 - kpui::kit::DEFAULT_POPOVER_MARGIN_PX + 0.01);
        assert!(pt.y.0 + h <= max_b + 0.01, "y={} + h={h} > {max_b}", pt.y.0);
    }
}
