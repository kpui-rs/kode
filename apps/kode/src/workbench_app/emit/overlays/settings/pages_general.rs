// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for Appearance, Editor, Terminal, and Keyboard Shortcuts.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, numeric_stepper, pill_switch, section_card,
    segmented_selector, setting_row,
};
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{ConfirmCloseChoice, TerminalShellChoice};
use crate::workbench_app::theme::UiTheme;

/// Emits the Appearance page with a segmented Dark / Light theme selector.
pub(super) fn emit_appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    section_card(
        writer,
        context,
        parent.child(10),
        "主题与视觉",
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                "主题",
                "实时切换 Dark 与 Light 配色令牌",
                false,
                |writer| {
                    let options = [
                        (
                            "Dark",
                            context.shell.theme == UiTheme::Dark,
                            context.routes.set_theme.bind(UiTheme::Dark.raw()),
                        ),
                        (
                            "Light",
                            context.shell.theme == UiTheme::Light,
                            context.routes.set_theme.bind(UiTheme::Light.raw()),
                        ),
                    ];
                    segmented_selector(writer, context, parent.child(12), &options);
                },
            );
            setting_row(
                writer,
                context,
                parent.child(13),
                "缩略图预览",
                "在编辑器右侧显示代码概览（editor.minimap）",
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(context.shell.settings.minimap, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleMinimap),
                    );
                },
            );
            super::widgets::theme_thumbnail_grid_8(writer, context, parent.child(15));
            setting_row(
                writer,
                context,
                parent.child(16),
                "界面密度",
                "Compact / Default / Comfortable（Default 对齐 Kode v5 尺寸）",
                false,
                |writer| super::widgets::density_selector(writer, context, parent.child(17)),
            );
        },
    );
}

/// Emits the Editor page with font size, tab size, word wrap, line numbers, and auto-save.
pub(super) fn emit_editor(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(
        writer,
        context,
        parent.child(10),
        "排版与显示",
        |writer| {
            emit_editor_typography(writer, context, parent);
            emit_editor_toggles(writer, context, parent);
        },
    );
    section_card(writer, context, parent.child(20), "保存行为", |writer| {
        setting_row(
            writer,
            context,
            parent.child(21),
            "自动保存",
            "失焦或空闲时安全发布修改（files.autoSave）",
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(22),
                    SwitchState::for_flag(context.shell.settings.auto_save, LockState::Unlocked),
                    command_action(context, Command::SettingsToggleAutoSave),
                );
            },
        );
    });
}

/// Emits font size and tab width controls inside the Editor typography card.
fn emit_editor_typography(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let size_label = format!("{} px", settings.font_size);
    setting_row(
        writer,
        context,
        parent.child(11),
        "字号",
        "控制编辑器等宽字体像素大小（editor.fontSize）",
        false,
        |writer| {
            numeric_stepper(
                writer,
                context,
                parent.child(12),
                &size_label,
                Command::SettingsFontSizeDec,
                Command::SettingsFontSizeInc,
            );
        },
    );
    super::widgets::font_family_bar(writer, context, parent.child(19));
    setting_row(
        writer,
        context,
        parent.child(13),
        "制表符宽度",
        "Tab 缩进与状态栏空格数（editor.tabSize）",
        false,
        |writer| {
            let options = [
                (
                    "2",
                    settings.tab_size == 2,
                    command_action(context, Command::SettingsTabSize2),
                ),
                (
                    "4",
                    settings.tab_size == 4,
                    command_action(context, Command::SettingsTabSize4),
                ),
                (
                    "8",
                    settings.tab_size == 8,
                    command_action(context, Command::SettingsTabSize8),
                ),
            ];
            segmented_selector(writer, context, parent.child(14), &options);
        },
    );
}

/// Emits word wrap and line number switches inside the Editor typography card.
fn emit_editor_toggles(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    setting_row(
        writer,
        context,
        parent.child(15),
        "自动换行",
        "按视口宽度折行显示长行（editor.wordWrap）",
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(16),
                SwitchState::for_flag(settings.word_wrap, LockState::Unlocked),
                command_action(context, Command::SettingsToggleWordWrap),
            );
        },
    );
    setting_row(
        writer,
        context,
        parent.child(17),
        "显示行号",
        "在左侧装订线显示物理行号（editor.lineNumbers）",
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(18),
                SwitchState::for_flag(settings.line_numbers, LockState::Unlocked),
                command_action(context, Command::SettingsToggleLineNumbers),
            );
        },
    );
}

