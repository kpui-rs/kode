// @author kongweiguang
#![deny(unsafe_code)]

//! Built-in action descriptors for `View/Workbench` (~36) and `Terminal/Preview/Settings/Vim` (~44).

use super::{ActionCategory, ActionSpec};

const fn spec(
    id: &'static str,
    category: ActionCategory,
    title: &'static str,
    keywords: &'static [&'static str],
    default_when: Option<&'static str>,
    icon: &'static str,
) -> ActionSpec {
    ActionSpec {
        id,
        category,
        title,
        keywords,
        default_when,
        icon,
    }
}

/// Appends View/Workbench and Tools (Terminal, Preview, Settings, Vim) domain actions.
pub(super) fn push_view_and_tools(out: &mut Vec<ActionSpec>) {
    out.extend_from_slice(VIEW_ACTIONS);
    out.extend_from_slice(TOOLS_ACTIONS);
}

const V: ActionCategory = ActionCategory::View;
const T: ActionCategory = ActionCategory::Tools;

const VIEW_ACTIONS: &[ActionSpec] = &[
    spec("workbench.searchEverywhere", V, "Search Everywhere", &["all", "double-shift"], None, "search"),
    spec("workbench.quickOpen", V, "Go to File", &["open", "files"], None, "search"),
    spec("workbench.commandPalette", V, "Find Action", &["commands", "palette"], None, "search"),
    spec("workbench.recentFiles", V, "Recent Files", &["history"], None, "file"),
    spec("workbench.recentLocations", V, "Recent Locations", &["jump", "snippets"], None, "locate"),
    spec("workbench.recentNotices", V, "Show Notifications History", &["toast", "errors"], None, "notifications"),
    spec("workbench.gotoWorkspaceSymbol", V, "Go to Class / Symbol", &["workspace"], None, "outline"),
    spec("workbench.navBack", V, "Navigate Back", &["history", "prev"], None, "arrow_left"),
    spec("workbench.navForward", V, "Navigate Forward", &["history", "next"], None, "arrow_right"),
    spec("workbench.jumpToSource", V, "Jump to Source", &["f4", "open"], None, "code"),
    spec("workbench.focusBreadcrumbs", V, "Show Navigation Bar", &["breadcrumbs"], None, "chevron_right"),
    spec("view.toggleProject", V, "Toggle Project Tool Window", &["explorer", "alt-1"], None, "project"),
    spec("view.toggleCommit", V, "Toggle Commit Tool Window", &["git", "alt-0"], None, "git_commit"),
    spec("view.toggleGitLog", V, "Toggle Git Log Tool Window", &["history", "alt-9"], None, "git_branch"),
    spec("view.toggleTerminal", V, "Toggle Terminal Tool Window", &["shell", "alt-f12"], None, "terminal"),
    spec("view.toggleProblems", V, "Toggle Problems Tool Window", &["diagnostics", "alt-6"], None, "problems"),
    spec("view.toggleOutline", V, "Toggle Structure Tool Window", &["outline", "alt-7"], None, "outline"),
    spec("view.toggleNotifications", V, "Toggle Notifications Panel", &["bell"], None, "notifications"),
    spec("view.togglePlugins", V, "Toggle Plugins Panel", &["extensions"], None, "plugins"),
    spec("view.toggleOutput", V, "Toggle Output Panel", &["logs"], None, "output"),
    spec("view.toggleLeftDock", V, "Toggle Left Dock", &["sidebar"], None, "sliders"),
    spec("view.toggleRightDock", V, "Toggle Right Dock", &["sidebar"], None, "sliders"),
    spec("view.toggleBottomDock", V, "Toggle Bottom Dock", &["drawer"], None, "sliders"),
    spec("view.hideActiveToolWindow", V, "Hide Active Tool Window", &["shift-esc"], None, "close"),
    spec("view.hideAllToolWindows", V, "Hide All Tool Windows", &["maximize-editor"], None, "window_maximize"),
    spec("view.focusEditor", V, "Focus Editor", &["code"], None, "code"),
    spec("view.closeTab", V, "Close Active Tab", &["ctrl-f4"], None, "close"),
    spec("view.closeOtherTabs", V, "Close Other Tabs", &["tabs"], None, "close"),
    spec("view.closeAllTabs", V, "Close All Tabs", &["tabs"], None, "close"),
    spec("view.closeSavedTabs", V, "Close Saved Tabs", &["tabs"], None, "close"),
    spec("view.nextTab", V, "Next Editor Tab", &["switch"], Some("!inDiffView"), "arrow_right"),
    spec("view.prevTab", V, "Previous Editor Tab", &["switch"], Some("!inDiffView"), "arrow_left"),
    spec("view.splitEditorRight", V, "Split Editor Right", &["pane"], None, "diff"),
    spec("view.splitEditorDown", V, "Split Editor Down", &["pane"], None, "diff"),
    spec("view.togglePinTab", V, "Pin / Unpin Active Tab", &["tabs"], None, "tag"),
    spec("view.toggleFullscreen", V, "Toggle Full Screen", &["zen"], None, "window_maximize"),
];

