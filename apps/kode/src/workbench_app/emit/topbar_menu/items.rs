// @author kongweiguang
#![deny(unsafe_code)]

//! Static menu labels, shortcuts, icons, and typed destinations.

use crate::icons::KodeIcon;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DockArea, MenuBarAction, PanelId, TopLevelMenu};

/// Typed destination for a visible menu row.
#[derive(Clone, Copy)]
pub(super) enum MenuItemAction {
    Command(Command),
    MenuBar(MenuBarAction),
    Panel(DockArea, PanelId),
    Theme,
    CloseWindow,
    Shortcuts,
    BranchWorktrees,
}

/// Static row data shared by all selected top-level menus.
#[derive(Clone, Copy)]
pub(super) struct MenuItem {
    pub(super) label_key: &'static str,
    pub(super) shortcut: &'static str,
    pub(super) icon: KodeIcon,
    pub(super) action: MenuItemAction,
    pub(super) separator_before: bool,
}

const FILE_ITEMS: [MenuItem; 7] = [
    item(
        "cmd-file-new",
        "Ctrl+N",
        KodeIcon::NewFile,
        MenuItemAction::Command(Command::NewFile),
        false,
    ),
    item(
        "menubar-open",
        "",
        KodeIcon::FolderOpen,
        MenuItemAction::Command(Command::OpenFolderDialog),
        false,
    ),
    item(
        "explorer-project-recent",
        "",
        KodeIcon::Project,
        MenuItemAction::Command(Command::ToggleProjectPopup),
        false,
    ),
    item(
        "cmd-file-save",
        "Ctrl+S",
        KodeIcon::File,
        MenuItemAction::Command(Command::SaveActive),
        true,
    ),
    item(
        "cmd-file-save-all",
        "",
        KodeIcon::File,
        MenuItemAction::MenuBar(MenuBarAction::SaveAll),
        false,
    ),
    item(
        "cmd-view-settings",
        "Ctrl+Alt+S",
        KodeIcon::Settings,
        MenuItemAction::Command(Command::ToggleSettings),
        true,
    ),
    item(
        "cmd-app-quit",
        "",
        KodeIcon::Close,
        MenuItemAction::CloseWindow,
        true,
    ),
];

const EDIT_ITEMS: [MenuItem; 6] = [
    item(
        "cmd-edit-undo",
        "Ctrl+Z",
        KodeIcon::ArrowLeft,
        MenuItemAction::MenuBar(MenuBarAction::Undo),
        false,
    ),
    item(
        "cmd-edit-redo",
        "Ctrl+Y",
        KodeIcon::ArrowRight,
        MenuItemAction::MenuBar(MenuBarAction::Redo),
        false,
    ),
    item(
        "cmd-editor-find",
        "Ctrl+F",
        KodeIcon::Search,
        MenuItemAction::MenuBar(MenuBarAction::Find),
        true,
    ),
    item(
        "cmd-editor-replace",
        "Ctrl+H",
        KodeIcon::Search,
        MenuItemAction::MenuBar(MenuBarAction::Replace),
        false,
    ),
    item(
        "cmd-edit-find-in-files",
        "Ctrl+Shift+F",
        KodeIcon::Search,
        MenuItemAction::Panel(DockArea::Left, PanelId::Search),
        false,
    ),
    item(
        "menubar-edit-format",
        "Ctrl+Alt+L",
        KodeIcon::Refresh,
        MenuItemAction::MenuBar(MenuBarAction::FormatDocument),
        true,
    ),
];

const VIEW_ITEMS: [MenuItem; 10] = [
    item(
        "common-panel-project",
        "Alt+1",
        KodeIcon::Project,
        MenuItemAction::Panel(DockArea::Left, PanelId::Project),
        false,
    ),
    item(
        "menubar-view-commit",
        "Alt+0",
        KodeIcon::GitCommit,
        MenuItemAction::Command(Command::OpenCommit),
        false,
    ),
    item(
        "common-panel-search",
        "Ctrl+Shift+F",
        KodeIcon::Search,
        MenuItemAction::Panel(DockArea::Left, PanelId::Search),
        false,
    ),
    item(
        "common-panel-git",
        "Alt+9",
        KodeIcon::GitBranch,
        MenuItemAction::Command(Command::OpenGitLog),
        false,
    ),
    item(
        "common-panel-terminal",
        "Alt+F12",
        KodeIcon::Terminal,
        MenuItemAction::Command(Command::FocusTerminal),
        false,
    ),
    item(
        "common-panel-problems",
        "Alt+6",
        KodeIcon::Problems,
        MenuItemAction::Command(Command::ProblemsProject),
        false,
    ),
    item(
        "common-panel-outline",
        "Alt+7",
        KodeIcon::Outline,
        MenuItemAction::Panel(DockArea::Right, PanelId::Outline),
        false,
    ),
    item(
        "cmd-theme-switch-light",
        "",
        KodeIcon::Palette,
        MenuItemAction::Theme,
        true,
    ),
    item(
        "cmd-view-toggle-left-dock",
        "",
        KodeIcon::MoreHorizontal,
        MenuItemAction::Command(Command::ToggleLeftDock),
        false,
    ),
    item(
        "cmd-view-toggle-bottom-dock",
        "",
        KodeIcon::MoreHorizontal,
        MenuItemAction::Command(Command::ToggleBottomDock),
        false,
    ),
];

