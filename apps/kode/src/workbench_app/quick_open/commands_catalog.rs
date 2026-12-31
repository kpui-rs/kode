// @author kongweiguang
#![deny(unsafe_code)]

//! Unified command catalog backed by the bundled Windows keymap JSONC asset and `UnifiedCommandRegistry`.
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
use crate::workbench_app::picker::KeymapPreset;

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
    /// Triggers LSP Completion popup at the active cursor.
    LspCompletion,
    /// Triggers LSP Hover documentation card at the active cursor.
    LspHover,
    /// Triggers LSP Find References Peek popup at the active cursor.
    LspReferences,
    /// Triggers non-mutating LSP Rename preview modal at the active cursor.
    LspRenamePreview,
    /// Formats the active document via the attached LSP server.
    LspFormatDocument,
    /// Opens LSP Code Actions / Quick Fixes at the active cursor.
    LspCodeActions,
    /// Opens the LSP Workspace Symbols picker.
    LspWorkspaceSymbols,
    /// Opens LSP Signature Help at the active cursor.
    LspSignatureHelp,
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
    /// Reopens the most recently closed editor tab.
    ReopenClosedTab,
    /// Cycles keyboard focus to the active workspace panel.
    ToggleRightDock,
    /// Toggles the zero-overhead `320px` Perf HUD overlay.
    TogglePerfHud,
    /// Sorts selected (or current) lines in ascending order.
    SortLinesAsc,
    /// Sorts selected (or current) lines in descending order.
    SortLinesDesc,
    /// Trims trailing spaces and tabs across the active document.
    TrimTrailingWhitespace,
    /// Ensures the active non-empty document ends with a trailing newline.
    EnsureFinalNewline,
    /// Wraps the active selection in parentheses `(...)`.
    SurroundParens,
    /// Wraps the active selection in double quotes `"..."`.
    SurroundQuotes,
    /// Wraps the active selection in backticks `` `...` ``.
    SurroundBackticks,
    /// Joins selected lines (or current + next line) into one line.
    JoinLines,
    /// Toggles selection (or word under caret) between uppercase and lowercase.
    ToggleCase,
    /// Duplicates the active partial selection inline or the covered line block below.
    DuplicateLine,
    /// Moves the active line or selected line block up by one line.
    MoveLineUp,
    /// Moves the active line or selected line block down by one line.
    MoveLineDown,
    /// Progressively expands the active selection by word, string, delimiter, block, line, and document.
    ExtendSelection,
    /// Unwinds the most recent smart selection expansion step.
    ShrinkSelection,
    /// Toggles line comments for the active line or selection.
    ToggleLineComment,
    /// Toggles block comments around the active selection.
    ToggleBlockComment,
    /// Folds all foldable regions in the active editor.
    FoldAll,
    /// Unfolds all collapsed regions in the active editor.
    UnfoldAll,
    /// Folds regions at nesting depth 2 and deeper.
    FoldLevel2,
    /// Toggles inline/gutter Git Blame annotations.
    ToggleGitBlame,
    /// Opens Git Log pre-filtered to the active file's repository-relative path.
    GitShowFileHistory,
    /// Opens the compact branch picker to compare the active file against a branch.
    GitCompareWithBranch,
    /// Opens the centered `Stash Changes…` modal dialog.
    GitStashChanges,
    /// Pops `stash@{0}` safely in the background with Toast feedback.
    GitPopLatestStash,
    /// Opens the centered `Unstash Changes…` modal dialog listing saved stashes.
    GitUnstashChanges,
    /// Jumps the terminal viewport to the previous `OSC 133` prompt mark.
    TerminalPrevPrompt,
    /// Jumps the terminal viewport to the next `OSC 133` prompt mark.
    TerminalNextPrompt,
    /// Jumps the editor caret to the next highlighted diagnostic (`F2`).
    NextDiagnostic,
    /// Jumps the editor caret to the previous highlighted diagnostic (`Shift+F2`).
    PrevDiagnostic,
    /// Jumps the editor caret to the matching bracket (`Ctrl+Shift+M`).
    JumpToMatchingBracket,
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
    category_key: &'static str,
    keywords: &'static str,
    action: QuickOpenAction,
}

