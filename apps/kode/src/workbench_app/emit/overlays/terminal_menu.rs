// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal grouped context menu (`Copy`, `Paste`, `Find`, splits, session actions) and modals.

use crate::icons::KodeIcon;
use kode_core::i18n::{ArgValue, LocaleId};
use kpui::kit::{Anchored, DEFAULT_POPOVER_MARGIN_PX};
use kpui::kernel::SlotWriter;
use kpui::prelude::{Point, Px, Rect, SemanticRole, Size};

use super::context_menu::{clamp_menu_placement, estimate_menu_height, status_bar_safe_viewport};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::emit::RenderContext;
use crate::workbench_app::emit::common::{command_action, key, spacer, text_button};
use crate::workbench_app::i18n::{app_locale, tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{
    RAW_ACTION_BASE, RAW_CLOSE_MENU, RAW_CONFIRM_CLOSE_CANCEL, RAW_CONFIRM_CLOSE_OK,
    RAW_CONFIRM_PASTE_CANCEL, RAW_CONFIRM_PASTE_OK, RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS,
};
use crate::workbench_app::shell_state::{DockArea, PanelId, STATUSBAR_HEIGHT_PX, split_bottom_height};
use crate::workbench_app::terminal::dialogs::{PendingCloseConfirm, PendingMultilinePaste};

/// Fixed menu card width used for viewport collision clamping and flip placement.
const TERMINAL_MENU_WIDTH_PX: f32 = 228.0;

/// Exact rendered height of the grouped terminal context menu.
fn terminal_menu_height_px() -> f32 {
    let seps = TerminalContextAction::ALL
        .iter()
        .filter(|(a, _)| a.starts_section())
        .count();
    estimate_menu_height(TerminalContextAction::ALL.len(), seps)
}

/// Clamps the terminal context menu origin inside the status-bar-safe viewport.
fn clamp_terminal_menu_origin(trigger: Rect<Px>, viewport: Size<Px>) -> Point<Px> {
    clamp_menu_placement(
        trigger,
        Size::new(Px(TERMINAL_MENU_WIDTH_PX), Px(terminal_menu_height_px())),
        status_bar_safe_viewport(viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|placement| placement.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)))
}

/// Grouped context menu action contract for integrated terminal panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalContextAction {
    Copy,
    Paste,
    Find,
    SplitRight,
    SplitDown,
    RenameSession,
    ClearBuffer,
    Restart,
    CloseSession,
}

impl TerminalContextAction {
    /// Complete ordered 9-item grouped menu paired with Fluent `.ftl` keys.
    ///
    /// Order stays aligned with `terminal_g1` index dispatch. Destructive `Close Session` sits
    /// alone below a divider so it is never adjacent to edit or split actions.
    pub(crate) const ALL: &'static [(Self, &'static str)] = &[
        (Self::Copy, "terminal-menu-copy"),
        (Self::Paste, "terminal-menu-paste"),
        (Self::Find, "terminal-menu-find-ellipsis"),
        (Self::SplitRight, "terminal-split-right"),
        (Self::SplitDown, "terminal-split-down"),
        (Self::RenameSession, "terminal-menu-rename-session"),
        (Self::ClearBuffer, "terminal-menu-clear-buffer"),
        (Self::Restart, "terminal-menu-restart"),
        (Self::CloseSession, "terminal-menu-close-session"),
    ];

    /// Returns a distinct semantic icon for every terminal context menu item.
    pub(crate) const fn icon(self) -> KodeIcon {
        match self {
            Self::Copy => KodeIcon::Copy,
            Self::Paste => KodeIcon::Paste,
            Self::Find => KodeIcon::Search,
            Self::SplitRight => KodeIcon::DiffSideBySide,
            Self::SplitDown => KodeIcon::DiffTopBottom,
            Self::RenameSession => KodeIcon::Rename,
            Self::ClearBuffer => KodeIcon::Trash,
            Self::Restart => KodeIcon::Refresh,
            Self::CloseSession => KodeIcon::Close,
        }
    }

    /// Returns the canonical shortcut hint displayed in the menu's right-aligned column.
    pub(crate) const fn shortcut(self) -> &'static str {
        match self {
            Self::Copy => "Ctrl+Shift+C",
            Self::Paste => "Ctrl+Shift+V",
            Self::Find => "Ctrl+F",
            _ => "",
        }
    }

    /// Returns `true` for destructive actions rendered with the error ink.
    pub(crate) const fn is_dangerous(self) -> bool {
        matches!(self, Self::CloseSession)
    }

    /// Returns whether a divider precedes this action to separate logical menu groups.
    pub(crate) const fn starts_section(self) -> bool {
        matches!(
            self,
            Self::Find | Self::SplitRight | Self::RenameSession | Self::CloseSession
        )
    }

    /// Returns whether this action is currently enabled for the terminal screen state.
    pub(crate) const fn is_enabled(self, has_selection: bool) -> bool {
        match self {
            Self::Copy => has_selection,
            _ => true,
        }
    }

    /// Resolves the localized label for this menu entry.
    pub(crate) fn label(self, label_key: &str) -> String {
        match self {
            Self::Find => tr_or(label_key, "Find\u{2026}", "\u{67e5}\u{627e}\u{2026}"),
            Self::RenameSession => tr_or(
                label_key,
                "Rename Session\u{2026}",
                "\u{91cd}\u{547d}\u{540d}\u{4f1a}\u{8bdd}\u{2026}",
            ),
            Self::ClearBuffer => tr_or(
                label_key,
                "Clear Buffer",
                "\u{6e05}\u{7a7a}\u{7f13}\u{51b2}\u{533a}",
            ),
            Self::CloseSession => tr_or(
                label_key,
                "Close Session",
                "\u{5173}\u{95ed}\u{4f1a}\u{8bdd}",
            ),
            _ => tr(label_key),
        }
    }
}

