// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical default Windows desktop IDE keymap backed by the bundled JSONC keymap asset.
//!
//! Keeping the default shortcut table in a single externalized JSONC asset eliminates drift
//! between Command Palette badges, menus, toolbars, and keyboard dispatch.

use std::sync::OnceLock;

use kode_core::workbench::{EffectiveKeymap, KeySequence, TargetOsProfile, parse_keymap_jsonc};

/// Embedded canonical default Windows preset JSONC asset.
const DEFAULT_WINDOWS_KEYMAP_JSONC: &str = include_str!("../../assets/keymaps/idea-windows.jsonc");

/// Logical workbench actions bound by the default Windows keymap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IdeaAction {
    SearchEverywhere,
    QuickOpenFile,
    FindAction,
    Settings,
    ToggleProject,
    ToggleCommit,
    ToggleGit,
    ToggleProblems,
    ToggleOutline,
    ToggleTerminal,
    Commit,
    Push,
    UpdateProject,
    DuplicateLine,
    GoToDeclaration,
    FindUsages,
    Rename,
    DeleteLine,
    JoinLines,
    ToggleCase,
    ExtendSelection,
    ShrinkSelection,
    AddNextOccurrence,
    SelectAllOccurrences,
    CloseActiveTab,
    ReplaceInFile,
    FindInFiles,
    ReplaceInFiles,
    ReformatCode,
    SwitchScheme,
    GoToLine,
    JumpToNavBar,
    HideActiveToolWindow,
    HideAllToolWindows,
}

/// Logical key identifiers independent of OS scan codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IdeaKey {
    DoubleShift,
    Letter(char),
    Digit(u8),
    F(u8),
    Escape,
    Home,
    Backtick,
}

/// Modifier bitflags for keymap matching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct IdeaMods(u8);

impl IdeaMods {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const CTRL: Self = Self(1 << 0);
    pub(crate) const ALT: Self = Self(1 << 1);
    pub(crate) const SHIFT: Self = Self(1 << 2);

    /// Combines two modifier sets.
    pub(crate) const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns modifier bitflags for equality and conflict checks.
    pub(crate) const fn bits(self) -> u8 {
        self.0
    }
}

/// Single key chord in the default Windows keymap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IdeaChord {
    pub(crate) mods: IdeaMods,
    pub(crate) key: IdeaKey,
}

impl IdeaChord {
    /// Creates a new logical chord.
    pub(crate) const fn new(mods: IdeaMods, key: IdeaKey) -> Self {
        Self { mods, key }
    }
}

/// One default action binding with display label derived from the externalized JSONC preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IdeaBinding {
    pub(crate) action: IdeaAction,
    pub(crate) chord: IdeaChord,
    pub(crate) label: &'static str,
}

/// Maps each `IdeaAction` to its canonical command identifier in the bundled Windows keymap asset.
#[must_use]
pub(crate) const fn command_id_for_action(action: IdeaAction) -> &'static str {
    match action {
        IdeaAction::SearchEverywhere => "search.everywhere",
        IdeaAction::QuickOpenFile => "quickopen.files",
        IdeaAction::FindAction => "quickopen.actions",
        IdeaAction::Settings => "view.settings",
        IdeaAction::ToggleProject => "view.toggle_left_dock",
        IdeaAction::ToggleCommit => "git.commit.toggle_panel",
        IdeaAction::ToggleGit => "git.log",
        IdeaAction::ToggleProblems => "problems.current",
        IdeaAction::ToggleOutline => "view.toggle_right_dock",
        IdeaAction::ToggleTerminal => "view.toggle_bottom_dock",
        IdeaAction::Commit => "git.commit",
        IdeaAction::Push => "git.push",
        IdeaAction::UpdateProject => "git.update",
        IdeaAction::DuplicateLine => "editor.duplicate_line",
        IdeaAction::GoToDeclaration => "lsp.goto_definition",
        IdeaAction::FindUsages => "lsp.find_usages",
        IdeaAction::Rename => "lsp.rename",
        IdeaAction::DeleteLine => "editor.delete_line",
        IdeaAction::JoinLines => "editor.join_lines",
        IdeaAction::ToggleCase => "editor.toggle_case",
        IdeaAction::ExtendSelection => "editor.extend_selection",
        IdeaAction::ShrinkSelection => "editor.shrink_selection",
        IdeaAction::AddNextOccurrence => "editor.add_next_occurrence",
        IdeaAction::SelectAllOccurrences => "editor.select_all_occurrences",
        IdeaAction::CloseActiveTab => "file.close_tab",
        IdeaAction::ReplaceInFile => "editor.replace",
        IdeaAction::FindInFiles => "search.workspace",
        IdeaAction::ReplaceInFiles => "search.replace_in_files",
        IdeaAction::ReformatCode => "editor.reformat_code",
        IdeaAction::SwitchScheme => "view.switch_scheme",
        IdeaAction::GoToLine => "quickopen.goto_line",
        IdeaAction::JumpToNavBar => "nav.jump_to_bar",
        IdeaAction::HideActiveToolWindow => "view.hide_active_tool_window",
        IdeaAction::HideAllToolWindows => "view.hide_all_tool_windows",
    }
}

