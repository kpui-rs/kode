// @author kongweiguang
#![deny(unsafe_code)]

//! Unified command catalog backed by `idea-windows.jsonc` and `UnifiedCommandRegistry`.
//!
//! No hardcoded shortcut strings live here: every `PaletteCommand.shortcut` badge is
//! resolved once from `crate::keymap::effective_shortcut_for_command`, keeping the Command
//! Palette, menus, toolbars, and keyboard dispatch strictly synchronized.

use std::cmp::Ordering;
use std::sync::OnceLock;

use kode_core::services::{CommandId, ContextPredicate};
use kode_core::workbench::{CommandSpec, UnifiedCommandRegistry};

use super::QuickOpenMode;
use super::fuzzy_text::fuzzy_match_text;
use crate::keymap::effective_shortcut_for_command;
use crate::workbench_app::messages::Command;

/// Typed action emitted when the user accepts a command palette entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenAction {
    /// Delegates directly to an existing workbench `Command`.
    Command(Command),
    /// Switches the open Quick Open modal into another prefix mode.
    SwitchMode(QuickOpenMode),
    /// Opens the inline Find bar inside the active editor.
    OpenFindInFile,
    /// Opens the inline Find & Replace bar inside the active editor.
    OpenReplaceInFile,
    /// Triggers LSP Go to Definition at the active cursor.
    GoToDefinition,
    /// Switches the workbench theme to dark appearance.
    SetThemeDark,
    /// Switches the workbench theme to light appearance.
    SetThemeLight,
    /// Runs editor undo.
    Undo,
    /// Runs editor redo.
    Redo,
    /// Closes the active editor tab.
    CloseActiveTab,
    /// Cycles keyboard focus to the active workspace panel.
    ToggleRightDock,
    /// Toggles the zero-overhead `320px` Perf HUD overlay.
    TogglePerfHud,
}

impl QuickOpenAction {
    /// Returns the underlying `Command` when this action maps directly without extra wiring.
    #[allow(dead_code, reason = "Retained for catalog tests and direct route mapping")]
    #[must_use]
    pub(crate) const fn to_command(self) -> Option<Command> {
        match self {
            Self::Command(command) => Some(command),
            _ => None,
        }
    }
}

/// Static command definition without any duplicated shortcut literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CommandEntryDef {
    id: &'static str,
    title_key: &'static str,
    title: &'static str,
    category_key: &'static str,
    category: &'static str,
    keywords: &'static str,
    action: QuickOpenAction,
}

/// Materialized command palette entry whose `shortcut` badge comes from `idea-windows.jsonc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaletteCommand {
    pub(crate) id: &'static str,
    pub(crate) title_key: &'static str,
    pub(crate) title: &'static str,
    pub(crate) category_key: &'static str,
    pub(crate) category: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) keywords: &'static str,
    pub(crate) action: QuickOpenAction,
}

/// One ranked command match with UTF-8 byte highlight positions inside `command.title`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandMatch {
    pub(crate) command: &'static PaletteCommand,
    pub(crate) score: i32,
    pub(crate) match_positions: Vec<usize>,
}

const fn def(
    id: &'static str,
    title_key: &'static str,
    title: &'static str,
    category_key: &'static str,
    category: &'static str,
    keywords: &'static str,
    action: QuickOpenAction,
) -> CommandEntryDef {
    CommandEntryDef {
        id,
        title_key,
        title,
        category_key,
        category,
        keywords,
        action,
    }
}

