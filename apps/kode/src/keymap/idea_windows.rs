// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical `IntelliJ` IDEA default Windows keymap table for Kode.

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
    ExtendSelection,
    AddNextOccurrence,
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

    /// Returns whether `self` equals `other`.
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
    const fn new(mods: IdeaMods, key: IdeaKey) -> Self {
        Self { mods, key }
    }
}

/// One default action binding with display label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IdeaBinding {
    pub(crate) action: IdeaAction,
    pub(crate) chord: IdeaChord,
    pub(crate) label: &'static str,
}

const C: IdeaMods = IdeaMods::CTRL;
const A: IdeaMods = IdeaMods::ALT;
const S: IdeaMods = IdeaMods::SHIFT;
const CS: IdeaMods = C.with(S);
const CA: IdeaMods = C.with(A);

/// Complete canonical `IntelliJ` IDEA default Windows keymap table.
const BINDINGS: [IdeaBinding; 30] = [
    IdeaBinding {
        action: IdeaAction::SearchEverywhere,
        chord: IdeaChord::new(IdeaMods::NONE, IdeaKey::DoubleShift),
        label: "Double Shift",
    },
    IdeaBinding {
        action: IdeaAction::QuickOpenFile,
        chord: IdeaChord::new(CS, IdeaKey::Letter('N')),
        label: "Ctrl+Shift+N",
    },
    IdeaBinding {
        action: IdeaAction::FindAction,
        chord: IdeaChord::new(CS, IdeaKey::Letter('A')),
        label: "Ctrl+Shift+A",
    },
    IdeaBinding {
        action: IdeaAction::Settings,
        chord: IdeaChord::new(CA, IdeaKey::Letter('S')),
        label: "Ctrl+Alt+S",
    },
    IdeaBinding {
        action: IdeaAction::ToggleProject,
        chord: IdeaChord::new(A, IdeaKey::Digit(1)),
        label: "Alt+1",
    },
    IdeaBinding {
        action: IdeaAction::ToggleCommit,
        chord: IdeaChord::new(A, IdeaKey::Digit(0)),
        label: "Alt+0",
    },
    IdeaBinding {
        action: IdeaAction::ToggleGit,
        chord: IdeaChord::new(A, IdeaKey::Digit(9)),
        label: "Alt+9",
    },
    IdeaBinding {
        action: IdeaAction::ToggleProblems,
        chord: IdeaChord::new(A, IdeaKey::Digit(6)),
        label: "Alt+6",
    },
    IdeaBinding {
        action: IdeaAction::ToggleOutline,
        chord: IdeaChord::new(A, IdeaKey::Digit(7)),
        label: "Alt+7",
    },
    IdeaBinding {
        action: IdeaAction::ToggleTerminal,
        chord: IdeaChord::new(A, IdeaKey::F(12)),
        label: "Alt+F12",
    },
    IdeaBinding {
        action: IdeaAction::Commit,
        chord: IdeaChord::new(C, IdeaKey::Letter('K')),
        label: "Ctrl+K",
    },
    IdeaBinding {
        action: IdeaAction::Push,
        chord: IdeaChord::new(CS, IdeaKey::Letter('K')),
        label: "Ctrl+Shift+K",
    },
    IdeaBinding {
        action: IdeaAction::UpdateProject,
        chord: IdeaChord::new(C, IdeaKey::Letter('T')),
        label: "Ctrl+T",
    },
    IdeaBinding {
        action: IdeaAction::DuplicateLine,
        chord: IdeaChord::new(C, IdeaKey::Letter('D')),
        label: "Ctrl+D",
    },
    IdeaBinding {
        action: IdeaAction::GoToDeclaration,
        chord: IdeaChord::new(C, IdeaKey::Letter('B')),
        label: "Ctrl+B",
    },
    IdeaBinding {
        action: IdeaAction::FindUsages,
        chord: IdeaChord::new(A, IdeaKey::F(7)),
        label: "Alt+F7",
    },
    IdeaBinding {
        action: IdeaAction::Rename,
        chord: IdeaChord::new(S, IdeaKey::F(6)),
        label: "Shift+F6",
    },
    IdeaBinding {
        action: IdeaAction::DeleteLine,
        chord: IdeaChord::new(C, IdeaKey::Letter('Y')),
        label: "Ctrl+Y",
    },
    IdeaBinding {
        action: IdeaAction::ExtendSelection,
        chord: IdeaChord::new(C, IdeaKey::Letter('W')),
        label: "Ctrl+W",
    },
    IdeaBinding {
        action: IdeaAction::AddNextOccurrence,
        chord: IdeaChord::new(A, IdeaKey::Letter('J')),
        label: "Alt+J",
    },
    IdeaBinding {
        action: IdeaAction::CloseActiveTab,
        chord: IdeaChord::new(C, IdeaKey::F(4)),
        label: "Ctrl+F4",
    },
    IdeaBinding {
        action: IdeaAction::ReplaceInFile,
        chord: IdeaChord::new(C, IdeaKey::Letter('R')),
        label: "Ctrl+R",
    },
    IdeaBinding {
        action: IdeaAction::FindInFiles,
        chord: IdeaChord::new(CS, IdeaKey::Letter('F')),
        label: "Ctrl+Shift+F",
    },
    IdeaBinding {
        action: IdeaAction::ReplaceInFiles,
        chord: IdeaChord::new(CS, IdeaKey::Letter('R')),
        label: "Ctrl+Shift+R",
    },
    IdeaBinding {
        action: IdeaAction::ReformatCode,
        chord: IdeaChord::new(CA, IdeaKey::Letter('L')),
        label: "Ctrl+Alt+L",
    },
    IdeaBinding {
        action: IdeaAction::SwitchScheme,
        chord: IdeaChord::new(CS, IdeaKey::Backtick),
        label: "Ctrl+Shift+`",
    },
    IdeaBinding {
        action: IdeaAction::GoToLine,
        chord: IdeaChord::new(C, IdeaKey::Letter('G')),
        label: "Ctrl+G",
    },
    IdeaBinding {
        action: IdeaAction::JumpToNavBar,
        chord: IdeaChord::new(A, IdeaKey::Home),
        label: "Alt+Home",
    },
    IdeaBinding {
        action: IdeaAction::HideActiveToolWindow,
        chord: IdeaChord::new(S, IdeaKey::Escape),
        label: "Shift+Esc",
    },
    IdeaBinding {
        action: IdeaAction::HideAllToolWindows,
        chord: IdeaChord::new(CS, IdeaKey::F(12)),
        label: "Ctrl+Shift+F12",
    },
];