/// Maps a command identifier back to its typed `IdeaAction`, if part of the canonical 31-entry set.
fn action_for_command_id(id: &str) -> Option<IdeaAction> {
    match id {
        "search.everywhere" => Some(IdeaAction::SearchEverywhere),
        "quickopen.files" => Some(IdeaAction::QuickOpenFile),
        "quickopen.actions" => Some(IdeaAction::FindAction),
        "view.settings" => Some(IdeaAction::Settings),
        "view.toggle_left_dock" => Some(IdeaAction::ToggleProject),
        "git.commit.toggle_panel" => Some(IdeaAction::ToggleCommit),
        "git.log" => Some(IdeaAction::ToggleGit),
        "problems.current" => Some(IdeaAction::ToggleProblems),
        "view.toggle_right_dock" => Some(IdeaAction::ToggleOutline),
        "view.toggle_bottom_dock" => Some(IdeaAction::ToggleTerminal),
        "git.commit" => Some(IdeaAction::Commit),
        "git.push" => Some(IdeaAction::Push),
        "git.update" => Some(IdeaAction::UpdateProject),
        "editor.duplicate_line" => Some(IdeaAction::DuplicateLine),
        "lsp.goto_definition" => Some(IdeaAction::GoToDeclaration),
        "lsp.find_usages" => Some(IdeaAction::FindUsages),
        "lsp.rename" => Some(IdeaAction::Rename),
        "editor.delete_line" => Some(IdeaAction::DeleteLine),
        "editor.join_lines" => Some(IdeaAction::JoinLines),
        "editor.toggle_case" => Some(IdeaAction::ToggleCase),
        "editor.extend_selection" => Some(IdeaAction::ExtendSelection),
        "editor.shrink_selection" => Some(IdeaAction::ShrinkSelection),
        "editor.add_next_occurrence" => Some(IdeaAction::AddNextOccurrence),
        "editor.select_all_occurrences" => Some(IdeaAction::SelectAllOccurrences),
        "file.close_tab" => Some(IdeaAction::CloseActiveTab),
        "editor.replace" => Some(IdeaAction::ReplaceInFile),
        "search.workspace" => Some(IdeaAction::FindInFiles),
        "search.replace_in_files" => Some(IdeaAction::ReplaceInFiles),
        "editor.reformat_code" => Some(IdeaAction::ReformatCode),
        "view.switch_scheme" => Some(IdeaAction::SwitchScheme),
        "quickopen.goto_line" => Some(IdeaAction::GoToLine),
        "nav.jump_to_bar" => Some(IdeaAction::JumpToNavBar),
        "view.hide_active_tool_window" => Some(IdeaAction::HideActiveToolWindow),
        "view.hide_all_tool_windows" => Some(IdeaAction::HideAllToolWindows),
        _ => None,
    }
}