const NAVIGATE_ITEMS: [MenuItem; 7] = [
    item(
        "cmd-view-quick-open",
        "Ctrl+Shift+N",
        KodeIcon::Search,
        MenuItemAction::Command(Command::OpenQuickOpenFiles),
        false,
    ),
    item(
        "cmd-view-command-palette",
        "Ctrl+Shift+A",
        KodeIcon::Palette,
        MenuItemAction::Command(Command::OpenQuickOpenCommands),
        false,
    ),
    item(
        "cmd-quickopen-goto-line",
        "Ctrl+G",
        KodeIcon::Locate,
        MenuItemAction::Command(Command::OpenQuickOpenGoToLine),
        false,
    ),
    item(
        "menubar-nav-back",
        "Alt+Left",
        KodeIcon::ArrowLeft,
        MenuItemAction::Command(Command::TabHistoryBack),
        true,
    ),
    item(
        "menubar-nav-forward",
        "Alt+Right",
        KodeIcon::ArrowRight,
        MenuItemAction::Command(Command::TabHistoryForward),
        false,
    ),
    item(
        "cmd-lsp-goto-definition",
        "F12",
        KodeIcon::Code,
        MenuItemAction::MenuBar(MenuBarAction::GoToDefinition),
        true,
    ),
    item(
        "cmd-explorer-locate-active",
        "",
        KodeIcon::Locate,
        MenuItemAction::Command(Command::LocateActiveFile),
        false,
    ),
];

const GIT_ITEMS: [MenuItem; 7] = [
    item(
        "menubar-git-commit",
        "Ctrl+K",
        KodeIcon::GitCommit,
        MenuItemAction::Command(Command::OpenCommit),
        false,
    ),
    item(
        "menubar-git-update",
        "Ctrl+T",
        KodeIcon::GitPull,
        MenuItemAction::Command(Command::UpdateProject),
        false,
    ),
    item(
        "menubar-git-push",
        "Ctrl+Shift+K",
        KodeIcon::GitPush,
        MenuItemAction::Command(Command::PushCurrentBranch),
        false,
    ),
    item(
        "menubar-git-branches",
        "",
        KodeIcon::GitBranch,
        MenuItemAction::Command(Command::ToggleBranchPopup),
        true,
    ),
    item(
        "menubar-git-worktree",
        "",
        KodeIcon::Folder,
        MenuItemAction::BranchWorktrees,
        false,
    ),
    item(
        "menubar-git-log",
        "Alt+9",
        KodeIcon::GitCommit,
        MenuItemAction::Command(Command::OpenGitLog),
        false,
    ),
    item(
        "menubar-git-refresh",
        "",
        KodeIcon::Refresh,
        MenuItemAction::Command(Command::RefreshExplorer),
        true,
    ),
];

const TOOLS_ITEMS: [MenuItem; 5] = [
    item(
        "common-panel-terminal",
        "Alt+F12",
        KodeIcon::Terminal,
        MenuItemAction::Command(Command::FocusTerminal),
        false,
    ),
    item(
        "cmd-view-command-palette",
        "Ctrl+Shift+A",
        KodeIcon::Palette,
        MenuItemAction::Command(Command::OpenQuickOpenCommands),
        false,
    ),
    item(
        "cmd-problems-project",
        "Alt+6",
        KodeIcon::Problems,
        MenuItemAction::Command(Command::ProblemsProject),
        false,
    ),
    item(
        "menubar-tools-notifications",
        "",
        KodeIcon::Notifications,
        MenuItemAction::Panel(DockArea::Right, PanelId::Notifications),
        true,
    ),
    item(
        "cmd-explorer-refresh",
        "",
        KodeIcon::Refresh,
        MenuItemAction::Command(Command::RefreshExplorer),
        false,
    ),
];

const HELP_ITEMS: [MenuItem; 2] = [
    item(
        "menubar-help-shortcuts",
        "",
        KodeIcon::Keyboard,
        MenuItemAction::Shortcuts,
        false,
    ),
    item(
        "menubar-help-about",
        "",
        KodeIcon::Info,
        MenuItemAction::MenuBar(MenuBarAction::About),
        true,
    ),
];

/// Returns a compile-time menu row descriptor.
const fn item(
    label_key: &'static str,
    shortcut: &'static str,
    icon: KodeIcon,
    action: MenuItemAction,
    separator_before: bool,
) -> MenuItem {
    MenuItem {
        label_key,
        shortcut,
        icon,
        action,
        separator_before,
    }
}

/// Returns the static action slice belonging to a top-level menu.
pub(super) fn menu_items(menu: TopLevelMenu) -> &'static [MenuItem] {
    match menu {
        TopLevelMenu::File => &FILE_ITEMS,
        TopLevelMenu::Edit => &EDIT_ITEMS,
        TopLevelMenu::View => &VIEW_ITEMS,
        TopLevelMenu::Navigate => &NAVIGATE_ITEMS,
        TopLevelMenu::Git => &GIT_ITEMS,
        TopLevelMenu::Tools => &TOOLS_ITEMS,
        TopLevelMenu::Help => &HELP_ITEMS,
    }
}

/// Picks a concise symbol for each overflow label.
pub(super) fn menu_icon(menu: TopLevelMenu) -> KodeIcon {
    match menu {
        TopLevelMenu::File => KodeIcon::NewFile,
        TopLevelMenu::Edit => KodeIcon::Code,
        TopLevelMenu::View => KodeIcon::Project,
        TopLevelMenu::Navigate => KodeIcon::Locate,
        TopLevelMenu::Git => KodeIcon::GitBranch,
        TopLevelMenu::Tools => KodeIcon::Settings,
        TopLevelMenu::Help => KodeIcon::Info,
    }
}