/// Emits the Terminal page with trust-locked shell selector and confirm-close policy.
pub(super) fn emit_terminal(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let shell_locked = settings.is_locked("terminal.shell");
    section_card(writer, context, parent.child(10), "集成终端", |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            "默认 Shell",
            "启动终端时使用的解释器（terminal.shell）",
            shell_locked,
            |writer| {
                let noop = command_action(context, Command::Noop);
                let action_for = |cmd| {
                    if shell_locked {
                        noop
                    } else {
                        command_action(context, cmd)
                    }
                };
                let options = [
                    (
                        TerminalShellChoice::Pwsh.label(),
                        settings.terminal_shell == TerminalShellChoice::Pwsh,
                        action_for(Command::SettingsShellPwsh),
                    ),
                    (
                        TerminalShellChoice::Cmd.label(),
                        settings.terminal_shell == TerminalShellChoice::Cmd,
                        action_for(Command::SettingsShellCmd),
                    ),
                    (
                        TerminalShellChoice::Sh.label(),
                        settings.terminal_shell == TerminalShellChoice::Sh,
                        action_for(Command::SettingsShellSh),
                    ),
                ];
                segmented_selector(writer, context, parent.child(12), &options);
            },
        );
        setting_row(
            writer,
            context,
            parent.child(13),
            "关闭前确认",
            "控制窗口关闭时的终端确认策略（terminal.confirmClose）",
            false,
            |writer| {
                let options = [
                    (
                        ConfirmCloseChoice::Running.label(),
                        settings.confirm_close == ConfirmCloseChoice::Running,
                        command_action(context, Command::SettingsConfirmRunning),
                    ),
                    (
                        ConfirmCloseChoice::Always.label(),
                        settings.confirm_close == ConfirmCloseChoice::Always,
                        command_action(context, Command::SettingsConfirmAlways),
                    ),
                    (
                        ConfirmCloseChoice::Never.label(),
                        settings.confirm_close == ConfirmCloseChoice::Never,
                        command_action(context, Command::SettingsConfirmNever),
                    ),
                ];
                segmented_selector(writer, context, parent.child(14), &options);
            },
        );
    });
}

/// Emits the Keyboard Shortcuts page with `IntelliJ IDEA` default preset and core bindings.
pub(super) fn emit_shortcuts(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    super::super::keymap_settings::emit_preset_summary(
        writer,
        context,
        parent.child(9),
        context.shell.w6.keymap_preset,
        context.shell.w6.keymap_override_count,
        super::super::keymap_settings::KeymapSettingsRoutes {
            select_preset: Some(context.routes.w10.select_keymap_preset),
            import_jetbrains: None,
            import_vscode: None,
            reset_overrides: Some(context.routes.w10.reset_keymap_overrides.bind(0)),
        },
    );
    section_card(
        writer,
        context,
        parent.child(10),
        "核心快捷键（IntelliJ IDEA 默认）",
        |writer| {
            info_row(writer, context, parent.child(11), "随处搜索", "Double Shift");
            info_row(writer, context, parent.child(12), "查找动作 / 命令面板", "Ctrl + Shift + A");
            info_row(writer, context, parent.child(13), "快速打开文件", "Ctrl + Shift + N");
            info_row(writer, context, parent.child(14), "打开 / 关闭设置", "Ctrl + Alt + S");
            info_row(writer, context, parent.child(15), "关闭当前标签", "Ctrl + F4");
            info_row(writer, context, parent.child(18), "Project / Git 面板", "Alt + 1 / Alt + 9");
            info_row(writer, context, parent.child(19), "关闭弹层 / 对话框", "Esc");
            setting_row(
                writer,
                context,
                parent.child(16),
                "快捷键速查表",
                "打开可搜索的完整快捷键列表（Ctrl+Alt+S -> Keys）",
                false,
                |writer| {
                    super::super::super::common::text_button(
                        writer,
                        parent.child(17),
                        context.styles.shell.controls.button,
                        "查看全部",
                        context.styles.text.accent,
                        context.routes.w10.open_shortcuts_modal.bind(0),
                    );
                },
            );
        },
    );
}