/// Materialized command palette entry whose `shortcut` badge comes from the bundled Windows keymap asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaletteCommand {
    pub(crate) id: &'static str,
    pub(crate) title_key: &'static str,
    pub(crate) category_key: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) keywords: &'static str,
    pub(crate) action: QuickOpenAction,
}

/// One ranked command match with localized title/category and UTF-8 byte highlight positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandMatch {
    pub(crate) command: &'static PaletteCommand,
    pub(crate) title: String,
    pub(crate) category: String,
    pub(crate) score: i32,
    pub(crate) match_positions: Vec<usize>,
}

const fn def(
    id: &'static str,
    title_key: &'static str,
    category_key: &'static str,
    keywords: &'static str,
    action: QuickOpenAction,
) -> CommandEntryDef {
    CommandEntryDef {
        id,
        title_key,
        category_key,
        keywords,
        action,
    }
}

/// Single authoritative command list; shortcuts are joined dynamically from the bundled Windows keymap asset.
const COMMAND_DEFS: &[CommandEntryDef] = &[
    def("quickopen.files", "cmd-quickopen-files", "cmd-cat-nav", "open file quick", QuickOpenAction::SwitchMode(QuickOpenMode::Files)),
    def("quickopen.goto_line", "cmd-quickopen-goto-line", "cmd-cat-nav", "goto line col jump", QuickOpenAction::SwitchMode(QuickOpenMode::GoToLine)),
    def("quickopen.symbols", "cmd-quickopen-symbols", "cmd-cat-nav", "symbol outline go to", QuickOpenAction::SwitchMode(QuickOpenMode::Symbols)),
    def("nav.back", "km-act-nav-back", "cmd-cat-nav", "navigate back history previous", QuickOpenAction::Command(Command::TabHistoryBack)),
    def("nav.forward", "km-act-nav-forward", "cmd-cat-nav", "navigate forward history next", QuickOpenAction::Command(Command::TabHistoryForward)),
    def("search.workspace", "cmd-search-workspace", "cmd-cat-search", "find search workspace global", QuickOpenAction::Command(Command::FocusSearch)),
    def("editor.find", "cmd-editor-find", "cmd-cat-edit", "find file local", QuickOpenAction::OpenFindInFile),
    def("editor.replace", "cmd-editor-replace", "cmd-cat-edit", "replace find substitute", QuickOpenAction::OpenReplaceInFile),
    def("lsp.goto_definition", "cmd-lsp-goto-definition", "cmd-cat-lang", "lsp definition goto", QuickOpenAction::GoToDefinition),
    def("lsp.completion", "cmd-lsp-completion", "cmd-cat-lang", "lsp completion suggest intellisense", QuickOpenAction::LspCompletion),
    def("lsp.hover", "cmd-lsp-hover", "cmd-cat-lang", "lsp hover doc documentation", QuickOpenAction::LspHover),
    def("lsp.references", "cmd-lsp-references", "cmd-cat-lang", "lsp references usages find", QuickOpenAction::LspReferences),
    def("lsp.rename_preview", "cmd-lsp-rename-preview", "cmd-cat-lang", "lsp rename refactor preview", QuickOpenAction::LspRenamePreview),
    def("lsp.format_document", "cmd-lsp-format-document", "cmd-cat-lang", "lsp format document prettify", QuickOpenAction::LspFormatDocument),
    def("lsp.code_actions", "cmd-lsp-code-actions", "cmd-cat-lang", "lsp code action quick fix lightbulb", QuickOpenAction::LspCodeActions),
    def("lsp.workspace_symbols", "cmd-lsp-workspace-symbols", "cmd-cat-lang", "lsp workspace symbol search jump", QuickOpenAction::LspWorkspaceSymbols),
    def("lsp.signature_help", "cmd-lsp-signature-help", "cmd-cat-lang", "lsp signature help params", QuickOpenAction::LspSignatureHelp),
    def("file.save", "cmd-file-save-active", "cmd-cat-file", "save write file", QuickOpenAction::Command(Command::SaveActive)),
    def("file.new", "cmd-file-new", "cmd-cat-file", "new file create", QuickOpenAction::Command(Command::NewFile)),
    def("file.new_folder", "cmd-file-new-folder", "cmd-cat-file", "new folder dir directory", QuickOpenAction::Command(Command::NewFolder)),
    def("file.new_tab", "cmd-file-new-tab", "cmd-cat-file", "new tab untitled", QuickOpenAction::Command(Command::NewTab)),
    def("file.close_tab", "cmd-file-close-active-tab", "cmd-cat-file", "close tab", QuickOpenAction::CloseActiveTab),
    def("file.reopen_closed_tab", "cmd-file-reopen-closed-tab", "cmd-cat-file", "reopen restore closed tab undo", QuickOpenAction::ReopenClosedTab),
    def("editor.undo", "cmd-edit-undo", "cmd-cat-edit", "undo revert", QuickOpenAction::Undo),
    def("editor.redo", "cmd-edit-redo", "cmd-cat-edit", "redo", QuickOpenAction::Redo),
    def("editor.split", "cmd-view-split-editor", "cmd-cat-view", "split editor pane", QuickOpenAction::Command(Command::SplitEditor)),
    def("view.move_to_opposite_group", "cmd-view-move-to-opposite-group", "cmd-cat-view", "move tab opposite other split group pane", QuickOpenAction::Command(Command::MoveTabToOtherPane)),
    def("view.focus_other_split_group", "cmd-view-focus-other-group", "cmd-cat-view", "focus other next split group pane", QuickOpenAction::Command(Command::FocusNextPane)),
    def("editor.toggle_preview", "cmd-editor-toggle-preview", "cmd-cat-view", "preview markdown image hex csv", QuickOpenAction::Command(Command::TogglePreview)),
    def("editor.close_preview", "cmd-editor-close-preview", "cmd-cat-view", "close preview", QuickOpenAction::Command(Command::ClosePreview)),
    def("view.toggle_left_dock", "cmd-view-toggle-left-dock", "cmd-cat-view", "sidebar left dock toggle explorer", QuickOpenAction::Command(Command::ToggleLeftDock)),
    def("view.toggle_right_dock", "cmd-view-toggle-right-dock", "cmd-cat-view", "right dock outline toggle", QuickOpenAction::ToggleRightDock),
    def("view.toggle_bottom_dock", "cmd-view-toggle-bottom-dock", "cmd-cat-view", "bottom panel drawer terminal toggle", QuickOpenAction::Command(Command::ToggleBottomDock)),
    def("view.settings", "cmd-view-settings", "cmd-cat-view", "settings preferences config", QuickOpenAction::Command(Command::ToggleSettings)),
    def("view.word_wrap", "cmd-view-word-wrap", "cmd-cat-editor", "word wrap line", QuickOpenAction::Command(Command::SettingsToggleWordWrap)),
    def("view.line_numbers", "cmd-view-line-numbers", "cmd-cat-editor", "line numbers gutter", QuickOpenAction::Command(Command::SettingsToggleLineNumbers)),
    def("view.auto_save", "cmd-view-auto-save", "cmd-cat-editor", "auto save", QuickOpenAction::Command(Command::SettingsToggleAutoSave)),
    def("view.font_inc", "cmd-view-font-inc", "cmd-cat-appearance", "font zoom in larger", QuickOpenAction::Command(Command::SettingsFontSizeInc)),
    def("view.font_dec", "cmd-view-font-dec", "cmd-cat-appearance", "font zoom out smaller", QuickOpenAction::Command(Command::SettingsFontSizeDec)),
    def("theme.dark", "cmd-theme-switch-dark", "cmd-cat-appearance", "theme dark appearance", QuickOpenAction::SetThemeDark),
    def("theme.light", "cmd-theme-switch-light", "cmd-cat-appearance", "theme light appearance", QuickOpenAction::SetThemeLight),
    def("explorer.refresh", "cmd-explorer-refresh", "cmd-cat-file", "refresh reload explorer workspace", QuickOpenAction::Command(Command::RefreshExplorer)),
    def("explorer.collapse_all", "cmd-explorer-collapse-all", "cmd-cat-file", "collapse folders tree", QuickOpenAction::Command(Command::CollapseAllDirs)),
    def("explorer.locate_active", "cmd-explorer-locate-active", "cmd-cat-nav", "reveal locate active file", QuickOpenAction::Command(Command::LocateActiveFile)),
    def("explorer.toggle_ignored", "cmd-explorer-toggle-ignored", "cmd-cat-file", "gitignore ignored hidden files", QuickOpenAction::Command(Command::ToggleIgnoredFiles)),
    def("git.commit", "cmd-git-commit", "cmd-cat-git", "git commit stage", QuickOpenAction::Command(Command::OpenCommit)),
    def("git.update", "cmd-git-update", "cmd-cat-git", "git pull update project", QuickOpenAction::Command(Command::UpdateProject)),
    def("git.push", "cmd-git-push", "cmd-cat-git", "git push branch", QuickOpenAction::Command(Command::PushCurrentBranch)),
    def("git.branches", "cmd-git-branches", "cmd-cat-git", "git branch checkout", QuickOpenAction::Command(Command::ToggleBranchPopup)),
    def("git.log", "cmd-git-log", "cmd-cat-git", "git log history graph", QuickOpenAction::Command(Command::OpenGitLog)),
    def("git.file_history", "cmd-git-file-history", "cmd-cat-git", "git log file history commits", QuickOpenAction::GitShowFileHistory),
    def("git.compare_branch", "cmd-git-compare-branch", "cmd-cat-git", "git compare diff branch ref worktree", QuickOpenAction::GitCompareWithBranch),
    def("git.console", "cmd-git-console", "cmd-cat-git", "git console output", QuickOpenAction::Command(Command::GitConsole)),
    def("git.stash_changes", "cmd-git-stash-changes", "cmd-cat-git", "git stash changes save wip untracked", QuickOpenAction::GitStashChanges),
    def("git.stash_pop_latest", "cmd-git-stash-pop-latest", "cmd-cat-git", "git stash pop latest unstash apply", QuickOpenAction::GitPopLatestStash),
    def("git.unstash_changes", "cmd-git-unstash-changes", "cmd-cat-git", "git unstash stash list apply pop drop", QuickOpenAction::GitUnstashChanges),
    def("terminal.focus", "cmd-terminal-focus", "cmd-cat-terminal", "terminal focus shell", QuickOpenAction::Command(Command::FocusTerminal)),
    def("terminal.new", "cmd-terminal-new", "cmd-cat-terminal", "terminal new shell create", QuickOpenAction::Command(Command::NewTerminal)),
    def("terminal.close", "cmd-terminal-close", "cmd-cat-terminal", "terminal close kill", QuickOpenAction::Command(Command::CloseTerminal)),
    def("terminal.prev_prompt", "cmd-terminal-prev-prompt", "cmd-cat-terminal", "terminal prompt previous jump osc133", QuickOpenAction::TerminalPrevPrompt),
    def("terminal.next_prompt", "cmd-terminal-next-prompt", "cmd-cat-terminal", "terminal prompt next jump osc133", QuickOpenAction::TerminalNextPrompt),
    def("problems.current", "cmd-problems-current", "cmd-cat-lang", "problems diagnostics errors current", QuickOpenAction::Command(Command::ProblemsCurrent)),
    def("problems.project", "cmd-problems-project", "cmd-cat-lang", "problems diagnostics errors workspace project", QuickOpenAction::Command(Command::ProblemsProject)),
    def("lsp.next_diagnostic", "cmd-lsp-next-diagnostic", "cmd-cat-nav", "next error warning diagnostic problem highlight f2", QuickOpenAction::NextDiagnostic),
    def("lsp.prev_diagnostic", "cmd-lsp-prev-diagnostic", "cmd-cat-nav", "previous prev error warning diagnostic problem highlight shift f2", QuickOpenAction::PrevDiagnostic),
    def("editor.focus", "cmd-editor-focus", "cmd-cat-nav", "focus editor", QuickOpenAction::Command(Command::FocusEditor)),
    def("editor.sort_asc", "cmd-edit-sort-asc", "cmd-cat-edit", "sort lines ascending alphabetical", QuickOpenAction::SortLinesAsc),
    def("editor.sort_desc", "cmd-edit-sort-desc", "cmd-cat-edit", "sort lines descending reverse", QuickOpenAction::SortLinesDesc),
    def("editor.trim_whitespace", "cmd-edit-trim-whitespace", "cmd-cat-edit", "trim trailing whitespace spaces", QuickOpenAction::TrimTrailingWhitespace),
    def("editor.final_newline", "cmd-edit-final-newline", "cmd-cat-edit", "ensure final newline eof", QuickOpenAction::EnsureFinalNewline),
    def("editor.surround_parens", "cmd-edit-surround-parens", "cmd-cat-edit", "surround wrap parentheses", QuickOpenAction::SurroundParens),
    def("editor.surround_quotes", "cmd-edit-surround-quotes", "cmd-cat-edit", "surround wrap double quotes", QuickOpenAction::SurroundQuotes),
    def("editor.surround_backticks", "cmd-edit-surround-backticks", "cmd-cat-edit", "surround wrap backticks code", QuickOpenAction::SurroundBackticks),
    def("editor.join_lines", "cmd-edit-join-lines", "cmd-cat-edit", "join merge lines", QuickOpenAction::JoinLines),
    def("editor.toggle_case", "cmd-edit-toggle-case", "cmd-cat-edit", "toggle case upper lower", QuickOpenAction::ToggleCase),
    def("editor.duplicate_line", "cmd-edit-duplicate-line", "cmd-cat-edit", "duplicate copy clone line selection", QuickOpenAction::DuplicateLine),
    def("editor.move_line_up", "cmd-edit-move-line-up", "cmd-cat-edit", "move swap line up", QuickOpenAction::MoveLineUp),
    def("editor.move_line_down", "cmd-edit-move-line-down", "cmd-cat-edit", "move swap line down", QuickOpenAction::MoveLineDown),
    def("editor.extend_selection", "km-act-extend-selection", "cmd-cat-edit", "extend expand smart selection word block", QuickOpenAction::ExtendSelection),
    def("editor.shrink_selection", "km-act-shrink-selection", "cmd-cat-edit", "shrink contract smart selection undo", QuickOpenAction::ShrinkSelection),
    def("editor.toggle_line_comment", "cmd-edit-line-comment", "cmd-cat-edit", "comment line toggle", QuickOpenAction::ToggleLineComment),
    def("editor.toggle_block_comment", "cmd-edit-block-comment", "cmd-cat-edit", "comment block toggle", QuickOpenAction::ToggleBlockComment),
    def("editor.fold_all", "cmd-edit-fold-all", "cmd-cat-edit", "fold collapse all regions", QuickOpenAction::FoldAll),
    def("editor.unfold_all", "cmd-edit-unfold-all", "cmd-cat-edit", "unfold expand all regions", QuickOpenAction::UnfoldAll),
    def("editor.fold_level_2", "cmd-edit-fold-level-2", "cmd-cat-edit", "fold level 2 depth", QuickOpenAction::FoldLevel2),
    def("editor.goto_matching_bracket", "km-act-goto-matching-bracket", "cmd-cat-edit", "jump match bracket brace paren pair", QuickOpenAction::JumpToMatchingBracket),
    def("git.toggle_blame", "cmd-git-toggle-blame", "cmd-cat-git", "git blame inline annotate gutter", QuickOpenAction::ToggleGitBlame),
    def("dev.toggle_perf_hud", "cmd-dev-toggle-perf-hud", "cmd-cat-dev", "perf hud profiler telemetry fps", QuickOpenAction::TogglePerfHud),
];