/// Single authoritative command list; shortcuts are joined dynamically from `idea-windows.jsonc`.
const COMMAND_DEFS: &[CommandEntryDef] = &[
    def("quickopen.files", "commands.quickopen.files", "快速打开文件", "commands.cat.nav", "导航", "open file quick", QuickOpenAction::SwitchMode(QuickOpenMode::Files)),
    def("quickopen.goto_line", "commands.quickopen.goto_line", "跳转到行", "commands.cat.nav", "导航", "goto line col jump", QuickOpenAction::SwitchMode(QuickOpenMode::GoToLine)),
    def("quickopen.symbols", "commands.quickopen.symbols", "跳转到文档符号", "commands.cat.nav", "导航", "symbol outline go to", QuickOpenAction::SwitchMode(QuickOpenMode::Symbols)),
    def("search.workspace", "commands.search.workspace", "全局搜索", "commands.cat.search", "搜索", "find search workspace global", QuickOpenAction::Command(Command::FocusSearch)),
    def("editor.find", "commands.editor.find", "在当前文件中查找", "commands.cat.edit", "编辑", "find file local", QuickOpenAction::OpenFindInFile),
    def("editor.replace", "commands.editor.replace", "在当前文件中替换", "commands.cat.edit", "编辑", "replace find substitute", QuickOpenAction::OpenReplaceInFile),
    def("lsp.goto_definition", "commands.lsp.goto_definition", "跳转到定义", "commands.cat.lang", "语言", "lsp definition goto", QuickOpenAction::GoToDefinition),
    def("file.save", "commands.file.save", "保存当前文件", "commands.cat.file", "文件", "save write file", QuickOpenAction::Command(Command::SaveActive)),
    def("file.new", "commands.file.new", "新建文件", "commands.cat.file", "文件", "new file create", QuickOpenAction::Command(Command::NewFile)),
    def("file.new_folder", "commands.file.new_folder", "新建文件夹", "commands.cat.file", "文件", "new folder dir directory", QuickOpenAction::Command(Command::NewFolder)),
    def("file.new_tab", "commands.file.new_tab", "新建标签页", "commands.cat.file", "文件", "new tab untitled", QuickOpenAction::Command(Command::NewTab)),
    def("file.close_tab", "commands.file.close_tab", "关闭当前标签页", "commands.cat.file", "文件", "close tab", QuickOpenAction::CloseActiveTab),
    def("editor.undo", "commands.editor.undo", "撤销", "commands.cat.edit", "编辑", "undo revert", QuickOpenAction::Undo),
    def("editor.redo", "commands.editor.redo", "重做", "commands.cat.edit", "编辑", "redo", QuickOpenAction::Redo),
    def("editor.split", "commands.editor.split", "拆分编辑器", "commands.cat.view", "视图", "split editor pane", QuickOpenAction::Command(Command::SplitEditor)),
    def("editor.toggle_preview", "commands.editor.toggle_preview", "切换预览视图", "commands.cat.view", "视图", "preview markdown image hex csv", QuickOpenAction::Command(Command::TogglePreview)),
    def("editor.close_preview", "commands.editor.close_preview", "关闭预览视图", "commands.cat.view", "视图", "close preview", QuickOpenAction::Command(Command::ClosePreview)),
    def("view.toggle_left_dock", "commands.view.toggle_left_dock", "切换左侧面板", "commands.cat.view", "视图", "sidebar left dock toggle explorer", QuickOpenAction::Command(Command::ToggleLeftDock)),
    def("view.toggle_right_dock", "commands.view.toggle_right_dock", "切换右侧面板", "commands.cat.view", "视图", "right dock outline toggle", QuickOpenAction::ToggleRightDock),
    def("view.toggle_bottom_dock", "commands.view.toggle_bottom_dock", "切换底部面板", "commands.cat.view", "视图", "bottom panel drawer terminal toggle", QuickOpenAction::Command(Command::ToggleBottomDock)),
    def("view.settings", "commands.view.settings", "打开设置", "commands.cat.view", "视图", "settings preferences config", QuickOpenAction::Command(Command::ToggleSettings)),
    def("view.word_wrap", "commands.view.word_wrap", "切换自动换行", "commands.cat.editor", "编辑器", "word wrap line", QuickOpenAction::Command(Command::SettingsToggleWordWrap)),
    def("view.line_numbers", "commands.view.line_numbers", "切换行号显示", "commands.cat.editor", "编辑器", "line numbers gutter", QuickOpenAction::Command(Command::SettingsToggleLineNumbers)),
    def("view.minimap", "commands.view.minimap", "切换缩略图", "commands.cat.editor", "编辑器", "minimap overview", QuickOpenAction::Command(Command::SettingsToggleMinimap)),
    def("view.auto_save", "commands.view.auto_save", "切换自动保存", "commands.cat.editor", "编辑器", "auto save", QuickOpenAction::Command(Command::SettingsToggleAutoSave)),
    def("view.font_inc", "commands.view.font_inc", "增大编辑器字号", "commands.cat.appearance", "外观", "font zoom in larger", QuickOpenAction::Command(Command::SettingsFontSizeInc)),
    def("view.font_dec", "commands.view.font_dec", "减小编辑器字号", "commands.cat.appearance", "外观", "font zoom out smaller", QuickOpenAction::Command(Command::SettingsFontSizeDec)),
    def("theme.dark", "commands.theme.dark", "切换为深色主题", "commands.cat.appearance", "外观", "theme dark appearance", QuickOpenAction::SetThemeDark),
    def("theme.light", "commands.theme.light", "切换为浅色主题", "commands.cat.appearance", "外观", "theme light appearance", QuickOpenAction::SetThemeLight),
    def("explorer.refresh", "commands.explorer.refresh", "刷新资源管理器", "commands.cat.file", "文件", "refresh reload explorer workspace", QuickOpenAction::Command(Command::RefreshExplorer)),
    def("explorer.collapse_all", "commands.explorer.collapse_all", "折叠所有目录", "commands.cat.file", "文件", "collapse folders tree", QuickOpenAction::Command(Command::CollapseAllDirs)),
    def("explorer.locate_active", "commands.explorer.locate_active", "在资源管理器中定位当前文件", "commands.cat.nav", "导航", "reveal locate active file", QuickOpenAction::Command(Command::LocateActiveFile)),
    def("explorer.toggle_ignored", "commands.explorer.toggle_ignored", "切换显示忽略文件", "commands.cat.file", "文件", "gitignore ignored hidden files", QuickOpenAction::Command(Command::ToggleIgnoredFiles)),
    def("git.commit", "commands.git.commit", "打开 Git 提交面板", "commands.cat.git", "Git", "git commit stage", QuickOpenAction::Command(Command::OpenCommit)),
    def("git.update", "commands.git.update", "更新项目", "commands.cat.git", "Git", "git pull update project", QuickOpenAction::Command(Command::UpdateProject)),
    def("git.push", "commands.git.push", "推送当前分支", "commands.cat.git", "Git", "git push branch", QuickOpenAction::Command(Command::PushCurrentBranch)),
    def("git.branches", "commands.git.branches", "切换分支", "commands.cat.git", "Git", "git branch checkout", QuickOpenAction::Command(Command::ToggleBranchPopup)),
    def("git.log", "commands.git.log", "打开 Git 日志", "commands.cat.git", "Git", "git log history graph", QuickOpenAction::Command(Command::OpenGitLog)),
    def("git.console", "commands.git.console", "打开 Git 控制台", "commands.cat.git", "Git", "git console output", QuickOpenAction::Command(Command::GitConsole)),
    def("terminal.focus", "commands.terminal.focus", "聚焦终端", "commands.cat.terminal", "终端", "terminal focus shell", QuickOpenAction::Command(Command::FocusTerminal)),
    def("terminal.new", "commands.terminal.new", "新建终端", "commands.cat.terminal", "终端", "terminal new shell create", QuickOpenAction::Command(Command::NewTerminal)),
    def("terminal.close", "commands.terminal.close", "关闭当前终端", "commands.cat.terminal", "终端", "terminal close kill", QuickOpenAction::Command(Command::CloseTerminal)),
    def("problems.current", "commands.problems.current", "查看当前文件问题", "commands.cat.lang", "语言", "problems diagnostics errors current", QuickOpenAction::Command(Command::ProblemsCurrent)),
    def("problems.project", "commands.problems.project", "查看项目问题", "commands.cat.lang", "语言", "problems diagnostics errors workspace project", QuickOpenAction::Command(Command::ProblemsProject)),
    def("editor.focus", "commands.editor.focus", "聚焦编辑器", "commands.cat.nav", "导航", "focus editor", QuickOpenAction::Command(Command::FocusEditor)),
    def("dev.toggle_perf_hud", "commands.dev.toggle_perf_hud", "Dev: Toggle Perf HUD", "commands.cat.dev", "开发", "perf hud profiler telemetry fps", QuickOpenAction::TogglePerfHud),
];

