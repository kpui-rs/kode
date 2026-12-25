// @author kongweiguang
#![deny(unsafe_code)]

//! Chinese command palette catalog, action mapping, and Unicode-safe fuzzy matcher.

use std::cmp::Ordering;

use super::QuickOpenMode;
use super::fuzzy_text::fuzzy_match_text;
use crate::workbench_app::messages::Command;

/// Typed action emitted when the user accepts a command palette entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickOpenAction {
    /// Delegates directly to an existing workbench `Command`.
    Command(Command),
    /// Switches the open Quick Open modal into another prefix mode.
    SwitchMode(QuickOpenMode),
    /// Opens the inline Find bar inside the active editor (`Ctrl+F`).
    OpenFindInFile,
    /// Opens the inline Find & Replace bar inside the active editor (`Ctrl+H`).
    OpenReplaceInFile,
    /// Triggers LSP Go to Definition at the active cursor (`Ctrl+B`).
    GoToDefinition,
    /// Switches the workbench theme to dark appearance.
    SetThemeDark,
    /// Switches the workbench theme to light appearance.
    SetThemeLight,
    /// Runs editor undo (`Ctrl+Z`).
    Undo,
    /// Runs editor redo (`Ctrl+Shift+Z`).
    Redo,
    /// Closes the active editor tab (`Ctrl+W`).
    CloseActiveTab,
    /// Cycles keyboard focus to the active workspace panel.
    ToggleRightDock,
    /// Toggles the zero-overhead `320px` Perf HUD overlay (`Ctrl+Shift+Alt+P`).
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

/// Static descriptor for one built-in Chinese command palette entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaletteCommand {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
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