/// Maps the UI `KeymapPreset` enum to `kode_core::keymap::KeymapPresetId`.
#[must_use]
pub(crate) const fn core_preset_id(preset: KeymapPreset) -> kode_core::keymap::KeymapPresetId {
    match preset {
        KeymapPreset::IntelliJIdea => kode_core::keymap::KeymapPresetId::IntelliJIdea,
        KeymapPreset::VsCode => kode_core::keymap::KeymapPresetId::VsCode,
        KeymapPreset::Eclipse => kode_core::keymap::KeymapPresetId::Eclipse,
    }
}

/// Maps a Command Palette entry ID to the canonical action ID in `kode_core::keymap::presets`.
const fn preset_action_for_command(command_id: &str) -> Option<&'static str> {
    match command_id.as_bytes() {
        b"quickopen.files" => Some("workbench.quickOpen"),
        b"quickopen.actions" => Some("workbench.commandPalette"),
        b"quickopen.goto_line" => Some("editor.gotoLine"),
        b"quickopen.symbols" => Some("editor.gotoSymbol"),
        b"search.everywhere" => Some("workbench.searchEverywhere"),
        b"search.workspace" => Some("search.findInFiles"),
        b"editor.find" => Some("find.open"),
        b"editor.replace" => Some("find.replace"),
        b"lsp.goto_definition" => Some("lsp.gotoDefinition"),
        b"lsp.completion" => Some("lsp.triggerCompletion"),
        b"lsp.hover" => Some("lsp.hover"),
        b"lsp.references" => Some("lsp.findReferences"),
        b"lsp.rename_preview" => Some("lsp.rename"),
        b"lsp.format_document" => Some("editor.formatDocument"),
        b"file.save" => Some("file.save"),
        b"file.close_tab" => Some("view.closeTab"),
        b"file.reopen_closed_tab" => Some("view.reopenClosedTab"),
        b"editor.undo" => Some("editor.undo"),
        b"editor.redo" => Some("editor.redo"),
        b"editor.duplicate_line" => Some("editor.duplicateLine"),
        b"editor.join_lines" => Some("editor.joinLines"),
        b"editor.toggle_case" => Some("editor.toggleCase"),
        b"editor.move_line_up" => Some("editor.moveLineUp"),
        b"editor.move_line_down" => Some("editor.moveLineDown"),
        b"editor.extend_selection" => Some("editor.extendSelection"),
        b"editor.shrink_selection" => Some("editor.shrinkSelection"),
        b"editor.toggle_line_comment" => Some("editor.lineComment"),
        b"editor.toggle_block_comment" => Some("editor.blockComment"),
        b"editor.goto_matching_bracket" => Some("editor.gotoMatchingBracket"),
        b"view.settings" => Some("settings.open"),
        b"view.toggle_left_dock" => Some("view.toggleProject"),
        b"view.toggle_bottom_dock" => Some("view.toggleTerminal"),
        b"git.commit" => Some("git.openCommit"),
        b"git.update" => Some("git.pull"),
        b"git.push" => Some("git.push"),
        b"git.branches" => Some("git.openBranchesPopup"),
        b"git.log" => Some("view.toggleGitLog"),
        b"git.toggle_blame" => Some("git.toggleBlame"),
        b"terminal.focus" => Some("view.toggleTerminal"),
        _ => None,
    }
}