/// Emits the terminal context menu and any active terminal close or multiline-paste modals.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.view.terminal.menu_open {
        emit_context_menu(writer, context);
    }
    if let Some(pending) = context.view.terminal.pending_close.as_ref() {
        emit_close_confirm_modal(writer, context, pending);
    }
    if let Some(pending) = context.view.terminal.pending_paste.as_ref() {
        emit_paste_confirm_modal(writer, context, pending);
    }
}

/// Computes the clamped logical viewport anchor for the terminal context menu.
fn resolve_menu_anchor(context: &RenderContext<'_>) -> Point<Px> {
    let trigger = if let Some((x, y)) = context.view.terminal.menu_anchor {
        Rect {
            origin: Point::new(Px(x), Px(y)),
            size: Size::new(Px(0.0), Px(0.0)),
        }
    } else {
        let area = context.shell.placement(PanelId::Terminal).zone.dock_area();
        let vw = context.viewport.width.0;
        let vh = context.viewport.height.0;
        let header_y = match area {
            DockArea::Bottom => {
                let bottom_h = context
                    .view
                    .pane_heights
                    .terminal_px
                    .filter(|h| h.is_finite() && *h > 0.0)
                    .map_or_else(
                        || split_bottom_height(vh, context.diff_toolbar),
                        |body_h| body_h + 31.0,
                    );
                (vh - STATUSBAR_HEIGHT_PX - bottom_h).max(tokens::TOP_BAR)
            }
            DockArea::Left | DockArea::Right => tokens::TOP_BAR + tokens::PANEL_GAP,
        };
        let x = (vw - tokens::STRIPE_W - tokens::PANEL_GAP - 56.0).max(tokens::STRIPE_W);
        Rect {
            origin: Point::new(Px(x), Px(header_y)),
            size: Size::new(Px(26.0), Px(30.0)),
        }
    };
    clamp_terminal_menu_origin(trigger, context.viewport)
}