/// Returns all palette commands with shortcut badges resolved live from `idea-windows.jsonc`.
pub(crate) fn resolved_commands() -> &'static [PaletteCommand] {
    static RESOLVED: OnceLock<Vec<PaletteCommand>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| {
            COMMAND_DEFS
                .iter()
                .map(|entry| PaletteCommand {
                    id: entry.id,
                    title_key: entry.title_key,
                    title: entry.title,
                    category_key: entry.category_key,
                    category: entry.category,
                    shortcut: effective_shortcut_for_command(entry.id).unwrap_or(""),
                    keywords: entry.keywords,
                    action: entry.action,
                })
                .collect()
        })
        .as_slice()
}

/// Builds a `UnifiedCommandRegistry` containing every built-in workbench command.
#[allow(dead_code, reason = "Shared bridge consumed by menus, toolbars, and Phase 3 tests")]
#[must_use]
pub(crate) fn unified_command_registry() -> UnifiedCommandRegistry {
    let mut registry = UnifiedCommandRegistry::new();
    for entry in COMMAND_DEFS {
        let _ = registry.register(CommandSpec {
            id: CommandId::new(entry.id),
            title_key: entry.title_key.to_owned(),
            fallback_title: entry.title.to_owned(),
            category_key: entry.category_key.to_owned(),
            fallback_category: entry.category.to_owned(),
            icon: None,
            when: ContextPredicate::All(Vec::new()),
            when_source: String::new(),
            default_shortcut: effective_shortcut_for_command(entry.id).map(str::to_owned),
            keywords: entry.keywords.split_whitespace().map(str::to_owned).collect(),
        });
    }
    registry
}