/// Returns all default bindings in canonical order.
pub(crate) const fn all_bindings() -> &'static [IdeaBinding] {
    &BINDINGS
}

/// Looks up the action bound to `chord`.
pub(crate) fn lookup(chord: IdeaChord) -> Option<IdeaAction> {
    BINDINGS
        .iter()
        .find(|binding| binding.chord == chord)
        .map(|binding| binding.action)
}

/// Returns the formatted shortcut label for `action`.
pub(crate) fn shortcut_label(action: IdeaAction) -> Option<&'static str> {
    BINDINGS
        .iter()
        .find(|binding| binding.action == action)
        .map(|binding| binding.label)
}

/// Returns any duplicate chords colliding inside the default keymap table.
pub(crate) fn conflicts() -> Vec<(IdeaChord, IdeaAction, IdeaAction)> {
    let mut found = Vec::new();
    for (idx, left) in BINDINGS.iter().enumerate() {
        for right in &BINDINGS[idx + 1..] {
            if left.chord.key == right.chord.key && left.chord.mods.bits() == right.chord.mods.bits()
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

    /// Verifies the canonical IDEA Windows keymap has zero duplicate chords and keeps Ctrl+W free for selection.
    #[test]
    fn idea_windows_keymap_is_conflict_free_and_preserves_ctrl_w() {
        assert!(conflicts().is_empty());
        assert_eq!(all_bindings().len(), 30);
        assert_eq!(
            lookup(IdeaChord::new(IdeaMods::CTRL, IdeaKey::Letter('W'))),
            Some(IdeaAction::ExtendSelection)
        );
        assert_eq!(
            lookup(IdeaChord::new(IdeaMods::CTRL, IdeaKey::F(4))),
            Some(IdeaAction::CloseActiveTab)
        );
        assert_eq!(shortcut_label(IdeaAction::ToggleTerminal), Some("Alt+F12"));
        assert_eq!(shortcut_label(IdeaAction::HideAllToolWindows), Some("Ctrl+Shift+F12"));
    }
}