/// Converts a single normalized `KeySequence` stroke into an `IdeaChord`.
fn chord_from_sequence(sequence: &KeySequence) -> Option<IdeaChord> {
    let [stroke] = sequence.strokes() else {
        return None;
    };
    let mut mods = IdeaMods::NONE;
    if stroke.control() {
        mods = mods.with(IdeaMods::CTRL);
    }
    if stroke.alt() {
        mods = mods.with(IdeaMods::ALT);
    }
    if stroke.shift() {
        mods = mods.with(IdeaMods::SHIFT);
    }
    let key = match stroke.key() {
        "double-shift" => IdeaKey::DoubleShift,
        "escape" | "esc" => IdeaKey::Escape,
        "home" => IdeaKey::Home,
        "`" => IdeaKey::Backtick,
        other if other.len() == 1 => {
            let ch = other.chars().next()?;
            if ch.is_ascii_alphabetic() {
                IdeaKey::Letter(ch.to_ascii_uppercase())
            } else if let Some(digit) = ch.to_digit(10) {
                IdeaKey::Digit(digit as u8)
            } else {
                return None;
            }
        }
        other if other.starts_with('f') => {
            let num = other.strip_prefix('f')?.parse::<u8>().ok()?;
            if (1..=12).contains(&num) {
                IdeaKey::F(num)
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(IdeaChord::new(mods, key))
}

/// Parses and caches the embedded default Windows keymap preset exactly once.
pub(crate) fn default_effective_keymap() -> &'static EffectiveKeymap {
    static KEYMAP: OnceLock<EffectiveKeymap> = OnceLock::new();
    KEYMAP.get_or_init(|| {
        let entries = parse_keymap_jsonc(DEFAULT_WINDOWS_KEYMAP_JSONC).unwrap_or_default();
        EffectiveKeymap::from_layers(&entries, &[], &[], TargetOsProfile::Windows)
            .unwrap_or_else(|_| EffectiveKeymap::empty(TargetOsProfile::Windows))
    })
}

/// Returns the static display label bound to `command_id` in the bundled Windows keymap asset.
pub(crate) fn effective_shortcut_for_command(command_id: &str) -> Option<&'static str> {
    default_effective_keymap().shortcut_for(command_id)
}

/// Returns all canonical default Windows bindings materialized from the bundled keymap asset.
pub(crate) fn all_bindings() -> &'static [IdeaBinding] {
    static BINDINGS: OnceLock<Vec<IdeaBinding>> = OnceLock::new();
    BINDINGS
        .get_or_init(|| {
            default_effective_keymap()
                .bindings()
                .iter()
                .filter_map(|binding| {
                    let action = action_for_command_id(binding.command())?;
                    let chord = chord_from_sequence(binding.sequence())?;
                    Some(IdeaBinding {
                        action,
                        chord,
                        label: binding.display_label(),
                    })
                })
                .collect()
        })
        .as_slice()
}

/// Looks up the action bound to `chord`.
pub(crate) fn lookup(chord: IdeaChord) -> Option<IdeaAction> {
    all_bindings()
        .iter()
        .find(|binding| binding.chord == chord)
        .map(|binding| binding.action)
}

/// Returns the formatted shortcut label for `action`.
pub(crate) fn shortcut_label(action: IdeaAction) -> Option<&'static str> {
    effective_shortcut_for_command(command_id_for_action(action))
}

/// Returns any duplicate chords colliding inside the default keymap table.
pub(crate) fn conflicts() -> Vec<(IdeaChord, IdeaAction, IdeaAction)> {
    let bindings = all_bindings();
    let mut found = Vec::new();
    for (idx, left) in bindings.iter().enumerate() {
        for right in &bindings[idx + 1..] {
            if left.chord.key == right.chord.key
                && left.chord.mods.bits() == right.chord.mods.bits()
            {
                found.push((left.chord, left.action, right.action));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks every default binding (not only the 30 typed actions) for duplicate chords.
    #[test]
    fn all_default_keybindings_have_unique_chords_and_commands() {
        let keymap = default_effective_keymap();
        assert!(keymap.conflicts().is_empty());
        let mut chords = std::collections::BTreeSet::new();
        let mut commands = std::collections::BTreeSet::new();
        for binding in keymap.bindings() {
            let chord = format!("{:?}", binding.sequence());
            assert!(
                chords.insert(chord.clone()),
                "duplicate default chord {chord}"
            );
            assert!(
                commands.insert(binding.command().to_owned()),
                "duplicate default command {}",
                binding.command()
            );
        }
        assert!(keymap.bindings().len() >= 30);
    }

    /// Verifies the JSONC-loaded default Windows keymap has zero duplicate or prefix conflicts.
    #[test]
    fn default_windows_keymap_is_conflict_free_and_preserves_ctrl_w() {
        assert!(default_effective_keymap().conflicts().is_empty());
        assert!(conflicts().is_empty());
        assert_eq!(all_bindings().len(), 34);
        assert_eq!(
            lookup(IdeaChord::new(IdeaMods::CTRL, IdeaKey::Letter('W'))),
            Some(IdeaAction::ExtendSelection)
        );
        assert_eq!(
            lookup(IdeaChord::new(IdeaMods::CTRL.with(IdeaMods::SHIFT), IdeaKey::Letter('W'))),
            Some(IdeaAction::ShrinkSelection)
        );
        assert_eq!(
            lookup(IdeaChord::new(IdeaMods::CTRL, IdeaKey::F(4))),
            Some(IdeaAction::CloseActiveTab)
        );
        assert_eq!(shortcut_label(IdeaAction::ToggleTerminal), Some("Alt+F12"));
        assert_eq!(
            shortcut_label(IdeaAction::HideAllToolWindows),
            Some("Ctrl+Shift+F12")
        );
        assert_eq!(
            effective_shortcut_for_command("dev.toggle_perf_hud"),
            Some("Ctrl+Shift+Alt+P")
        );
    }
}
