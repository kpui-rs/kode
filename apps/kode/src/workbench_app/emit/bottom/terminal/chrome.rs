// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal interactive find bar (`Cc`, `.*`, match counter, cursor), profile picker, and OSC-133 gutter.

use crate::icons::KodeIcon;
use kode_core::i18n::LocaleId;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, icon_button_a11y};
use crate::workbench_app::i18n::{app_locale, tr};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{
    RAW_FIND_CLOSE, RAW_FIND_NEXT, RAW_FIND_OPEN, RAW_FIND_PREV, RAW_FIND_TOGGLE_CASE,
    RAW_FIND_TOGGLE_REGEX, RAW_SCROLL_TO_BOTTOM, RAW_SPLIT_VERTICAL, RAW_TOGGLE_PROFILE_MENU,
};
use crate::workbench_app::terminal::TerminalScreenView;
use crate::workbench_app::terminal::dialogs::clamp_char_boundary;

/// Docked single-row terminal find bar height aligned with the editor find bar (`32px`).
pub(super) const FIND_BAR_ROW_HEIGHT_PX: f32 =
    crate::workbench_app::terminal::find::TERMINAL_FIND_HEIGHT_PX + 4.0;

/// Emits the compact `+` (new terminal) and `⌄` (shell profile popover) controls directly
/// beside the inline session tabs on the left side of the single-row header.
pub(crate) fn emit_header_leading_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    icon_button_a11y(
        writer,
        parent.child(7),
        context.styles.shell.controls.icon_button,
        KodeIcon::Plus,
        context.styles.text.muted,
        command_action(context, Command::NewTerminal),
        (SemanticRole::Button, &tr("terminal-new-tab")),
    );
    let profile_open = context.view.terminal.profile_menu_open;
    let chevron_style = if profile_open {
        context.styles.shell.controls.icon_button_active
    } else {
        context.styles.shell.controls.icon_button
    };
    let chevron_fg = if profile_open {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    icon_button_a11y(
        writer,
        parent.child(13),
        chevron_style,
        KodeIcon::ChevronDown,
        chevron_fg,
        context.routes.terminal_g1.bind(RAW_TOGGLE_PROFILE_MENU),
        (SemanticRole::Button, &tr("terminal-profile-picker")),
    );
}

/// Emits minimal right-side header tools: conditional scroll-to-bottom, find, and split right.
pub(crate) fn emit_header_tools(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    if context.view.terminal.scroll_offset > 0 {
        icon_button_a11y(
            writer,
            parent.child(16),
            context.styles.shell.controls.icon_button,
            KodeIcon::ArrowDown,
            context.styles.text.accent,
            context.routes.terminal_g1.bind(RAW_SCROLL_TO_BOTTOM),
            (SemanticRole::Button, &tr("terminal-scroll-to-bottom")),
        );
    }
    icon_button_a11y(
        writer,
        parent.child(12),
        context.styles.shell.controls.icon_button,
        KodeIcon::Search,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_OPEN),
        (SemanticRole::Button, &tr("terminal-find-button")),
    );
    icon_button_a11y(
        writer,
        parent.child(10),
        context.styles.shell.controls.icon_button,
        KodeIcon::DiffSideBySide,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_SPLIT_VERTICAL),
        (SemanticRole::Button, &tr("terminal-split-right")),
    );
}

/// Emits the docked terminal find bar matching the editor Find bar styling (`Cc`, `.*`, counter).
pub(super) fn emit_find_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    node: NodeKey,
) {
    let es = &context.styles.shell.editor;
    let placeholder = tr_or("terminal-find-placeholder", "Search terminal\u{2026}", "\u{641c}\u{7d22}\u{7ec8}\u{7aef}\u{2026}");
    writer.begin_container(node, es.find_bar);
    writer.container(node.child(20), es.find_bar_row, |writer| {
        writer.container(node.child(10), es.find_bar_leading_slot, |writer| {
            writer.icon_source(
                node.child(10).child(1),
                KodeIcon::Search.source(),
                context.styles.text.muted,
            );
        });
        let input_style = if screen.find_regex_error.is_some() {
            es.find_bar_input
        } else {
            es.find_bar_input_focused
        };
        writer.begin_container(node.child(1), input_style);
        writer.a11y(SemanticRole::TextBox, &placeholder);
        if screen.find_query.is_empty() {
            let show_placeholder =
                context.viewport.width.0 >= crate::workbench_app::terminal::find::TERMINAL_FIND_WIDTH_PX;
            let text = if show_placeholder {
                placeholder.as_str()
            } else {
                ""
            };
            writer.text_styled(node.child(1).child(1), context.styles.text.dim, text);
        } else {
            let pos = clamp_char_boundary(&screen.find_query, screen.find_cursor_byte);
            let query_with_caret = format!(
                "{}|{}",
                &screen.find_query[..pos],
                &screen.find_query[pos..]
            );
            let query_style = if screen.find_regex_error.is_some() {
                context.styles.text.error
            } else {
                context.styles.text.body
            };
            writer.text_styled(node.child(1).child(1), query_style, &query_with_caret);
        }
        writer.end();
        emit_find_toggles(writer, context, screen, node);
        if let Some((status_text, is_error)) = format_find_counter(screen) {
            let status_style = if is_error {
                context.styles.text.error
            } else {
                context.styles.text.muted
            };
            writer.text_styled(node.child(8), status_style, &status_text);
        }
        emit_find_nav_buttons(writer, context, node);
    });
    writer.end();
}

