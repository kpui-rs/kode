// @author kongweiguang
#![deny(unsafe_code)]

//! Unified preset- and override-aware keymap resolver for live workbench dispatch.
//!
//! All shortcut lookup flows through [`resolve_chord`] and [`resolve_key_event`] so switching
//! between the default desktop IDE, `VS Code`, and `Eclipse` presets or recording a custom user override
//! immediately changes real keyboard dispatch instead of only updating Settings labels.

use kode_core::keymap::{KeyBinding, KeyStroke, format_chord, parse_chord, preset_bindings};

use crate::workbench_app::messages::Command;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::RecordedBinding;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::quick_open::commands_catalog::{core_preset_id, preset_shortcut_for_command};

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;
const MOD_META: u16 = 8;

/// Focus context used to disambiguate scoped chords such as `Ctrl+D` or `Shift+F6`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FocusScope {
    #[default]
    Global,
    Editor,
    Project,
    Commit,
    GitLog,
    Diff,
    Terminal,
    FindWidget,
    HexViewer,
}

/// High-level workbench action produced when a key chord matches a preset or user override.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedKeyAction {
    QuickOpen(QuickOpenMode),
    Command(Command),
    ToggleLeftDock,
    ToggleRightDock,
    ToggleBottomDock,
    ToggleSettings,
    CloseActiveTab,
    ReopenClosedTab,
    DeleteLine,
    DuplicateLine,
    JoinLines,
    ToggleCase,
    ExtendSelection,
    ShrinkSelection,
    FormatDocument,
    Rename,
    GotoDefinition,
    FindReferences,
    ToggleLineComment,
    ToggleBlockComment,
    SelectNextOccurrence,
    SelectAllOccurrences,
    Save,
    SaveAll,
    Undo,
    Redo,
    Find,
    Replace,
    FindInFiles,
    ReplaceInFiles,
    GotoLine,
    GotoSymbol,
    WorkspaceSymbol,
    Hover,
    SignatureHelp,
    CodeAction,
    NextDiagnostic,
    PrevDiagnostic,
    OpenCommit,
    GitLog,
    GitBranches,
    GitPush,
    GitPull,
    ToggleBlame,
    HideActiveToolWindow,
    HideAllToolWindows,
    CoreAction(String),
}

/// Resolves a chord string under `preset`, user `overrides`, and `focus_scope`.
///
/// Precedence strictly matches `effective_bindings_for_preset`:
/// 1. A user override bound to `chord` wins immediately.
/// 2. Any preset binding whose action was remapped away by a user override is suppressed so the
///    old chord stops firing after rebinding.
/// 3. Preset bindings (including VS Code workbench augmentations for sidebar/terminal/multi-cursor)
///    are filtered by `focus_scope`.
#[must_use]
pub(crate) fn resolve_chord(
    preset: KeymapPreset,
    overrides: &[RecordedBinding],
    focus_scope: FocusScope,
    chord: &str,
) -> Option<ResolvedKeyAction> {
    let target = parse_chord(chord)?;
    resolve_parsed_chord(preset, overrides, focus_scope, &target)
}

/// Converts a Win32 key-down event into a canonical chord string and resolves it.
#[must_use]
pub(crate) fn resolve_key_event(
    preset: KeymapPreset,
    overrides: &[RecordedBinding],
    focus_scope: FocusScope,
    virtual_key: u32,
    modifiers: u16,
) -> Option<ResolvedKeyAction> {
    let chord_text = format_win32_chord(virtual_key, modifiers)?;
    resolve_chord(preset, overrides, focus_scope, &chord_text)
}

