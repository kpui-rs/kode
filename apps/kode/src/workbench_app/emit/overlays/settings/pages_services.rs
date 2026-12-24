// @author kongweiguang
#![deny(unsafe_code)]

//! Settings pages for Search, Git, LSP, Trusted Extensions, and About.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::widgets::{
    LockState, SwitchState, info_row, pill_switch, section_card, setting_row, trust_badge,
};
use crate::workbench_app::messages::Command;

/// Emits the Search page controlling `.gitignore` / ignore-file traversal rules.
pub(super) fn emit_search(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(
        writer,
        context,
        parent.child(10),
        "搜索与忽略规则",
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                "遵循忽略规则",
                "在工作区搜索与资源管理器中默认跳过 .gitignore 项",
                false,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(
                            context.shell.settings.respect_ignore_rules,
                            LockState::Unlocked,
                        ),
                        command_action(context, Command::SettingsToggleIgnoreRules),
                    );
                },
            );
        },
    );
}

/// Emits the Git page with auto-refresh and explicit trust-gated hook status.
pub(super) fn emit_git(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    section_card(writer, context, parent.child(10), "Git 集成", |writer| {
        setting_row(
            writer,
            context,
            parent.child(11),
            "自动刷新状态",
            "在打开与保存文件边界更新分支与变更计数（git.autoRefresh）",
            false,
            |writer| {
                pill_switch(
                    writer,
                    context,
                    parent.child(12),
                    SwitchState::for_flag(settings.git_auto_refresh, LockState::Unlocked),
                    command_action(context, Command::SettingsToggleGitAutoRefresh),
                );
            },
        );
        setting_row(
            writer,
            context,
            parent.child(13),
            "外部 Hooks 与路径",
            "自定义 git.path 与 git.hooks 受工作区信任保护",
            settings.is_locked("git.hooks"),
            |writer| {
                trust_badge(
                    writer,
                    context,
                    parent.child(14),
                    settings.is_locked("git.hooks"),
                );
            },
        );
    });
}

/// Emits the LSP page with trust-gated server controls and live lifecycle status.
pub(super) fn emit_lsp(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let locked = settings.is_locked("lsp.enabled");
    section_card(
        writer,
        context,
        parent.child(10),
        "语言服务器（LSP）",
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                "启用语言服务",
                "按 AnalysisStamp 过滤过期诊断并驱动问题面板",
                locked,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(settings.lsp_enabled, LockState::from_flag(locked)),
                        command_action(context, Command::SettingsToggleLspEnabled),
                    );
                },
            );
            setting_row(
                writer,
                context,
                parent.child(13),
                "工作区信任状态",
                "未受信任时阻止启动任何外部 LSP 进程与格式化器",
                !settings.workspace_trusted,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(14),
                        SwitchState::for_flag(settings.workspace_trusted, LockState::Unlocked),
                        command_action(context, Command::SettingsToggleWorkspaceTrust),
                    );
                },
            );
            info_row(
                writer,
                context,
                parent.child(15),
                "当前状态",
                &settings.lsp_status_label,
            );
        },
    );
}

/// Emits the Plugins page labeled honestly as Trusted Extensions with enforced quota specs.
pub(super) fn emit_plugins(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    let settings = &context.shell.settings;
    let locked = settings.is_locked("plugins.autoActivate");
    section_card(
        writer,
        context,
        parent.child(10),
        "可信扩展（Trusted Extensions）",
        |writer| {
            setting_row(
                writer,
                context,
                parent.child(11),
                "允许自动激活扩展",
                "仅对用户明确信任的本地子进程生效（plugins.autoActivate）",
                locked,
                |writer| {
                    pill_switch(
                        writer,
                        context,
                        parent.child(12),
                        SwitchState::for_flag(
                            settings.plugins_auto_activate,
                            LockState::from_flag(locked),
                        ),
                        command_action(context, Command::SettingsTogglePluginsAutoActivate),
                    );
                },
            );
        },
    );
    section_card(
        writer,
        context,
        parent.child(20),
        "运行时硬配额",
        |writer| {
            info_row(
                writer,
                context,
                parent.child(21),
                "单次 RPC 载荷上限",
                "1 MiB",
            );
            info_row(
                writer,
                context,
                parent.child(22),
                "最大并发请求 / 读取",
                "64 / 256 KiB",
            );
            info_row(
                writer,
                context,
                parent.child(23),
                "面板槽位 / 软内存",
                "8 / 128 MiB",
            );
            info_row(
                writer,
                context,
                parent.child(24),
                "心跳超时 / 重启预算",
                "5s / 3 次每 60s",
            );
        },
    );
}

/// Emits the About page with product version, architecture, and license details.
pub(super) fn emit_about(writer: &mut SlotWriter, context: &RenderContext<'_>, parent: NodeKey) {
    section_card(writer, context, parent.child(10), "关于 Kode", |writer| {
        info_row(
            writer,
            context,
            parent.child(11),
            "版本",
            env!("CARGO_PKG_VERSION"),
        );
        info_row(
            writer,
            context,
            parent.child(12),
            "UI 引擎",
            "KPUI (Apache-2.0)",
        );
        info_row(
            writer,
            context,
            parent.child(13),
            "产品许可",
            "GPL-3.0-or-later",
        );
        info_row(
            writer,
            context,
            parent.child(14),
            "配置引擎",
            "5-tier JSONC (保留注释)",
        );
    });
    section_card(
        writer,
        context,
        parent.child(20),
        "最近持久化键",
        |writer| {
            let key_label = context
                .shell
                .settings
                .last_updated_key
                .as_deref()
                .unwrap_or("尚未修改");
            info_row(writer, context, parent.child(21), "上次写入", key_label);
            if let Some(err) = &context.shell.settings.last_error {
                writer.text_styled(parent.child(22), context.styles.text.error, err);
            }
        },
    );
}