/// Emits the grouped right-click context menu card with icons, dividers, and right-aligned keys.
fn emit_context_menu(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let scrim = key("kode/overlay/terminal_menu_scrim");
    let root = key("kode/overlay/terminal_menu");
    let origin = resolve_menu_anchor(context);
    let has_selection = context.view.terminal.has_selection;
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CLOSE_MENU));
    writer.container(root, context.styles.shell.controls.menu, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        Anchored::apply_offset(writer, origin.x.0, origin.y.0);
        writer.a11y(SemanticRole::Menu, &tr("terminal-more-options"));
        for (idx, (action, label_key)) in TerminalContextAction::ALL.iter().enumerate() {
            if action.starts_section() {
                let divider = root.child(50 + idx as u64);
                writer.begin_container(divider, context.styles.shell.controls.menu_separator);
                writer.end();
            }
            let label = action.label(label_key);
            let enabled = action.is_enabled(has_selection);
            let is_dangerous = action.is_dangerous();
            let row = root.child(100 + idx as u64);
            writer.begin_container(row, context.styles.shell.controls.menu_item);
            let shortcut = action.shortcut();
            let a11y_label = if shortcut.is_empty() {
                label.clone()
            } else {
                format!("{label} {shortcut}")
            };
            writer.a11y(SemanticRole::MenuItem, &a11y_label);
            if enabled {
                writer.on_click(
                    context
                        .routes
                        .terminal_g1
                        .bind(RAW_ACTION_BASE + idx as u64),
                );
            } else {
                writer.set_disabled(true);
            }
            let (icon_ink, label_ink, shortcut_ink) = if !enabled {
                (
                    context.styles.text.dim,
                    context.styles.text.dim,
                    context.styles.text.dim,
                )
            } else if is_dangerous {
                (
                    context.styles.text.error,
                    context.styles.text.error,
                    context.styles.text.dim,
                )
            } else {
                (
                    context.styles.text.muted,
                    context.styles.text.body,
                    context.styles.text.dim,
                )
            };
            writer.icon_source(row.child(1), action.icon().source(), icon_ink);
            writer.text_styled(row.child(2), label_ink, &label);
            if !shortcut.is_empty() {
                spacer(writer, context, row.child(3));
                writer.text_styled(row.child(4), shortcut_ink, shortcut);
            }
            writer.end();
        }
    });
    writer.end();
}

/// Emits the per-tab running-process close confirmation modal.
fn emit_close_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &PendingCloseConfirm,
) {
    let scrim = key("kode/overlay/terminal_close_confirm_scrim");
    let dialog = key("kode/overlay/terminal_close_confirm");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_CANCEL));
    writer.container(dialog, context.styles.shell.controls.dialog, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        let title = tr_or(
            "terminal-close-confirm-title",
            "Close Terminal Session?",
            "关闭终端会话？",
        );
        let body = if pending.has_foreground_child {
            tr_args(
                "terminal-close-confirm-running",
                &[("label", ArgValue::Str(&pending.label))],
            )
        } else {
            tr_args(
                "terminal-close-confirm-always",
                &[("label", ArgValue::Str(&pending.label))],
            )
        };
        writer.text_styled(dialog.child(1), context.styles.text.title, &title);
        writer.text_styled(dialog.child(2), context.styles.text.muted, &body);
        writer.container(
            dialog.child(3),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let close_lbl = tr_or("terminal-close-confirm-ok", "Close", "关闭");
                text_button(
                    writer,
                    dialog.child(10),
                    context.styles.shell.controls.button_for(&close_lbl, false),
                    &close_lbl,
                    context.styles.text.error,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_OK),
                );
                let cancel_lbl = tr_or("common-cancel", "Cancel", "取消");
                text_button(
                    writer,
                    dialog.child(11),
                    context.styles.shell.controls.button_for(&cancel_lbl, true),
                    &cancel_lbl,
                    context.styles.text.white,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_CANCEL),
                );
            },
        );
    });
    writer.end();
}

/// Emits the compact multiline-paste safety confirmation modal with preview and mute toggle.
fn emit_paste_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &PendingMultilinePaste,
) {
    let scrim = key("kode/overlay/terminal_paste_confirm_scrim");
    let dialog = key("kode/overlay/terminal_paste_confirm");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_CANCEL));
    writer.container(dialog, context.styles.shell.controls.dialog, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        let title = tr_args(
            "terminal-paste-confirm-title",
            &[("count", ArgValue::Int(pending.line_count as i64))],
        );
        let note = tr_or(
            "terminal-paste-confirm-detail",
            "Bracketed paste is inactive; newlines may execute immediately.",
            "当前未启用括号粘贴，换行符可能会立即执行命令。",
        );
        writer.text_styled(dialog.child(1), context.styles.text.title, &title);
        writer.text_styled(dialog.child(2), context.styles.text.muted, &note);
        writer.container(
            dialog.child(3),
            context.styles.shell.editor.lines_col,
            |writer| {
                for (idx, line) in pending.preview_lines.iter().enumerate() {
                    writer.text_styled(dialog.child(20 + idx as u64), context.styles.syntax.body, line);
                }
            },
        );
        let toggle_lbl = tr_or(
            "terminal-paste-confirm-suppress",
            "Don't ask again for this session",
            "此会话不再提示",
        );
        let checkbox = if pending.suppress_for_session {
            format!("[x] {toggle_lbl}")
        } else {
            format!("[ ] {toggle_lbl}")
        };
        text_button(
            writer,
            dialog.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(&checkbox, pending.suppress_for_session),
            &checkbox,
            context.styles.text.body,
            context
                .routes
                .terminal_g1
                .bind(RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS),
        );
        writer.container(
            dialog.child(5),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let paste_lbl = tr_or("terminal-paste-confirm-ok", "Paste", "粘贴");
                text_button(
                    writer,
                    dialog.child(10),
                    context.styles.shell.controls.button_for(&paste_lbl, true),
                    &paste_lbl,
                    context.styles.text.white,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_OK),
                );
                let cancel_lbl = tr_or("common-cancel", "Cancel", "取消");
                text_button(
                    writer,
                    dialog.child(11),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_CANCEL),
                );
            },
        );
    });
    writer.end();
}

