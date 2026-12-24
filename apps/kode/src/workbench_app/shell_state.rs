// @author kongweiguang

//! Persistent v7 shell presentation state and non-destructive dock transitions.

mod drawer;
mod panel;
mod path;

pub(crate) use self::drawer::{DrawerMode, drawer_mode};
pub(crate) use self::panel::{
    CommitGroup, DockArea, DockState, PanelId, PanelPlacement, StripeZone,
};
pub(crate) use self::path::PathInterner;

use super::theme::UiTheme;

/// Mutable presentation state only; domain sessions remain in `KodeWorkbench`.
#[derive(Clone, Debug)]
pub(crate) struct ShellState {
    pub(crate) theme: UiTheme,
    pub(crate) placements: [PanelPlacement; 11],
    pub(crate) left: DockState,
    pub(crate) right: DockState,
    pub(crate) bottom: DockState,
    pub(crate) settings_open: bool,
    pub(crate) settings_category: usize,
    pub(crate) overflow_zone: Option<StripeZone>,
    pub(crate) search_query: String,
    pub(crate) search_case_sensitive: bool,
    pub(crate) search_whole_word: bool,
    pub(crate) search_regex: bool,
    pub(crate) commit_message: String,
    pub(crate) commit_group: CommitGroup,
    pub(crate) git_console: bool,
    pub(crate) problems_project: bool,
    pub(crate) notice: Option<String>,
}

impl Default for ShellState {
    /// Creates the exact v7 default: Project left, Outline right, Git bottom, both latter closed.
    fn default() -> Self {
        let placements = std::array::from_fn(|index| {
            let panel = PanelId::ALL[index];
            PanelPlacement {
                zone: panel.default_zone(),
                hidden: panel == PanelId::Preview,
            }
        });
        Self {
            theme: UiTheme::Dark,
            placements,
            left: DockState {
                open: true,
                active: PanelId::Project,
            },
            right: DockState {
                open: false,
                active: PanelId::Outline,
            },
            bottom: DockState {
                open: false,
                active: PanelId::Git,
            },
            settings_open: false,
            settings_category: 0,
            overflow_zone: None,
            search_query: String::new(),
            search_case_sensitive: false,
            search_whole_word: false,
            search_regex: false,
            commit_message: String::new(),
            commit_group: CommitGroup::Status,
            git_console: false,
            problems_project: false,
            notice: None,
        }
    }
}

impl ShellState {
    /// Returns one panel's current placement.
    pub(crate) const fn placement(&self, panel: PanelId) -> PanelPlacement {
        self.placements[panel.raw() as usize]
    }

    /// Returns one dock without exposing mutable aliases to emission code.
    pub(crate) const fn dock(&self, area: DockArea) -> DockState {
        match area {
            DockArea::Left => self.left,
            DockArea::Right => self.right,
            DockArea::Bottom => self.bottom,
        }
    }

    /// Returns whether a tool is active in its current dock.
    pub(crate) fn is_active(&self, panel: PanelId) -> bool {
        let placement = self.placement(panel);
        !placement.hidden
            && self.dock(placement.zone.dock_area()).open
            && self.dock(placement.zone.dock_area()).active == panel
    }

    /// Toggles a tool, collapsing its active dock or opening the newly selected tool.
    pub(crate) fn toggle_panel(&mut self, panel: PanelId) {
        let area = self.placement(panel).zone.dock_area();
        self.placements[panel.raw() as usize].hidden = false;
        let dock = self.dock(area);
        let next = DockState {
            open: !(dock.open && dock.active == panel),
            active: panel,
        };
        self.set_dock(area, next);
        self.overflow_zone = None;
    }

    /// Restores and activates a tool from an overflow menu without touching domain sessions.
    pub(crate) fn activate_panel(&mut self, panel: PanelId) {
        let area = self.placement(panel).zone.dock_area();
        self.placements[panel.raw() as usize].hidden = false;
        self.set_dock(
            area,
            DockState {
                open: true,
                active: panel,
            },
        );
        self.overflow_zone = None;
    }

    /// Hides only the stripe button and reconciles the affected dock's active tool.
    pub(crate) fn hide_panel(&mut self, panel: PanelId) {
        self.placements[panel.raw() as usize].hidden = true;
        let area = self.placement(panel).zone.dock_area();
        self.reconcile_dock(area);
        self.overflow_zone = None;
    }

    /// Restores a hidden stripe button while preserving its dock's current open state.
    pub(crate) fn restore_panel(&mut self, panel: PanelId) {
        self.placements[panel.raw() as usize].hidden = false;
        self.overflow_zone = None;
    }

    /// Moves a tool between Left, Right, and Bottom docks without unmounting its domain owner.
    pub(crate) fn move_panel(&mut self, panel: PanelId, destination: DockArea) {
        let previous = self.placement(panel).zone.dock_area();
        let zone = match destination {
            DockArea::Left => StripeZone::LeftTop,
            DockArea::Right => StripeZone::RightTop,
            DockArea::Bottom => StripeZone::LeftBottom,
        };
        self.placements[panel.raw() as usize] = PanelPlacement {
            zone,
            hidden: false,
        };
        if previous != destination {
            self.reconcile_dock(previous);
        }
        self.set_dock(
            destination,
            DockState {
                open: true,
                active: panel,
            },
        );
        self.overflow_zone = None;
    }

    /// Returns the current drawer mode for the supplied logical viewport height.
    pub(crate) fn drawer_mode(&self, viewport_height: f32) -> DrawerMode {
        drawer_mode(viewport_height, self.bottom, false)
    }

    /// Mutates one dock through a single ownership edge.
    fn set_dock(&mut self, area: DockArea, next: DockState) {
        match area {
            DockArea::Left => self.left = next,
            DockArea::Right => self.right = next,
            DockArea::Bottom => self.bottom = next,
        }
    }

    /// Chooses a remaining visible tool or closes a dock emptied by hide/move operations.
    fn reconcile_dock(&mut self, area: DockArea) {
        let current = self.dock(area);
        let current_visible = self.placements[current.active.raw() as usize];
        if current_visible.zone.dock_area() == area && !current_visible.hidden {
            return;
        }
        let replacement = PanelId::ALL.into_iter().find(|panel| {
            let placement = self.placement(*panel);
            !placement.hidden && placement.zone.dock_area() == area
        });
        if let Some(active) = replacement {
            self.set_dock(
                area,
                DockState {
                    open: current.open,
                    active,
                },
            );
        } else {
            self.set_dock(
                area,
                DockState {
                    open: false,
                    active: current.active,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_hide_and_move_preserve_presentation_only_state() {
        let mut shell = ShellState::default();
        shell.activate_panel(PanelId::Terminal);
        assert!(shell.bottom.open);
        assert_eq!(shell.bottom.active, PanelId::Terminal);
        shell.move_panel(PanelId::Terminal, DockArea::Right);
        assert!(shell.right.open);
        assert_eq!(shell.right.active, PanelId::Terminal);
        shell.hide_panel(PanelId::Terminal);
        assert!(shell.placement(PanelId::Terminal).hidden);
        shell.restore_panel(PanelId::Terminal);
        assert!(!shell.placement(PanelId::Terminal).hidden);
    }
}