const TOOLS_ACTIONS: &[ActionSpec] = &[
    spec("terminal.new", T, "New Terminal Session", &["shell"], None, "plus"),
    spec("terminal.close", T, "Close Terminal Session", &["kill"], Some("terminalFocus"), "close"),
    spec("terminal.clear", T, "Clear Terminal Output", &["cls"], Some("terminalFocus"), "trash"),
    spec("terminal.nextSession", T, "Next Terminal Tab", &["switch"], Some("terminalFocus"), "arrow_right"),
    spec("terminal.prevSession", T, "Previous Terminal Tab", &["switch"], Some("terminalFocus"), "arrow_left"),
    spec("terminal.copySelection", T, "Copy Terminal Selection", &["clipboard"], Some("terminalFocus"), "edit"),
    spec("terminal.paste", T, "Paste into Terminal", &["clipboard"], Some("terminalFocus"), "edit"),
    spec("terminal.find", T, "Find in Terminal", &["search"], Some("terminalFocus"), "search"),
    spec("terminal.setShellPwsh", T, "Use PowerShell Shell", &["pwsh"], None, "terminal"),
    spec("terminal.setShellCmd", T, "Use Command Prompt Shell", &["cmd"], None, "terminal"),
    spec("terminal.setShellSh", T, "Use POSIX Shell", &["sh"], None, "terminal"),
    spec("preview.toggleMarkdown", T, "Toggle Markdown Preview", &["render"], Some("editorTextFocus"), "preview"),
    spec("preview.markdownSideBySide", T, "Markdown Split Preview", &["side"], Some("editorTextFocus"), "preview"),
    spec("preview.openCsv", T, "Open as CSV Table", &["grid"], Some("editorTextFocus"), "preview"),
    spec("preview.openHex", T, "Open in Hex Viewer", &["binary"], Some("editorTextFocus"), "preview"),
    spec("preview.openImage", T, "Open in Image Viewer", &["media"], Some("editorTextFocus"), "preview"),
    spec("preview.close", T, "Close Active Preview", &["escape"], Some("previewActive"), "close"),
    spec("settings.open", T, "Open Settings", &["preferences", "ctrl-alt-s"], None, "settings"),
    spec("settings.openKeymaps", T, "Open Keymap Settings", &["shortcuts", "keys"], None, "keyboard"),
    spec("settings.themeDark", T, "Switch Theme to Kode Dark", &["palette"], None, "palette"),
    spec("settings.themeLight", T, "Switch Theme to Kode Light", &["palette"], None, "palette"),
    spec("settings.presetIdea", T, "Use IntelliJ IDEA Keymap Preset", &["default"], None, "keyboard"),
    spec("settings.presetVsCode", T, "Use VS Code Keymap Preset", &["keymap"], None, "keyboard"),
    spec("settings.presetEclipse", T, "Use Eclipse Keymap Preset", &["keymap"], None, "keyboard"),
    spec("settings.importJetBrainsKeymap", T, "Import JetBrains Keymap XML/JSON", &["keymap"], None, "keyboard"),
    spec("settings.importVsCodeKeymap", T, "Import VS Code keybindings.json", &["keymap"], None, "keyboard"),
    spec("settings.resetKeymapOverrides", T, "Reset Custom Keymap Overrides", &["keymap"], None, "refresh"),
    spec("settings.toggleGitAutoRefresh", T, "Toggle Git Auto-Refresh", &["watcher"], None, "settings"),
    spec("settings.toggleLspEnabled", T, "Toggle Language Services", &["lsp"], None, "settings"),
    spec("settings.toggleWorkspaceTrust", T, "Toggle Workspace Trust", &["security"], None, "settings"),
    spec("settings.showShortcutsModal", T, "Show Keyboard Shortcuts", &["cheatsheet"], None, "keyboard"),
    spec("settings.openPlugins", T, "Manage Plugins", &["extensions"], None, "plugins"),
    spec("vim.toggleEnabled", T, "Toggle Vim Mode", &["modal"], None, "code"),
    spec("vim.enterNormal", T, "Vim: Enter Normal Mode", &["esc"], Some("vimInsert || vimVisual"), "code"),
    spec("vim.enterInsert", T, "Vim: Enter Insert Mode", &["i"], Some("vimNormal"), "code"),
    spec("vim.enterVisual", T, "Vim: Enter Visual Mode", &["v"], Some("vimNormal"), "code"),
    spec("vim.enterVisualLine", T, "Vim: Enter Visual Line Mode", &["V"], Some("vimNormal"), "code"),
    spec("vim.enterVisualBlock", T, "Vim: Enter Visual Block Mode", &["ctrl-v"], Some("vimNormal"), "code"),
    spec("vim.openExCommand", T, "Vim: Open Ex Command Line", &[":"], Some("vimNormal"), "code"),
    spec("vim.halfPageDown", T, "Vim: Half Page Down", &["ctrl-d"], Some("vimNormal"), "arrow_down"),
    spec("vim.halfPageUp", T, "Vim: Half Page Up", &["ctrl-u"], Some("vimNormal"), "arrow_up"),
    spec("vim.toggleMacroRecord", T, "Vim: Record / Stop Macro", &["q"], Some("vimNormal"), "code"),
    spec("vim.replayMacro", T, "Vim: Replay Last Macro", &["@"], Some("vimNormal"), "refresh"),
    spec("window.closeAllOverlays", T, "Dismiss Active Overlay", &["escape"], Some("overlayOpen"), "close"),
];