/// Resolves the live shortcut badge for `command_id` under `preset` (classic IDE / `VS Code` / `Eclipse`).
///
/// For `IntelliJIdea`, falls back to the bundled Windows keymap asset when no preset binding overrides it so
/// all legacy palette entries stay synchronized with a single source of truth.
#[must_use]
pub(crate) fn preset_shortcut_for_command(preset: KeymapPreset, command_id: &str) -> String {
    if let Some(action_id) = preset_action_for_command(command_id) {
        let bindings = kode_core::keymap::preset_bindings(core_preset_id(preset));
        let found = bindings
            .iter()
            .find(|b| !b.negated && b.action == action_id)
            .or_else(|| {
                (action_id == "file.save")
                    .then(|| bindings.iter().find(|b| !b.negated && b.action == "file.saveAll"))
                    .flatten()
            });
        if let Some(binding) = found {
            return kode_core::keymap::format_chord(&binding.chord);
        }
    }
    if preset == KeymapPreset::IntelliJIdea {
        return effective_shortcut_for_command(command_id)
            .unwrap_or("")
            .to_owned();
    }
    String::new()
}

/// Builds Command Palette items using live shortcuts from `preset` and user overrides.
#[must_use]
pub(crate) fn build_command_items(
    query: &str,
    limit: usize,
    preset: KeymapPreset,
    overrides: &[(String, String)],
) -> Vec<super::QuickOpenItem> {
    filter_commands(query, limit)
        .into_iter()
        .map(|m| {
            let badge = overrides
                .iter()
                .find(|(id, _)| id == m.command.id)
                .map(|(_, chord)| chord.clone())
                .unwrap_or_else(|| preset_shortcut_for_command(preset, m.command.id));
            super::QuickOpenItem {
                title: m.title,
                subtitle: m.category,
                badge,
                icon: crate::icons::KodeIcon::Keyboard.source(),
                match_positions: m.match_positions,
                kind: super::QuickOpenItemKind::Command {
                    id: m.command.id,
                    action: m.command.action,
                },
            }
        })
        .collect()
}

