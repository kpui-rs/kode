// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit menu-bar state and lossless integer routing for its lightweight commands.

/// One of the seven fixed top-level menus, with an index shared by the bar and its dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopLevelMenu {
    File,
    Edit,
    View,
    Navigate,
    Git,
    Tools,
    Help,
}

impl TopLevelMenu {
    /// Lists menus in their stable topbar order.
    pub(crate) const ALL: [Self; 7] = [
        Self::File,
        Self::Edit,
        Self::View,
        Self::Navigate,
        Self::Git,
        Self::Tools,
        Self::Help,
    ];

    /// Returns this menu's compact display and route index.
    pub(crate) const fn index(self) -> u8 {
        match self {
            Self::File => 0,
            Self::Edit => 1,
            Self::View => 2,
            Self::Navigate => 3,
            Self::Git => 4,
            Self::Tools => 5,
            Self::Help => 6,
        }
    }

    /// Decodes a top-level index while rejecting invalid route payloads.
    pub(crate) const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::File),
            1 => Some(Self::Edit),
            2 => Some(Self::View),
            3 => Some(Self::Navigate),
            4 => Some(Self::Git),
            5 => Some(Self::Tools),
            6 => Some(Self::Help),
            _ => None,
        }
    }

    /// Returns the Fluent key for this menu's visible label.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::File => "menubar-top-file",
            Self::Edit => "menubar-top-edit",
            Self::View => "menubar-top-view",
            Self::Navigate => "menubar-top-navigate",
            Self::Git => "menubar-top-git",
            Self::Tools => "menubar-top-tools",
            Self::Help => "menubar-top-help",
        }
    }
}

/// Open state remembers the selected dropdown and whether the narrow-window overflow is visible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MenuBarState {
    pub(crate) expanded: bool,
    pub(crate) active_menu_index: u8,
    pub(crate) overflow_open: bool,
}

impl MenuBarState {
    /// Opens on File, or collapses the complete menu bar when it is already open.
    pub(crate) fn toggle(&mut self) {
        if self.expanded {
            self.close();
        } else {
            self.expanded = true;
            self.active_menu_index = 0;
            self.overflow_open = false;
        }
    }

    /// Selects a top-level menu and leaves the expanding bar open.
    pub(crate) fn select(&mut self, index: u8) {
        if TopLevelMenu::from_index(index).is_some() {
            self.expanded = true;
            self.active_menu_index = index;
            self.overflow_open = false;
        }
    }

    /// Opens or closes the list of menu labels hidden by the current viewport width.
    pub(crate) fn toggle_overflow(&mut self) {
        if self.expanded {
            self.overflow_open = !self.overflow_open;
        }
    }

    /// Collapses the bar and clears its transient overflow surface.
    pub(crate) fn close(&mut self) {
        self.expanded = false;
        self.overflow_open = false;
    }
}

/// A top-level selection, overflow toggle, or concrete command exposed by the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuBarAction {
    SelectTopLevel(u8),
    ToggleOverflow,
    Undo,
    Redo,
    SaveAll,
    Find,
    Replace,
    FormatDocument,
    GoToDefinition,
    About,
}

impl MenuBarAction {
    /// Packs each menu action into an integer-only route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::SelectTopLevel(index) => index as u64,
            Self::ToggleOverflow => 7,
            Self::Undo => 8,
            Self::Redo => 9,
            Self::SaveAll => 10,
            Self::Find => 11,
            Self::Replace => 12,
            Self::FormatDocument => 13,
            Self::GoToDefinition => 14,
            Self::About => 15,
        }
    }

    /// Decodes known route payloads without aliasing invalid input to an action.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0..=6 => Some(Self::SelectTopLevel(raw as u8)),
            7 => Some(Self::ToggleOverflow),
            8 => Some(Self::Undo),
            9 => Some(Self::Redo),
            10 => Some(Self::SaveAll),
            11 => Some(Self::Find),
            12 => Some(Self::Replace),
            13 => Some(Self::FormatDocument),
            14 => Some(Self::GoToDefinition),
            15 => Some(Self::About),
            _ => None,
        }
    }

    /// Indicates actions that preserve the open menu surface for another pointer interaction.
    pub(crate) const fn is_menu_state_action(self) -> bool {
        matches!(self, Self::SelectTopLevel(_) | Self::ToggleOverflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens the File menu by default and closes both bar and overflow in one transition.
    #[test]
    fn toggle_opens_file_then_closes_cleanly() {
        let mut state = MenuBarState::default();
        state.toggle();
        assert!(state.expanded);
        assert_eq!(state.active_menu_index, TopLevelMenu::File.index());
        state.toggle_overflow();
        state.toggle();
        assert!(!state.expanded);
        assert!(!state.overflow_open);
    }

    /// Selecting any valid top-level menu closes an open overflow list without collapsing the bar.
    #[test]
    fn selection_switches_menu_and_closes_overflow() {
        let mut state = MenuBarState::default();
        state.toggle();
        state.toggle_overflow();
        state.select(TopLevelMenu::Git.index());
        assert!(state.expanded);
        assert_eq!(state.active_menu_index, TopLevelMenu::Git.index());
        assert!(!state.overflow_open);
        state.select(99);
        assert_eq!(state.active_menu_index, TopLevelMenu::Git.index());
    }

    /// Keeps route payload encoding injective across all menu state and command actions.
    #[test]
    fn menu_action_payloads_round_trip() {
        for index in 0..7 {
            let action = MenuBarAction::SelectTopLevel(index);
            assert_eq!(MenuBarAction::from_raw(action.raw()), Some(action));
        }
        for action in [
            MenuBarAction::ToggleOverflow,
            MenuBarAction::Undo,
            MenuBarAction::Redo,
            MenuBarAction::SaveAll,
            MenuBarAction::Find,
            MenuBarAction::Replace,
            MenuBarAction::FormatDocument,
            MenuBarAction::GoToDefinition,
            MenuBarAction::About,
        ] {
            assert_eq!(MenuBarAction::from_raw(action.raw()), Some(action));
        }
        assert_eq!(MenuBarAction::from_raw(99), None);
    }
}
