// @author kongweiguang
#![deny(unsafe_code)]

//! Authoritative keymap presets: classic desktop IDE (sole default), `VS Code`, and `Eclipse`.

use super::{BindingSource, KeyBinding, KeymapPresetId, parse_chord};
use crate::commands::WhenExpr;

/// Returns the binding table for the selected built-in preset.
#[must_use]
pub fn preset_bindings(preset: KeymapPresetId) -> Vec<KeyBinding> {
    match preset {
        KeymapPresetId::IntelliJIdea => intellij_idea_preset(),
        KeymapPresetId::VsCode => vscode_preset(),
        KeymapPresetId::Eclipse => eclipse_preset(),
    }
}

fn bind(chord: &str, action: &str, when: Option<&str>) -> Option<KeyBinding> {
    let parsed_chord = parse_chord(chord)?;
    let parsed_when = match when {
        Some(expr) => Some(WhenExpr::parse(expr).ok()?),
        None => None,
    };
    Some(KeyBinding {
        chord: parsed_chord,
        action: action.to_owned(),
        when: parsed_when,
        source: BindingSource::Preset,
        negated: false,
    })
}

fn build(specs: &[(&str, &str, Option<&str>)]) -> Vec<KeyBinding> {
    specs
        .iter()
        .filter_map(|&(chord, action, when)| bind(chord, action, when))
        .collect()
}

/// Canonical default Windows desktop IDE preset (zero hard conflicts).
#[must_use]
pub fn intellij_idea_preset() -> Vec<KeyBinding> {
    build(DEFAULT_PRESET_SPECS)
}

