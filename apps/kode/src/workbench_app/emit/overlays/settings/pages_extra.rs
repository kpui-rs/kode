// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for General, Files, Markdown, Format, Debug, Remote, AI, and Modules.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, pill_switch, section_card, setting_row, trust_badge,
};
use crate::workbench_app::messages::Command;

/// Emits the General category page (language, auto-save, session restore, config actions).
pub(super) fn emit_general(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    section_card(writer, context, parent.child(10), "通用", |writer| {
        info_row(writer, context, parent.child(11), "界面语言", "简体中文 / English");
        setting_row(
            writer,
            context,
            parent.child(12),
            "自动保存",
            "失焦或空闲时安全发布修改（files.autoSave）",
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(13),
                    SwitchState::for_flag(settings.auto_save, LockState::Unlocked),
                    command_action(context, Command::SettingsToggleAutoSave),
                );
            },
        );
        info_row(
            writer,
            context,
            parent.child(14),
            "配置层级",
            "Default < Global < Profile < Workspace < Session",
        );
    });
}

/// Emits the Files & Search category page (reusing ignore-rule settings + outline follow).
pub(super) fn emit_files(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    super::pages_services::emit_search(writer, context, parent);
    section_card(writer, context, parent.child(20), "文件浏览", |writer| {
        info_row(writer, context, parent.child(21), "大纲跟随光标", "已启用");
    });
}

/// Emits the Markdown category page (split preview, sync scroll, TOC).
pub(super) fn emit_markdown(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), "Markdown 预览", |writer| {
        info_row(writer, context, parent.child(11), "默认模式", "分栏同步预览");
        info_row(writer, context, parent.child(12), "双向滚动同步", "已启用");
        info_row(writer, context, parent.child(13), "目录导航", "按标题级别自动提取");
    });
}

/// Emits the Format category page (trust-gated external formatter commands).
pub(super) fn emit_format(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("format.rust.command");
    section_card(writer, context, parent.child(10), "代码格式化", |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            "外部格式化器命令",
            "format.*.command 受工作区信任保护",
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), "保存时格式化", "按语言独立配置");
    });
}

/// Emits the Debug category page (trust-gated debug adapters).
pub(super) fn emit_debug(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("debug.rust.adapter");
    section_card(writer, context, parent.child(10), "调试适配器", |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            "自定义调试适配器",
            "debug.*.adapter 受工作区信任保护",
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), "状态", "按需加载（未启用）");
    });
}

/// Emits the Remote category page (SSH host config metadata).
pub(super) fn emit_remote(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), "远程开发（Remote）", |writer| {
        info_row(writer, context, parent.child(11), "连接状态", "仅本地工作区");
        info_row(writer, context, parent.child(12), "后台线程", "0（禁用时不启动）");
    });
}

/// Emits the AI category page (trust-gated endpoint policy).
pub(super) fn emit_ai(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let locked = context.shell.settings.is_locked("ai.endpoint");
    section_card(writer, context, parent.child(10), "AI 助手", |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            "自定义服务端点",
            "ai.endpoint 受工作区信任保护",
            locked,
            |writer| trust_badge(writer, context, parent.child(12), locked),
        );
        info_row(writer, context, parent.child(13), "默认状态", "按需开启（零后台请求）");
    });
}

/// Emits the Modules page showing all 7 zero-thread subsystem gates and active worker count.
pub(super) fn emit_modules(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let modules = context.shell.settings.v5.modules;
    let active_label = format!("{} / 7 个工作线程组", modules.enabled_worker_groups());
    section_card(writer, context, parent.child(10), "模块按需开关", |writer| {
        info_row(writer, context, parent.child(11), "已启用工作组", &active_label);
        let rows = [
            ("Git", "关闭后停止后台仓库状态轮询", modules.git),
            ("Terminal", "关闭后不创建 ConPTY 后台线程", modules.terminal),
            ("LSP", "关闭后不启动语言服务器进程", modules.lsp),
            ("Plugins", "关闭后不激活外部插件宿主", modules.plugins),
            ("Debug", "关闭后不加载调试适配器", modules.debug),
            ("Remote", "关闭后不维护远程会话连接", modules.remote),
            ("AI", "关闭后不建立模型请求线程", modules.ai),
        ];
        for (idx, (name, desc, enabled)) in rows.into_iter().enumerate() {
            let base = 20 + idx as u64 * 4;
            setting_row(
                writer,
                context,
                parent.child(base),
                name,
                desc,
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(base + 1),
                        SwitchState::for_flag(enabled, LockState::Unlocked),
                        super::widgets::h3_action(
                            context,
                            crate::workbench_app::messages::settings_h3::SettingsH3Action::ToggleModule(
                                idx as u8,
                            ),
                        ),
                    );
                },
            );
        }
    });
}