/// Built-in command catalog ordered by everyday developer workflow frequency.
pub(crate) const COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        id: "quickopen.files",
        title: "快速打开文件",
        category: "导航",
        shortcut: "Ctrl+Shift+N",
        keywords: "open file quick",
        action: QuickOpenAction::SwitchMode(QuickOpenMode::Files),
    },
    PaletteCommand {
        id: "quickopen.goto_line",
        title: "跳转到行",
        category: "导航",
        shortcut: "Ctrl+G",
        keywords: "goto line col jump",
        action: QuickOpenAction::SwitchMode(QuickOpenMode::GoToLine),
    },
    PaletteCommand {
        id: "quickopen.symbols",
        title: "跳转到文档符号",
        category: "导航",
        shortcut: "Ctrl+F12",
        keywords: "symbol outline go to",
        action: QuickOpenAction::SwitchMode(QuickOpenMode::Symbols),
    },
    PaletteCommand {
        id: "search.workspace",
        title: "全局搜索",
        category: "搜索",
        shortcut: "Ctrl+Shift+F",
        keywords: "find search workspace global",
        action: QuickOpenAction::Command(Command::FocusSearch),
    },
    PaletteCommand {
        id: "editor.find",
        title: "在当前文件中查找",
        category: "编辑",
        shortcut: "Ctrl+F",
        keywords: "find file local",
        action: QuickOpenAction::OpenFindInFile,
    },
    PaletteCommand {
        id: "editor.replace",
        title: "在当前文件中替换",
        category: "编辑",
        shortcut: "Ctrl+R",
        keywords: "replace find substitute",
        action: QuickOpenAction::OpenReplaceInFile,
    },
    PaletteCommand {
        id: "lsp.goto_definition",
        title: "跳转到定义",
        category: "语言",
        shortcut: "Ctrl+B",
        keywords: "lsp definition goto",
        action: QuickOpenAction::GoToDefinition,
    },
    PaletteCommand {
        id: "file.save",
        title: "保存当前文件",
        category: "文件",
        shortcut: "Ctrl+S",
        keywords: "save write file",
        action: QuickOpenAction::Command(Command::SaveActive),
    },
    PaletteCommand {
        id: "file.new",
        title: "新建文件",
        category: "文件",
        shortcut: "Ctrl+N",
        keywords: "new file create",
        action: QuickOpenAction::Command(Command::NewFile),
    },
    PaletteCommand {
        id: "file.new_folder",
        title: "新建文件夹",
        category: "文件",
        shortcut: "",
        keywords: "new folder dir directory",
        action: QuickOpenAction::Command(Command::NewFolder),
    },
    PaletteCommand {
        id: "file.new_tab",
        title: "新建标签页",
        category: "文件",
        shortcut: "",
        keywords: "new tab untitled",
        action: QuickOpenAction::Command(Command::NewTab),
    },
    PaletteCommand {
        id: "file.close_tab",
        title: "关闭当前标签页",
        category: "文件",
        shortcut: "Ctrl+F4",
        keywords: "close tab",
        action: QuickOpenAction::CloseActiveTab,
    },
    PaletteCommand {
        id: "editor.undo",
        title: "撤销",
        category: "编辑",
        shortcut: "Ctrl+Z",
        keywords: "undo revert",
        action: QuickOpenAction::Undo,
    },
    PaletteCommand {
        id: "editor.redo",
        title: "重做",
        category: "编辑",
        shortcut: "Ctrl+Shift+Z",
        keywords: "redo",
        action: QuickOpenAction::Redo,
    },
    PaletteCommand {
        id: "editor.split",
        title: "拆分编辑器",
        category: "视图",
        shortcut: "",
        keywords: "split editor pane",
        action: QuickOpenAction::Command(Command::SplitEditor),
    },
    PaletteCommand {
        id: "editor.toggle_preview",
        title: "切换预览视图",
        category: "视图",
        shortcut: "",
        keywords: "preview markdown image hex csv",
        action: QuickOpenAction::Command(Command::TogglePreview),
    },
    PaletteCommand {
        id: "editor.close_preview",
        title: "关闭预览视图",
        category: "视图",
        shortcut: "",
        keywords: "close preview",
        action: QuickOpenAction::Command(Command::ClosePreview),
    },
    PaletteCommand {
        id: "view.toggle_left_dock",
        title: "切换左侧面板",
        category: "视图",
        shortcut: "Alt+1",
        keywords: "sidebar left dock toggle explorer",
        action: QuickOpenAction::Command(Command::ToggleLeftDock),
    },
    PaletteCommand {
        id: "view.toggle_right_dock",
        title: "切换右侧面板",
        category: "视图",
        shortcut: "Alt+7",
        keywords: "right dock outline toggle",
        action: QuickOpenAction::ToggleRightDock,
    },
    PaletteCommand {
        id: "view.toggle_bottom_dock",
        title: "切换底部面板",
        category: "视图",
        shortcut: "Alt+F12",
        keywords: "bottom panel drawer terminal toggle",
        action: QuickOpenAction::Command(Command::ToggleBottomDock),
    },
    PaletteCommand {
        id: "view.settings",
        title: "打开设置",
        category: "视图",
        shortcut: "Ctrl+Alt+S",
        keywords: "settings preferences config",
        action: QuickOpenAction::Command(Command::ToggleSettings),
    },
    PaletteCommand {
        id: "view.word_wrap",
        title: "切换自动换行",
        category: "编辑器",
        shortcut: "",
        keywords: "word wrap line",
        action: QuickOpenAction::Command(Command::SettingsToggleWordWrap),
    },
    PaletteCommand {
        id: "view.line_numbers",
        title: "切换行号显示",
        category: "编辑器",
        shortcut: "",
        keywords: "line numbers gutter",
        action: QuickOpenAction::Command(Command::SettingsToggleLineNumbers),
    },
    PaletteCommand {
        id: "view.minimap",
        title: "切换缩略图",
        category: "编辑器",
        shortcut: "",
        keywords: "minimap overview",
        action: QuickOpenAction::Command(Command::SettingsToggleMinimap),
    },
    PaletteCommand {
        id: "view.auto_save",
        title: "切换自动保存",
        category: "编辑器",
        shortcut: "",
        keywords: "auto save",
        action: QuickOpenAction::Command(Command::SettingsToggleAutoSave),
    },
    PaletteCommand {
        id: "view.font_inc",
        title: "增大编辑器字号",
        category: "外观",
        shortcut: "",
        keywords: "font zoom in larger",
        action: QuickOpenAction::Command(Command::SettingsFontSizeInc),
    },
    PaletteCommand {
        id: "view.font_dec",
        title: "减小编辑器字号",
        category: "外观",
        shortcut: "",
        keywords: "font zoom out smaller",
        action: QuickOpenAction::Command(Command::SettingsFontSizeDec),
    },
    PaletteCommand {
        id: "theme.dark",
        title: "切换为深色主题",
        category: "外观",
        shortcut: "",
        keywords: "theme dark appearance",
        action: QuickOpenAction::SetThemeDark,
    },
    PaletteCommand {
        id: "theme.light",
        title: "切换为浅色主题",
        category: "外观",
        shortcut: "",
        keywords: "theme light appearance",
        action: QuickOpenAction::SetThemeLight,
    },
    PaletteCommand {
        id: "explorer.refresh",
        title: "刷新资源管理器",
        category: "文件",
        shortcut: "",
        keywords: "refresh reload explorer workspace",
        action: QuickOpenAction::Command(Command::RefreshExplorer),
    },
    PaletteCommand {
        id: "explorer.collapse_all",
        title: "折叠所有目录",
        category: "文件",
        shortcut: "",
        keywords: "collapse folders tree",
        action: QuickOpenAction::Command(Command::CollapseAllDirs),
    },
    PaletteCommand {
        id: "explorer.locate_active",
        title: "在资源管理器中定位当前文件",
        category: "导航",
        shortcut: "",
        keywords: "reveal locate active file",
        action: QuickOpenAction::Command(Command::LocateActiveFile),
    },
    PaletteCommand {
        id: "explorer.toggle_ignored",
        title: "切换显示忽略文件",
        category: "文件",
        shortcut: "",
        keywords: "gitignore ignored hidden files",
        action: QuickOpenAction::Command(Command::ToggleIgnoredFiles),
    },
    PaletteCommand {
        id: "git.commit",
        title: "打开 Git 提交面板",
        category: "Git",
        shortcut: "Ctrl+K",
        keywords: "git commit stage",
        action: QuickOpenAction::Command(Command::OpenCommit),
    },
    PaletteCommand {
        id: "git.update",
        title: "更新项目",
        category: "Git",
        shortcut: "Ctrl+T",
        keywords: "git pull update project",
        action: QuickOpenAction::Command(Command::UpdateProject),
    },
    PaletteCommand {
        id: "git.push",
        title: "推送当前分支",
        category: "Git",
        shortcut: "Ctrl+Shift+K",
        keywords: "git push branch",
        action: QuickOpenAction::Command(Command::PushCurrentBranch),
    },
    PaletteCommand {
        id: "git.branches",
        title: "切换分支",
        category: "Git",
        shortcut: "",
        keywords: "git branch checkout",
        action: QuickOpenAction::Command(Command::ToggleBranchPopup),
    },
    PaletteCommand {
        id: "git.log",
        title: "打开 Git 日志",
        category: "Git",
        shortcut: "Alt+9",
        keywords: "git log history graph",
        action: QuickOpenAction::Command(Command::OpenGitLog),
    },
    PaletteCommand {
        id: "git.console",
        title: "打开 Git 控制台",
        category: "Git",
        shortcut: "",
        keywords: "git console output",
        action: QuickOpenAction::Command(Command::GitConsole),
    },
    PaletteCommand {
        id: "terminal.focus",
        title: "聚焦终端",
        category: "终端",
        shortcut: "",
        keywords: "terminal focus shell",
        action: QuickOpenAction::Command(Command::FocusTerminal),
    },
    PaletteCommand {
        id: "terminal.new",
        title: "新建终端",
        category: "终端",
        shortcut: "",
        keywords: "terminal new shell create",
        action: QuickOpenAction::Command(Command::NewTerminal),
    },
    PaletteCommand {
        id: "terminal.close",
        title: "关闭当前终端",
        category: "终端",
        shortcut: "",
        keywords: "terminal close kill",
        action: QuickOpenAction::Command(Command::CloseTerminal),
    },
    PaletteCommand {
        id: "problems.current",
        title: "查看当前文件问题",
        category: "语言",
        shortcut: "Alt+6",
        keywords: "problems diagnostics errors current",
        action: QuickOpenAction::Command(Command::ProblemsCurrent),
    },
    PaletteCommand {
        id: "problems.project",
        title: "查看项目问题",
        category: "语言",
        shortcut: "",
        keywords: "problems diagnostics errors workspace project",
        action: QuickOpenAction::Command(Command::ProblemsProject),
    },
    PaletteCommand {
        id: "editor.focus",
        title: "聚焦编辑器",
        category: "导航",
        shortcut: "",
        keywords: "focus editor",
        action: QuickOpenAction::Command(Command::FocusEditor),
    },
    PaletteCommand { id: "dev.toggle_perf_hud", title: "Dev: Toggle Perf HUD", category: "开发", shortcut: "Ctrl+Shift+Alt+P", keywords: "perf hud profiler telemetry fps", action: QuickOpenAction::TogglePerfHud },
];

/// Filters and ranks built-in commands against `query`, returning up to `limit` matches.
#[must_use]
pub(crate) fn filter_commands(query: &str, limit: usize) -> Vec<CommandMatch> {
    if limit == 0 {
        return Vec::new();
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return COMMANDS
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
    for (index, command) in COMMANDS.iter().enumerate() {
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
            command: &COMMANDS[index],
            score,
            match_positions,
        })
        .collect()
}