/// Uses Fluent localization when present, falling back cleanly before Gate 4 `.ftl` updates land.
pub(super) fn tr_or(key: &str, en: &str, zh: &str) -> String {
    let resolved = tr(key);
    if resolved != key {
        return resolved;
    }
    if matches!(app_locale(), LocaleId::ZhCn) {
        zh.to_owned()
    } else {
        en.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::TerminalContextAction;
    use crate::icons::KodeIcon;

    #[test]
    fn terminal_menu_has_nine_grouped_items_with_shortcuts_disabled_copy_and_danger_last() {
        assert_eq!(TerminalContextAction::ALL.len(), 9);
        assert_eq!(TerminalContextAction::ALL[0].0, TerminalContextAction::Copy);
        assert_eq!(TerminalContextAction::ALL[1].0, TerminalContextAction::Paste);
        assert_eq!(TerminalContextAction::ALL[2].0, TerminalContextAction::Find);
        assert_eq!(TerminalContextAction::ALL[3].0, TerminalContextAction::SplitRight);
        assert_eq!(TerminalContextAction::ALL[4].0, TerminalContextAction::SplitDown);
        assert_eq!(TerminalContextAction::ALL[5].0, TerminalContextAction::RenameSession);
        assert_eq!(TerminalContextAction::ALL[6].0, TerminalContextAction::ClearBuffer);
        assert_eq!(TerminalContextAction::ALL[7].0, TerminalContextAction::Restart);
        assert_eq!(TerminalContextAction::ALL[8].0, TerminalContextAction::CloseSession);

        assert_eq!(TerminalContextAction::Copy.shortcut(), "Ctrl+Shift+C");
        assert_eq!(TerminalContextAction::Paste.shortcut(), "Ctrl+Shift+V");
        assert_eq!(TerminalContextAction::Find.shortcut(), "Ctrl+F");
        assert!(!TerminalContextAction::Copy.is_enabled(false));
        assert!(TerminalContextAction::Copy.is_enabled(true));
        assert!(TerminalContextAction::Paste.is_enabled(false));
        assert!(TerminalContextAction::Find.starts_section());
        assert!(TerminalContextAction::SplitRight.starts_section());
        assert!(TerminalContextAction::RenameSession.starts_section());
        assert!(TerminalContextAction::CloseSession.starts_section());
        assert!(TerminalContextAction::CloseSession.is_dangerous());
        assert_ne!(TerminalContextAction::Copy.icon(), KodeIcon::File);
    }

    #[test]
    fn terminal_menu_bottom_right_clamps_strictly_above_status_bar() {
        use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
        use kpui::prelude::{Point, Px, Rect, Size};
        let vp = Size::new(Px(1280.0), Px(820.0));
        let h = super::terminal_menu_height_px();
        assert!((h - 294.0).abs() < 0.01, "expected 9-item/4-sep height 294px, got {h}");
        let max_bottom = vp.height.0
            - crate::workbench_app::chrome::tokens::STATUS_HEIGHT
            - DEFAULT_POPOVER_MARGIN_PX;
        let pt = super::clamp_terminal_menu_origin(
            Rect { origin: Point::new(Px(1272.0), Px(812.0)), size: Size::new(Px(0.0), Px(0.0)) },
            vp,
        );
        assert!(pt.x.0 + super::TERMINAL_MENU_WIDTH_PX <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01);
        assert!(pt.y.0 + h <= max_bottom + 0.01, "y={} + h={h} > {max_bottom}", pt.y.0);
    }
}