const DEFAULT_PRESET_SPECS: &[(&str, &str, Option<&str>)] = &[
        // Navigation
        ("Double Shift", "workbench.searchEverywhere", None),
        ("Ctrl+Shift+N", "workbench.quickOpen", None),
        ("Ctrl+Shift+A", "workbench.commandPalette", None),
        ("Ctrl+Alt+S", "settings.open", None),
        ("Ctrl+E", "workbench.recentFiles", None),
        ("Ctrl+Shift+E", "workbench.recentLocations", None),
        ("Ctrl+G", "editor.gotoLine", Some("editorTextFocus || inHexViewer")),
        ("Ctrl+F12", "editor.gotoSymbol", Some("editorTextFocus")),
        ("Ctrl+Alt+Shift+N", "workbench.gotoWorkspaceSymbol", None),
        ("Ctrl+Alt+Left", "workbench.navBack", None),
        ("Ctrl+Alt+Right", "workbench.navForward", None),
        ("F11", "editor.toggleBookmark", Some("editorTextFocus")),
        ("Shift+F11", "editor.showBookmarks", None),
        ("Alt+Home", "workbench.focusBreadcrumbs", None),
        // Tool Windows
        ("Alt+1", "view.toggleProject", None),
        ("Alt+0", "view.toggleCommit", None),
        ("Ctrl+Shift+F", "search.findInFiles", None),
        ("Ctrl+Shift+R", "search.replaceInFiles", None),
        ("Alt+9", "view.toggleGitLog", None),
        ("Alt+F12", "view.toggleTerminal", None),
        ("Alt+6", "view.toggleProblems", None),
        ("Alt+7", "view.toggleOutline", None),
        ("Shift+Esc", "view.hideActiveToolWindow", None),
        ("Ctrl+Shift+F12", "view.hideAllToolWindows", None),
        ("Ctrl+F4", "view.closeTab", None),
        // Editor (scoped Ctrl+D / Alt+Left / Alt+Right avoid any conflict)
        ("Ctrl+Z", "editor.undo", Some("editorTextFocus")),
        ("Ctrl+Shift+Z", "editor.redo", Some("editorTextFocus")),
        ("Ctrl+Y", "editor.deleteLine", Some("editorTextFocus")),
        ("Ctrl+D", "editor.duplicateLine", Some("editorTextFocus")),
        ("Ctrl+Shift+J", "editor.joinLines", Some("editorTextFocus")),
        ("Ctrl+Shift+U", "editor.toggleCase", Some("editorTextFocus")),
        ("Ctrl+W", "editor.extendSelection", Some("editorTextFocus")),
        ("Ctrl+Shift+W", "editor.shrinkSelection", Some("editorTextFocus")),
        ("Alt+J", "editor.selectNextOccurrence", Some("editorTextFocus")),
        ("Alt+Shift+J", "editor.unselectOccurrence", Some("editorHasMultipleSelections")),
        ("Ctrl+Alt+Shift+J", "editor.selectAllOccurrences", Some("editorTextFocus")),
        ("Alt+Shift+Up", "editor.moveLineUp", Some("editorTextFocus")),
        ("Alt+Shift+Down", "editor.moveLineDown", Some("editorTextFocus")),
        ("Ctrl+/", "editor.lineComment", Some("editorTextFocus")),
        ("Ctrl+Shift+/", "editor.blockComment", Some("editorTextFocus")),
        ("Ctrl+Alt+L", "editor.formatDocument", Some("editorTextFocus")),
        ("Shift+Alt+F", "editor.formatDocument", Some("editorTextFocus")),
        ("Ctrl+Shift+-", "editor.collapseFold", Some("editorTextFocus")),
        ("Ctrl+Shift+=", "editor.expandFold", Some("editorTextFocus")),
        ("Ctrl+Shift+[", "editor.foldAll", Some("editorTextFocus")),
        ("Ctrl+Shift+]", "editor.unfoldAll", Some("editorTextFocus")),
        ("Ctrl+Shift+M", "editor.gotoMatchingBracket", Some("editorTextFocus")),
        ("Alt+Z", "editor.toggleWordWrap", Some("editorTextFocus")),
        ("Ctrl+F", "find.open", Some("editorTextFocus")),
        ("Ctrl+R", "find.replace", Some("editorTextFocus")),
        ("F3", "find.next", Some("editorTextFocus || findWidgetVisible")),
        ("Shift+F3", "find.prev", Some("editorTextFocus || findWidgetVisible")),
        ("Ctrl+S", "file.saveAll", None),
        // LSP & Refactoring
        ("Ctrl+B", "lsp.gotoDefinition", Some("editorTextFocus")),
        ("F12", "lsp.gotoDefinition", Some("editorTextFocus")),
        ("Alt+F7", "lsp.findReferences", Some("editorTextFocus")),
        ("Ctrl+Alt+B", "lsp.gotoImplementation", Some("editorTextFocus")),
        ("Ctrl+Space", "lsp.triggerCompletion", Some("editorTextFocus")),
        ("Ctrl+Q", "lsp.hover", Some("editorTextFocus")),
        ("Ctrl+P", "lsp.signatureHelp", Some("editorTextFocus")),
        ("Alt+Enter", "lsp.codeAction", Some("editorTextFocus")),
        ("Shift+F6", "lsp.rename", Some("editorTextFocus")),
        ("Shift+F6", "file.rename", Some("projectFocus")),
        ("F2", "lsp.nextDiagnostic", Some("editorTextFocus")),
        ("Shift+F2", "lsp.prevDiagnostic", Some("editorTextFocus")),
        // Git & Diff
        ("Ctrl+K", "git.openCommit", None),
        ("Ctrl+Alt+K", "git.commitAndPush", Some("isGitRepo")),
        ("Ctrl+Shift+K", "git.push", Some("isGitRepo")),
        ("Ctrl+T", "git.pull", Some("isGitRepo")),
        ("Ctrl+D", "git.showDiff", Some("gitLogFocus || commitPanelFocus")),
        ("Ctrl+Alt+Z", "git.rollback", Some("isGitRepo")),
        ("F7", "git.nextHunk", Some("inDiffView")),
        ("Shift+F7", "git.prevHunk", Some("inDiffView")),
        ("Alt+Left", "git.prevChangedFile", Some("inDiffView")),
        ("Alt+Right", "git.nextChangedFile", Some("inDiffView")),
        ("Alt+Left", "view.prevTab", Some("!inDiffView")),
        ("Alt+Right", "view.nextTab", Some("!inDiffView")),
        ("F4", "workbench.jumpToSource", None),
        ("Ctrl+Shift+`", "git.openBranchesPopup", Some("isGitRepo")),
        ("Ctrl+Alt+Shift+A", "git.toggleBlame", Some("editorTextFocus && isGitRepo")),
        // Explorer & Terminal
        ("Alt+Insert", "file.new", Some("projectFocus")),
        ("Ctrl+Shift+T", "terminal.new", Some("terminalFocus")),
        ("Ctrl+Shift+W", "terminal.close", Some("terminalFocus")),
        // Chord binding example for user-extensible 2-step workflow
        ("Ctrl+K Ctrl+S", "settings.openKeymaps", None),
    ];