/// Filters and ranks built-in commands against `query`, returning up to `limit` matches.
#[must_use]
pub(crate) fn filter_commands(query: &str, limit: usize) -> Vec<CommandMatch> {
    if limit == 0 {
        return Vec::new();
    }
    let commands = resolved_commands();
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return commands
            .iter()
            .take(limit)
            .map(|command| CommandMatch {
                command,
                score: 0,
                match_positions: Vec::new(),
            })
            .collect();
    }

    let mut ranked = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        if let Some((score, positions)) = fuzzy_match_text(command.title, trimmed) {
            ranked.push((score + 100, index, positions));
            continue;
        }
        let category_score = fuzzy_match_text(command.category, trimmed).map(|(s, _)| s);
        let keyword_score = fuzzy_match_text(command.keywords, trimmed).map(|(s, _)| s - 20);
        let id_score = fuzzy_match_text(command.id, trimmed).map(|(s, _)| s - 40);
        let best_aux = category_score
            .into_iter()
            .chain(keyword_score)
            .chain(id_score)
            .max();
        if let Some(score) = best_aux {
            ranked.push((score, index, Vec::new()));
        }
    }

    ranked.sort_by(|left, right| match right.0.cmp(&left.0) {
        Ordering::Equal => left.1.cmp(&right.1),
        other => other,
    });
    ranked.truncate(limit);
    ranked
        .into_iter()
        .map(|(score, index, match_positions)| CommandMatch {
            command: &commands[index],
            score,
            match_positions,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::default_effective_keymap;
    use kode_core::services::ContextKeyService;

    /// Confirms palette badges and `UnifiedCommandRegistry` derive identically from `idea-windows.jsonc`.
    #[test]
    fn catalog_and_unified_registry_share_jsonc_shortcuts() {
        let reg = unified_command_registry();
        assert_eq!(reg.all().len(), resolved_commands().len());
        let ctx = ContextKeyService::default();
        let projected = reg.palette_entries(&ctx, "dev.toggle_perf_hud", Some(default_effective_keymap()), 5);
        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].shortcut, "Ctrl+Shift+Alt+P");

        let by_id = |id: &str| resolved_commands().iter().find(|c| c.id == id);
        assert_eq!(by_id("quickopen.files").map(|c| c.shortcut), Some("Ctrl+Shift+N"));
        assert_eq!(by_id("editor.find").map(|c| c.shortcut), Some("Ctrl+F"));
        assert_eq!(by_id("editor.replace").map(|c| c.shortcut), Some("Ctrl+R"));
        assert_eq!(by_id("file.close_tab").map(|c| c.shortcut), Some("Ctrl+F4"));
        assert_eq!(by_id("view.toggle_bottom_dock").map(|c| c.shortcut), Some("Alt+F12"));
    }
}
