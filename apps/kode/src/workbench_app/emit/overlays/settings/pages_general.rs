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

/// Emits the Appearance page with the 2×4 pure-Kode theme swatch grid, Follow System, and density.
pub(super) fn emit_appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    section_card(
        writer,
        context,
        parent.child(10),
        "主题与视觉",
        |writer| {
            writer.text_static(parent.child(11), context.styles.text.body, "主题");
            super::widgets::theme_thumbnail_grid_8(writer, context, parent.child(12));
            setting_row(
                writer,
                context,
                parent.child(13),
                "跟随系统主题",
                "自动跟随 Windows 深色/浅色模式切换（workbench.followSystemTheme）",
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(
                            context.shell.settings.v5.follow_system_theme,
                            LockState::Unlocked,
                        ),
                        super::widgets::h3_action(
                            context,
                            SettingsH3Action::ToggleFollowSystemTheme,
                        ),
                    );
                },
            );
            setting_row(
                writer,
                context,
                parent.child(15),
                "缩略图预览",
                "在编辑器右侧显示代码概览（editor.minimap）",
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(16),
                        SwitchState::for_flag(context.shell.settings.minimap, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleMinimap),
                    );
                },
            );
            writer.text_static(parent.child(17), context.styles.text.body, "界面密度");
            super::widgets::density_selector(writer, context, parent.child(18));
            emit_render_backend_row(writer, context, parent);
        },
    );
}

/// Emits the runtime-interchangeable GPU / CPU render backend selector row.
fn emit_render_backend_row(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    use crate::workbench_app::messages::settings_h3::SettingsH3Action;
    setting_row(
        writer,
        context,
        parent.child(19),
        "渲染后端",
        "运行时可互换 GPU / CPU 光栅后端（render.backend）",
        false,
        |writer| {
            let active = context.shell.settings.v5.render_backend.as_str();
            let options = [
                (
                    "自动",
                    active == "auto",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(0)),
                ),
                (
                    "GPU",
                    active == "gpu",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(1)),
                ),
                (
                    "CPU",
                    active == "cpu",
                    super::widgets::h3_action(context, SettingsH3Action::SetRenderBackend(2)),
                ),
            ];
            segmented_selector(writer, context, parent.child(20), &options);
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
    setting_row(
        writer,
        context,
        parent.child(19),
        "字体连字",
        "开启编程连字显示（editor.fontLigatures）",
        false,
        |writer| {
            pill_switch(
                writer,
                context,
                parent.child(23),
                SwitchState::for_flag(
                    settings.v5.font_config.ligatures,
                    LockState::Unlocked,
                ),
                super::widgets::h3_action(
                    context,
                    crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleFontLigatures,
                ),
            );
        },
    );
    super::widgets::font_family_bar(writer, context, parent.child(24));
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
                let locked_notice = super::widgets::h3_action(
                    context,
                    crate::workbench_app::messages::settings_h3::SettingsH3Action::TrustLockedNotice,
                );
                let action_for = |cmd| {
                    if shell_locked {
                        locked_notice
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
    let keymap_conflicts = crate::keymap::default_effective_keymap().conflicts();
    super::super::keymap_settings::emit_conflict_summary(
        writer,
        context,
        parent.child(20),
        &keymap_conflicts,
        None,
    );
    section_card(
        writer,
        context,
        parent.child(10),
        "核心快捷键（IntelliJ IDEA 默认）",
        |writer| {
            let sc = |id: &str| crate::keymap::effective_shortcut_for_command(id).unwrap_or("");
            info_row(writer, context, parent.child(11), "随处搜索", sc("search.everywhere"));
            info_row(writer, context, parent.child(12), "查找动作 / 命令面板", sc("quickopen.actions"));
            info_row(writer, context, parent.child(13), "快速打开文件", sc("quickopen.files"));
            info_row(writer, context, parent.child(14), "打开 / 关闭设置", sc("view.settings"));
            info_row(writer, context, parent.child(15), "关闭当前标签", sc("file.close_tab"));
            let dock_pair = format!("{} / {}", sc("view.toggle_left_dock"), sc("git.log"));
            info_row(writer, context, parent.child(18), "Project / Git 面板", &dock_pair);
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