/// Optional VS Code preset (zero hard conflicts).
#[must_use]
pub fn vscode_preset() -> Vec<KeyBinding> {
    build(&[
        ("Ctrl+P", "workbench.quickOpen", None),
        ("Ctrl+Shift+P", "workbench.commandPalette", None),
        ("F1", "workbench.commandPalette", None),
        ("Ctrl+,", "settings.open", None),
        ("Ctrl+Shift+O", "editor.gotoSymbol", Some("editorTextFocus")),
        ("Ctrl+T", "workbench.gotoWorkspaceSymbol", None),
        ("Ctrl+G", "editor.gotoLine", Some("editorTextFocus || inHexViewer")),
        ("Ctrl+Shift+F", "search.findInFiles", None),
        ("F12", "lsp.gotoDefinition", Some("editorTextFocus")),
        ("Shift+F12", "lsp.findReferences", Some("editorTextFocus")),
        ("F2", "lsp.rename", Some("editorTextFocus")),
        ("Shift+Alt+F", "editor.formatDocument", Some("editorTextFocus")),
        ("Ctrl+Shift+K", "editor.deleteLine", Some("editorTextFocus")),
        ("Shift+Alt+Down", "editor.duplicateLine", Some("editorTextFocus")),
        ("Ctrl+E", "workbench.recentFiles", None),
        ("Ctrl+W", "view.closeTab", None),
        ("Ctrl+S", "file.save", None),
        ("Ctrl+Z", "editor.undo", Some("editorTextFocus")),
        ("Ctrl+Shift+Z", "editor.redo", Some("editorTextFocus")),
        ("Ctrl+/", "editor.lineComment", Some("editorTextFocus")),
        ("Ctrl+K Ctrl+S", "settings.openKeymaps", None),
    ])
}

/// Optional Eclipse preset (zero hard conflicts).
#[must_use]
pub fn eclipse_preset() -> Vec<KeyBinding> {
    build(&[
        ("Ctrl+Shift+R", "workbench.quickOpen", None),
        ("Ctrl+3", "workbench.commandPalette", None),
        ("Ctrl+,", "settings.open", None),
        ("Ctrl+O", "editor.gotoSymbol", Some("editorTextFocus")),
        ("Ctrl+Shift+T", "workbench.gotoWorkspaceSymbol", None),
        ("Ctrl+L", "editor.gotoLine", Some("editorTextFocus || inHexViewer")),
        ("Ctrl+H", "search.findInFiles", None),
        ("F3", "lsp.gotoDefinition", Some("editorTextFocus")),
        ("Ctrl+Shift+G", "lsp.findReferences", Some("editorTextFocus")),
        ("Alt+Shift+R", "lsp.rename", Some("editorTextFocus")),
        ("Ctrl+Shift+F", "editor.formatDocument", Some("editorTextFocus")),
        ("Ctrl+D", "editor.deleteLine", Some("editorTextFocus")),
        ("Ctrl+Alt+Down", "editor.duplicateLine", Some("editorTextFocus")),
        ("Ctrl+E", "workbench.recentFiles", None),
        ("Ctrl+W", "view.closeTab", None),
        ("Ctrl+S", "file.save", None),
        ("Ctrl+Z", "editor.undo", Some("editorTextFocus")),
        ("Ctrl+Y", "editor.redo", Some("editorTextFocus")),
        ("Ctrl+/", "editor.lineComment", Some("editorTextFocus")),
    ])
}