/// Emits prev, next, and close icon buttons aligned at the trailing edge of the find bar.
fn emit_find_nav_buttons(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let btn_style = context.styles.shell.controls.header_icon_button;
    icon_button_a11y(
        writer,
        node.child(3),
        btn_style,
        KodeIcon::ArrowUp,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_PREV),
        (SemanticRole::Button, &tr("terminal-find-prev")),
    );
    icon_button_a11y(
        writer,
        node.child(4),
        btn_style,
        KodeIcon::ArrowDown,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_NEXT),
        (SemanticRole::Button, &tr("terminal-find-next")),
    );
    icon_button_a11y(
        writer,
        node.child(5),
        btn_style,
        KodeIcon::Close,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_CLOSE),
        (SemanticRole::Button, &tr("terminal-find-close")),
    );
}

/// Formats the terminal find bar match counter and reports whether soft-red error ink applies.
pub(super) fn format_find_counter(screen: &TerminalScreenView) -> Option<(String, bool)> {
    if screen.find_regex_error.is_some() {
        return Some((
            tr_or("terminal-find-invalid-regex", "Invalid regex", "\u{6b63}\u{5219}\u{65e0}\u{6548}"),
            true,
        ));
    }
    if screen.find_query.is_empty() {
        return None;
    }
    let raw = screen.find_match_label.trim();
    if matches!(raw, "0/0" | "0 / 0" | "") {
        return Some((crate::workbench_app::input::find_no_results_label(), true));
    }
    let spaced = raw
        .split_once('/')
        .map_or_else(|| raw.to_string(), |(a, b)| format!("{} / {}", a.trim(), b.trim()));
    Some((spaced, false))
}

/// Emits the `Cc` case-sensitive and `.*` regex toggle chips matching the editor Find bar.
fn emit_find_toggles(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    node: NodeKey,
) {
    emit_find_chip(
        writer,
        context,
        node.child(6),
        "Cc",
        "editor-find-case-sensitive",
        screen.find_case_sensitive,
        RAW_FIND_TOGGLE_CASE,
    );
    emit_find_chip(
        writer,
        context,
        node.child(7),
        ".*",
        "editor-find-regex",
        screen.find_regex,
        RAW_FIND_TOGGLE_REGEX,
    );
}

/// Emits one compact toggle chip with a localized accessible button label.
fn emit_find_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    a11y_key: &str,
    active: bool,
    raw_action: u64,
) {
    let es = &context.styles.shell.editor;
    let style = if active {
        es.find_bar_chip_active
    } else {
        es.find_bar_chip
    };
    let fg = if active {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, style);
    writer.on_click(context.routes.terminal_g1.bind(raw_action));
    writer.a11y(SemanticRole::Button, &tr(a11y_key));
    writer.text_styled(node.child(1), fg, label);
    writer.end();
}

/// Uses Fluent localization when defined, falling back to concise English or Chinese copy.
fn tr_or(key: &str, en: &str, zh: &str) -> String {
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

/// Emits the `14px` OSC-133 command block gutter marker (exit status stripe, fold icon, duration).
pub(super) fn emit_command_block_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    block: &crate::workbench_app::terminal::layout_state::CommandBlockRowView,
    node: NodeKey,
) {
    let style = match block.exit_code {
        Some(0) => context.styles.text.git_a,
        Some(_) => context.styles.text.error,
        None => context.styles.text.dim,
    };
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        crate::workbench_app::terminal::layout_state::COMMAND_BLOCK_GUTTER_PX,
        0.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    if block.foldable {
        let icon = if block.folded {
            KodeIcon::ChevronRight
        } else {
            KodeIcon::ChevronDown
        };
        writer.icon_source(node.child(1), icon.source(), style);
    } else {
        // Subtle prompt status dot for OSC 133;A lines that are not foldable (< 3 output lines).
        writer.text_static(node.child(1), style, "\u{25CF}");
    }
    if let Some(badge) = block.duration_badge.as_deref() {
        writer.text_styled(node.child(2), context.styles.text.dim, badge);
    }
    writer.end();
}