/// Returns all palette commands with shortcut badges resolved live from the bundled Windows keymap asset.
pub(crate) fn resolved_commands() -> &'static [PaletteCommand] {
    static RESOLVED: OnceLock<Vec<PaletteCommand>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| {
            COMMAND_DEFS
                .iter()
                .map(|entry| PaletteCommand {
                    id: entry.id,
                    title_key: entry.title_key,
                    category_key: entry.category_key,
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
            fallback_title: crate::workbench_app::i18n::tr(entry.title_key),
            category_key: entry.category_key.to_owned(),
            fallback_category: crate::workbench_app::i18n::tr(entry.category_key),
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
                title: crate::workbench_app::i18n::tr(command.title_key),
                category: crate::workbench_app::i18n::tr(command.category_key),
                score: 0,
                match_positions: Vec::new(),
            })
            .collect();
    }

    let mut ranked = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let title = crate::workbench_app::i18n::tr(command.title_key);
        let category = crate::workbench_app::i18n::tr(command.category_key);
        if let Some((score, positions)) = fuzzy_match_text(&title, trimmed) {
            ranked.push((score + 100, index, title, category, positions));
            continue;
        }
        let category_score = fuzzy_match_text(&category, trimmed).map(|(s, _)| s);
        let keyword_score = fuzzy_match_text(command.keywords, trimmed).map(|(s, _)| s - 20);
        let id_score = fuzzy_match_text(command.id, trimmed).map(|(s, _)| s - 40);
        let best_aux = category_score
            .into_iter()
            .chain(keyword_score)
            .chain(id_score)
            .max();
        if let Some(score) = best_aux {
            ranked.push((score, index, title, category, Vec::new()));
        }
    }

    ranked.sort_by(|left, right| match right.0.cmp(&left.0) {
        Ordering::Equal => left.1.cmp(&right.1),
        other => other,
    });
    ranked.truncate(limit);
    ranked
        .into_iter()
        .map(|(score, index, title, category, match_positions)| CommandMatch {
            command: &commands[index],
            title,
            category,
            score,
            match_positions,
        })
        .collect()
}

#[cfg(test)]
#[path = "commands_catalog_tests.rs"]
mod tests;