/// Maps a Win32 virtual key and modifier bitmask to canonical chord text.
#[must_use]
pub(crate) fn format_win32_chord(virtual_key: u32, modifiers: u16) -> Option<String> {
    if matches!(virtual_key, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
        return None;
    }
    let key = match virtual_key {
        0x30..=0x39 | 0x41..=0x5A => (virtual_key as u8 as char).to_string(),
        0x70..=0x7B => format!("F{}", virtual_key - 0x6F),
        0x20 => "Space".to_owned(),
        0x08 => "Backspace".to_owned(),
        0x2E => "Delete".to_owned(),
        0x09 => "Tab".to_owned(),
        0x1B => "Esc".to_owned(),
        0x0D => "Enter".to_owned(),
        0xBC => ",".to_owned(),
        0xBE => ".".to_owned(),
        0xBF => "/".to_owned(),
        0xBD => "-".to_owned(),
        0xBB => "=".to_owned(),
        0xC0 => "`".to_owned(),
        0x25 => "Left".to_owned(),
        0x26 => "Up".to_owned(),
        0x27 => "Right".to_owned(),
        0x28 => "Down".to_owned(),
        _ => return None,
    };
    let mut parts = Vec::with_capacity(5);
    if modifiers & MOD_CONTROL != 0 {
        parts.push("Ctrl");
    }
    if modifiers & MOD_ALT != 0 {
        parts.push("Alt");
    }
    if modifiers & MOD_SHIFT != 0 {
        parts.push("Shift");
    }
    if modifiers & MOD_META != 0 {
        parts.push("Meta");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// Returns the effective chord string displayed for `action_id`, honoring user overrides first.
#[must_use]
pub(crate) fn effective_chord_label(
    preset: KeymapPreset,
    overrides: &[RecordedBinding],
    action_id: &str,
) -> String {
    let canonical = canonical_action_id(action_id);
    if let Some(binding) = overrides
        .iter()
        .find(|b| canonical_action_id(&b.action_id) == canonical)
    {
        return binding.chord.clone();
    }
    let from_catalog = preset_shortcut_for_command(preset, action_id);
    if !from_catalog.is_empty() {
        return from_catalog;
    }
    augmented_preset_bindings(preset)
        .into_iter()
        .find(|b| !b.negated && canonical_action_id(&b.action) == canonical)
        .map_or_else(String::new, |b| format_chord(&b.chord))
}

/// Normalizes Settings/catalog command IDs and `kode_core` preset IDs to one shared ID.
#[must_use]
pub(crate) fn canonical_action_id(id: &str) -> &str {
    match id {
        "search.everywhere" => "workbench.searchEverywhere",
        "quickopen.actions" => "workbench.commandPalette",
        "quickopen.files" => "workbench.quickOpen",
        "quickopen.goto_line" => "editor.gotoLine",
        "quickopen.symbols" => "editor.gotoSymbol",
        "search.workspace" => "search.findInFiles",
        "editor.find" => "find.open",
        "editor.replace" => "find.replace",
        "editor.delete_line" => "editor.deleteLine",
        "editor.duplicate_line" => "editor.duplicateLine",
        "editor.join_lines" => "editor.joinLines",
        "editor.toggle_case" => "editor.toggleCase",
        "editor.extend_selection" => "editor.extendSelection",
        "editor.shrink_selection" => "editor.shrinkSelection",
        "editor.toggle_line_comment" => "editor.lineComment",
        "editor.toggle_block_comment" => "editor.blockComment",
        "editor.select_next_occurrence" => "editor.selectNextOccurrence",
        "editor.select_all_occurrences" => "editor.selectAllOccurrences",
        "editor.goto_matching_bracket" => "editor.gotoMatchingBracket",
        "lsp.goto_definition" => "lsp.gotoDefinition",
        "lsp.completion" => "lsp.triggerCompletion",
        "lsp.references" => "lsp.findReferences",
        "lsp.rename_preview" => "lsp.rename",
        "lsp.format_document" => "editor.formatDocument",
        "lsp.code_actions" => "lsp.codeAction",
        "lsp.signature_help" => "lsp.signatureHelp",
        "view.settings" => "settings.open",
        "file.close_tab" => "view.closeTab",
        "file.reopen_closed_tab" => "view.reopenClosedTab",
        "view.toggle_left_dock" => "view.toggleProject",
        "view.toggle_right_dock" => "view.toggleOutline",
        "view.toggle_bottom_dock" => "view.toggleTerminal",
        "git.log" => "view.toggleGitLog",
        "git.commit" => "git.openCommit",
        "git.branches" => "git.openBranchesPopup",
        "git.toggle_blame" => "git.toggleBlame",
        "git.update" => "git.pull",
        other => other,
    }
}

/// Converts a canonical or legacy action ID into the typed workbench dispatch action.
#[must_use]
pub(crate) fn action_for_id(id: &str) -> ResolvedKeyAction {
    match canonical_action_id(id) {
        "workbench.searchEverywhere" => ResolvedKeyAction::QuickOpen(QuickOpenMode::Files),
        "workbench.commandPalette" => ResolvedKeyAction::QuickOpen(QuickOpenMode::Commands),
        "workbench.quickOpen" => ResolvedKeyAction::QuickOpen(QuickOpenMode::Files),
        "editor.gotoLine" => ResolvedKeyAction::GotoLine,
        "editor.gotoSymbol" => ResolvedKeyAction::GotoSymbol,
        "workbench.gotoWorkspaceSymbol" => ResolvedKeyAction::WorkspaceSymbol,
        "settings.open" => ResolvedKeyAction::ToggleSettings,
        "view.closeTab" => ResolvedKeyAction::CloseActiveTab,
        "view.reopenClosedTab" => ResolvedKeyAction::ReopenClosedTab,
        "view.toggleProject" => ResolvedKeyAction::ToggleLeftDock,
        "view.toggleOutline" => ResolvedKeyAction::ToggleRightDock,
        "view.toggleTerminal" => ResolvedKeyAction::ToggleBottomDock,
        "view.toggleGitLog" => ResolvedKeyAction::GitLog,
        "view.hideActiveToolWindow" => ResolvedKeyAction::HideActiveToolWindow,
        "view.hideAllToolWindows" => ResolvedKeyAction::HideAllToolWindows,
        "editor.deleteLine" => ResolvedKeyAction::DeleteLine,
        "editor.duplicateLine" => ResolvedKeyAction::DuplicateLine,
        "editor.joinLines" => ResolvedKeyAction::JoinLines,
        "editor.toggleCase" => ResolvedKeyAction::ToggleCase,
        "editor.extendSelection" => ResolvedKeyAction::ExtendSelection,
        "editor.shrinkSelection" => ResolvedKeyAction::ShrinkSelection,
        "editor.formatDocument" => ResolvedKeyAction::FormatDocument,
        "editor.lineComment" => ResolvedKeyAction::ToggleLineComment,
        "editor.blockComment" => ResolvedKeyAction::ToggleBlockComment,
        "editor.selectNextOccurrence" => ResolvedKeyAction::SelectNextOccurrence,
        "editor.selectAllOccurrences" => ResolvedKeyAction::SelectAllOccurrences,
        "editor.undo" => ResolvedKeyAction::Undo,
        "editor.redo" => ResolvedKeyAction::Redo,
        "find.open" => ResolvedKeyAction::Find,
        "find.replace" => ResolvedKeyAction::Replace,
        "search.findInFiles" => ResolvedKeyAction::FindInFiles,
        "search.replaceInFiles" => ResolvedKeyAction::ReplaceInFiles,
        "file.save" => ResolvedKeyAction::Save,
        "file.saveAll" => ResolvedKeyAction::SaveAll,
        "lsp.gotoDefinition" => ResolvedKeyAction::GotoDefinition,
        "lsp.findReferences" => ResolvedKeyAction::FindReferences,
        "lsp.rename" => ResolvedKeyAction::Rename,
        "lsp.hover" => ResolvedKeyAction::Hover,
        "lsp.signatureHelp" => ResolvedKeyAction::SignatureHelp,
        "lsp.codeAction" => ResolvedKeyAction::CodeAction,
        "lsp.nextDiagnostic" => ResolvedKeyAction::NextDiagnostic,
        "lsp.prevDiagnostic" => ResolvedKeyAction::PrevDiagnostic,
        "git.openCommit" => ResolvedKeyAction::OpenCommit,
        "git.openBranchesPopup" => ResolvedKeyAction::GitBranches,
        "git.push" => ResolvedKeyAction::GitPush,
        "git.pull" => ResolvedKeyAction::GitPull,
        "git.toggleBlame" => ResolvedKeyAction::ToggleBlame,
        "file.new" => ResolvedKeyAction::Command(Command::NewFile),
        "file.new_tab" => ResolvedKeyAction::Command(Command::NewTab),
        other => ResolvedKeyAction::CoreAction(other.to_owned()),
    }
}

fn resolve_parsed_chord(
    preset: KeymapPreset,
    overrides: &[RecordedBinding],
    focus_scope: FocusScope,
    target: &[KeyStroke],
) -> Option<ResolvedKeyAction> {
    // 1. User overrides win unconditionally when chord matches and optional `when` allows.
    for binding in overrides {
        if let Some(parsed) = parse_chord(&binding.chord)
            && parsed.as_slice() == target
            && when_matches_scope(&binding.when, focus_scope)
        {
            return Some(action_for_id(&binding.action_id));
        }
    }
    // 2. Collect overridden canonical action IDs so remapped preset chords stop firing.
    let overridden_actions: Vec<&str> = overrides
        .iter()
        .map(|binding| canonical_action_id(&binding.action_id))
        .collect();
    // 3. Match effective preset bindings filtered by focus scope.
    let bindings = augmented_preset_bindings(preset);
    bindings.into_iter().find_map(|binding| {
        if binding.negated || binding.chord.as_slice() != target {
            return None;
        }
        let canonical = canonical_action_id(&binding.action);
        if overridden_actions.contains(&canonical) {
            return None;
        }
        let when_str = binding
            .when
            .as_ref()
            .map_or_else(String::new, kode_core::commands::WhenExpr::format_canonical);
        when_matches_scope(&when_str, focus_scope).then(|| action_for_id(&binding.action))
    })
}

/// Returns preset bindings augmented with essential VS Code / Eclipse desktop ergonomics.
///
/// `kode_core::keymap::presets::vscode_preset` is outside DD-16's file lock; adding missing
/// everyday chords here guarantees complete preset parity for sidebar, terminal, comment,
/// multi-cursor, and find/replace without crossing crate boundaries.
fn augmented_preset_bindings(preset: KeymapPreset) -> Vec<KeyBinding> {
    let mut bindings = preset_bindings(core_preset_id(preset));
    let extras: &[(&str, &str, Option<&str>)] = match preset {
        KeymapPreset::VsCode => &[
            ("Ctrl+B", "view.toggleProject", None),
            ("Ctrl+`", "view.toggleTerminal", None),
            ("Ctrl+F", "find.open", Some("editorTextFocus")),
            ("Ctrl+H", "find.replace", Some("editorTextFocus")),
            ("Ctrl+Shift+H", "search.replaceInFiles", None),
            ("Ctrl+D", "editor.selectNextOccurrence", Some("editorTextFocus")),
            ("Ctrl+Shift+L", "editor.selectAllOccurrences", Some("editorTextFocus")),
            ("Ctrl+Shift+/", "editor.blockComment", Some("editorTextFocus")),
            ("Ctrl+Space", "lsp.triggerCompletion", Some("editorTextFocus")),
            ("Ctrl+Shift+S", "file.saveAll", None),
            ("Ctrl+Shift+T", "view.reopenClosedTab", None),
            ("Alt+Left", "view.prevTab", Some("!inDiffView")),
            ("Alt+Right", "view.nextTab", Some("!inDiffView")),
        ],
        KeymapPreset::IntelliJIdea => &[
            ("Ctrl+B", "lsp.gotoDefinition", Some("editorTextFocus")),
            ("Ctrl+Shift+S", "file.saveAll", None),
            ("Ctrl+Shift+T", "view.reopenClosedTab", None),
        ],
        KeymapPreset::Eclipse => &[
            ("Ctrl+F", "find.open", Some("editorTextFocus")),
            ("Ctrl+Shift+/", "editor.blockComment", Some("editorTextFocus")),
            ("Ctrl+Shift+S", "file.saveAll", None),
        ],
    };
    for &(chord_str, action, when_str) in extras {
        let Some(chord) = parse_chord(chord_str) else {
            continue;
        };
        let exists = bindings
            .iter()
            .any(|b| !b.negated && b.action == action && b.chord == chord);
        if exists {
            continue;
        }
        let when = when_str.and_then(|expr| kode_core::commands::WhenExpr::parse(expr).ok());
        bindings.push(KeyBinding {
            chord,
            action: action.to_owned(),
            when,
            source: kode_core::keymap::BindingSource::Preset,
            negated: false,
        });
    }
    bindings
}

/// Evaluates lightweight focus-scope predicates without allocating a full context service.
fn when_matches_scope(when: &str, scope: FocusScope) -> bool {
    let trimmed = when.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed.split("||").any(|branch| {
        branch.trim().split("&&").all(|atom| {
            let token = atom.trim();
            let (negated, key) = token.strip_prefix('!').map_or((false, token), |rest| (true, rest.trim()));
            let active = match key {
                "editorTextFocus" => scope == FocusScope::Editor,
                "projectFocus" => scope == FocusScope::Project,
                "commitPanelFocus" => scope == FocusScope::Commit,
                "gitLogFocus" => scope == FocusScope::GitLog,
                "inDiffView" => scope == FocusScope::Diff,
                "findWidgetVisible" => scope == FocusScope::FindWidget,
                "inHexViewer" => scope == FocusScope::HexViewer,
                "terminalFocus" => scope == FocusScope::Terminal,
                // Repository and multi-selection guards stay permissive for lookup tables.
                "isGitRepo" | "editorHasMultipleSelections" => true,
                _ => true,
            };
            if negated { !active } else { active }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_switching_changes_real_shortcut_resolution() {
        let none = &[];
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, none, FocusScope::Editor, "Ctrl+P"),
            Some(ResolvedKeyAction::QuickOpen(QuickOpenMode::Files))
        );
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, none, FocusScope::Editor, "Ctrl+P"),
            Some(ResolvedKeyAction::SignatureHelp)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, none, FocusScope::Editor, "Ctrl+Shift+N"),
            Some(ResolvedKeyAction::QuickOpen(QuickOpenMode::Files))
        );
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, none, FocusScope::Editor, "Ctrl+Shift+K"),
            Some(ResolvedKeyAction::DeleteLine)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, none, FocusScope::Editor, "Ctrl+Y"),
            Some(ResolvedKeyAction::DeleteLine)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, none, FocusScope::Editor, "Ctrl+D"),
            Some(ResolvedKeyAction::SelectNextOccurrence)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, none, FocusScope::Editor, "Ctrl+D"),
            Some(ResolvedKeyAction::DuplicateLine)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, none, FocusScope::Editor, "Ctrl+B"),
            Some(ResolvedKeyAction::ToggleLeftDock)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, none, FocusScope::Global, "Ctrl+`"),
            Some(ResolvedKeyAction::ToggleBottomDock)
        );
    }

    #[test]
    fn custom_override_wins_and_suppresses_old_preset_chord() {
        let overrides = vec![RecordedBinding {
            action_id: "lsp.format_document".to_owned(),
            chord: "Ctrl+Alt+F".to_owned(),
            when: String::new(),
        }];
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, &overrides, FocusScope::Editor, "Ctrl+Alt+F"),
            Some(ResolvedKeyAction::FormatDocument)
        );
        assert_eq!(
            resolve_chord(KeymapPreset::IntelliJIdea, &overrides, FocusScope::Editor, "Ctrl+Alt+L"),
            None
        );
        assert_eq!(
            resolve_chord(KeymapPreset::VsCode, &overrides, FocusScope::Editor, "Shift+Alt+F"),
            None
        );
    }

    #[test]
    fn save_all_action_and_ctrl_shift_s_stay_distinct_from_single_save() {
        assert_eq!(action_for_id("file.save"), ResolvedKeyAction::Save);
        assert_eq!(action_for_id("file.saveAll"), ResolvedKeyAction::SaveAll);
        for preset in [
            KeymapPreset::IntelliJIdea,
            KeymapPreset::VsCode,
            KeymapPreset::Eclipse,
        ] {
            assert_eq!(
                resolve_chord(preset, &[], FocusScope::Editor, "Ctrl+Shift+S"),
                Some(ResolvedKeyAction::SaveAll)
            );
        }
    }
}
