// @author kongweiguang

//! Persistent v7 shell presentation state and non-destructive dock transitions.

mod drawer;
mod menu_bar;
pub(crate) mod overlay_stack;
pub(super) mod overlays;
mod panel; mod path; pub(crate) mod plugins_config;
mod settings; pub(crate) mod statusbar_prefs; pub(super) mod viewport;

pub(crate) use self::overlay_stack::BlockingOverlayKind;
pub(crate) use self::overlays::Wave6ShellState; pub(crate) use self::viewport::{ListViewport, PaneScrollOffsets, ScrollRegion};
pub(crate) use self::settings::{
    ConfirmCloseChoice, DEFAULT_UI_FONT_SIZE_PX, SettingsState, TerminalShellChoice,
    UI_FONT_SIZE_PRESETS, UI_ZOOM_PRESETS, lsp_config,
};
pub(crate) use self::statusbar_prefs::{
    MAX_CODE_FONT_SIZE_PX, MIN_CODE_FONT_SIZE_PX, StatusItemId, StatusbarVisibility,
    code_font_line_height_px, next_code_font_quick_cycle,
};
pub(crate) use self::drawer::{
    DIFF_TOOLBAR_HEIGHT_PX, DrawerMode, EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX,
    EDITOR_SURFACE_PAD_TOP_PX, STATUSBAR_HEIGHT_PX, SideDockVisibility, TABBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX, drawer_mode, effective_side_docks, split_bottom_height,
};
pub(crate) use self::menu_bar::{MenuBarAction, MenuBarState, TopLevelMenu};
pub(crate) use self::panel::{
    CommitActionPrompt, CommitGroup, DockArea, DockState, PanelId, PanelPlacement,
    PendingPushRetry, StripeZone, UpdatePromptState,
};
pub(crate) use self::path::PathInterner;
use std::collections::BTreeSet;

use super::emit::overlays::plugin_consent::PluginGuiState;
use super::emit::project::commit::{composer::CommitComposerState, drawers::CommitDrawersState};
use super::emit::statusbar::{breadcrumbs::BreadcrumbDropdownState, pickers::StatusbarPickerState};
use super::services::{notifications::NotificationStore, output::OutputHub};
use super::theme::UiTheme;

/// Active overlay popup owned by topbar pills, hamburger menu, Explorer overflow, or tab `+N`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PopupKind {
    Menu,
    Project,
    Branch,
    ExplorerMore,
    TabOverflow,
}

/// Active keyboard text sink routed by `WorkbenchApp::on_platform_event`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActiveInput {
    #[default]
    Editor,
    Search,
    Commit,
    Terminal,
    GitLogFilter,
    EditorFind,
    BranchFilter,
    NewBranch,
    SearchInclude,
    SearchExclude,
    SearchReplace,
}

/// Authoritative center card surface owning keyboard input when no modal overlay is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActiveCenterSurface {
    #[default]
    Editor,
    Diff,
    Preview,
}

/// Inputs describing whether Diff or Preview overlays currently occupy the center card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CenterSurfaceInputs {
    pub(crate) diff_active: bool,
    pub(crate) has_preview_snapshot: bool,
}

/// Active inline prompt for creating a file or directory before filesystem mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewEntryPrompt {
    pub(crate) is_dir: bool,
    pub(crate) base_dir: String,
    pub(crate) input: String,
    pub(crate) error: Option<String>,
}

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
    pub(crate) settings: SettingsState,
    pub(crate) preview_active: bool,
    pub(crate) overflow_zone: Option<StripeZone>,
    pub(crate) open_popup: Option<PopupKind>,
    pub(crate) menu_bar: MenuBarState,
    pub(crate) tab_overflow_page: usize,
    pub(crate) active_input: ActiveInput,
    pub(crate) new_entry_prompt: Option<NewEntryPrompt>,
    pub(crate) suppress_ctrl_char: Option<char>,
    pub(crate) held_mods: u16,
    pub(crate) show_ignored_files: bool,
    pub(crate) scale_factor: f64,
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) window_focused: bool,
    /// Last known native maximize state used to swap the caption glyph to Restore.
    pub(crate) window_maximized: bool,
    pub(crate) editor_scroll_line: u64,
    pub(crate) search_query: String,
    pub(crate) search_case_sensitive: bool,
    pub(crate) search_whole_word: bool,
    pub(crate) search_regex: bool,
    pub(crate) commit_message: String,
    pub(crate) commit_composer: CommitComposerState,
    pub(crate) commit_drawers: CommitDrawersState,
    pub(crate) push_preview_open: bool,
    pub(crate) outgoing_push_previews: Vec<kode_git::OutgoingRepoPreview>,
    pub(crate) commit_group: CommitGroup,
    pub(crate) commit_amend: bool,
    pub(crate) commit_collapsed_folders: BTreeSet<String>,
    pub(crate) commit_prompt: Option<CommitActionPrompt>,
    pub(crate) pending_push_retry: Option<PendingPushRetry>,
    pub(crate) commit_warning: Option<String>,
    pub(crate) update_prompt: Option<UpdatePromptState>,
    pub(crate) branch_filter: String,
    pub(crate) new_branch_open: bool,
    pub(crate) new_branch_name: String,
    pub(crate) new_branch_checkout: bool,
    pub(crate) new_branch_error: Option<String>,
    pub(crate) git_console: bool,
    pub(crate) git_tree_collapsed: bool,
    pub(crate) git_details_collapsed: bool,
    pub(crate) git_filter_bar_open: bool,
    pub(crate) git_options_open: bool,
    pub(crate) diff_options_open: bool,
    pub(crate) problems_project: bool,
    pub(crate) notice: Option<String>,
    pub(crate) output_hub: OutputHub,
    pub(crate) notifications: NotificationStore,
    pub(crate) plugin_gui: PluginGuiState,
    pub(crate) statusbar_picker: StatusbarPickerState,
    pub(crate) breadcrumb_dropdown: BreadcrumbDropdownState,
    pub(crate) panel_focus: Option<PanelId>,
    pub(crate) focus_origin: Option<super::input::focus::FocusOrigin>,
    pub(crate) focus_overlay_open: bool,
    pub(crate) branch_flow: crate::workbench_app::controller::git_commit::BranchFlowUi,
    pub(crate) w6: Wave6ShellState,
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
            settings: SettingsState::default(),
            preview_active: false,
            overflow_zone: None,
            open_popup: None,
            menu_bar: MenuBarState::default(),
            tab_overflow_page: 0,
            active_input: ActiveInput::Editor,
            new_entry_prompt: None,
            suppress_ctrl_char: None,
            held_mods: 0,
            show_ignored_files: false,
            scale_factor: 1.0,
            viewport_width: 1280.0,
            viewport_height: 820.0,
            window_focused: true,
            window_maximized: false,
            editor_scroll_line: 0,
            search_query: String::new(),
            search_case_sensitive: false,
            search_whole_word: false,
            search_regex: false,
            commit_message: String::new(),
            commit_composer: CommitComposerState::new(),
            commit_drawers: CommitDrawersState::default(),
            push_preview_open: false,
            outgoing_push_previews: Vec::new(),
            commit_group: CommitGroup::Status,
            commit_amend: false,
            commit_collapsed_folders: BTreeSet::new(),
            commit_prompt: None,
            pending_push_retry: None,
            commit_warning: None,
            update_prompt: None,
            branch_filter: String::new(),
            new_branch_open: false,
            new_branch_name: String::new(),
            new_branch_checkout: true,
            new_branch_error: None,
            git_console: false,
            git_tree_collapsed: false,
            git_details_collapsed: false,
            git_filter_bar_open: true,
            git_options_open: false, diff_options_open: false,
            problems_project: false,
            notice: None,
            output_hub: OutputHub::new_initialized(),
            notifications: NotificationStore::new(),
            plugin_gui: PluginGuiState::reference_default(),
            statusbar_picker: StatusbarPickerState::default(),
            breadcrumb_dropdown: BreadcrumbDropdownState::default(),
            panel_focus: None,
            focus_origin: None,
            focus_overlay_open: false,
            branch_flow: crate::workbench_app::controller::git_commit::BranchFlowUi::default(),
            w6: Wave6ShellState::new(),
        }
    }
}

impl ShellState {
    /// Closes any active popup overlay and resets tab-overflow pagination to page 0.
    pub(crate) fn close_popup(&mut self) {
        self.open_popup = None;
        self.w6.editor_context_menu = None;
        self.tab_overflow_page = 0;
        self.new_branch_open = false;
        self.new_branch_error = None;
        self.branch_flow.prompt = None;
        let saved_input = self.w6.branch_prev_input.take();
        if matches!(self.active_input, ActiveInput::BranchFilter | ActiveInput::NewBranch) {
            self.active_input = saved_input.unwrap_or(ActiveInput::Editor);
        }
    }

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

    /// Three-state stripe rule: closed opens+focuses, open+unfocused focuses, focused closes.
    /// Focus flows through `focus_shell_panel` so mouse clicks match the Alt+number shortcuts.
    pub(crate) fn toggle_panel(&mut self, panel: PanelId) {
        let area = self.placement(panel).zone.dock_area();
        let dock = self.dock(area);
        let focused = super::input::focus::focused_shell_panel(self) == Some(panel);
        let open = !(dock.open && dock.active == panel && focused);
        self.set_dock(
            area,
            DockState {
                open,
                active: panel,
            },
        );
        if open {
            self.placements[panel.raw() as usize].hidden = false;
            super::input::focus::focus_shell_panel(self, panel);
        } else if self.panel_focus == Some(panel) {
            self.panel_focus = None;
        }
        self.overflow_zone = None;
        self.reconcile_active_input();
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
        self.reconcile_active_input();
    }

    /// Hides only the stripe button and reconciles the affected dock's active tool.
    pub(crate) fn hide_panel(&mut self, panel: PanelId) {
        self.placements[panel.raw() as usize].hidden = true;
        let area = self.placement(panel).zone.dock_area();
        self.reconcile_dock(area);
        self.overflow_zone = None;
        self.reconcile_active_input();
    }

    /// Restores a hidden stripe button while preserving its dock's current open state.
    pub(crate) fn restore_panel(&mut self, panel: PanelId) {
        self.placements[panel.raw() as usize].hidden = false;
        self.overflow_zone = None;
        self.reconcile_active_input();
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
        self.reconcile_active_input();
    }

    /// Returns whether a tool panel is both active in its dock and visible at the live viewport.
    pub(crate) fn is_panel_effectively_visible(&self, panel: PanelId, diff_toolbar: bool) -> bool {
        let placement = self.placement(panel);
        if placement.hidden {
            return false;
        }
        let docks = effective_side_docks(
            self.viewport_width,
            SideDockVisibility {
                left: self.left.open,
                right: self.right.open,
            },
        );
        let drawer = self.drawer_mode_with_diff(self.viewport_height, diff_toolbar);
        match placement.zone.dock_area() {
            DockArea::Left => docks.left && self.left.active == panel,
            DockArea::Right => docks.right && self.right.active == panel,
            DockArea::Bottom => drawer != DrawerMode::Hidden && self.bottom.active == panel,
        }
    }

    /// Returns whether the center editor surface is currently visible.
    pub(crate) const fn is_editor_effectively_visible(&self, _diff_toolbar: bool) -> bool {
        true
    }

    /// Derives the authoritative center surface matching `emit/editor.rs` paint precedence.
    pub(crate) const fn active_center_surface(
        &self,
        inputs: CenterSurfaceInputs,
    ) -> ActiveCenterSurface {
        if inputs.diff_active {
            ActiveCenterSurface::Diff
        } else if self.preview_active && inputs.has_preview_snapshot {
            ActiveCenterSurface::Preview
        } else {
            ActiveCenterSurface::Editor
        }
    }

    /// Returns whether the center Editor code surface is visible and owns center keyboard input.
    pub(crate) fn is_editor_input_active(&self, inputs: CenterSurfaceInputs) -> bool {
        self.active_center_surface(inputs) == ActiveCenterSurface::Editor
            && self.is_editor_effectively_visible(inputs.diff_active)
    }

    /// Ensures keyboard focus never remains stuck inside a hidden or inactive tool panel.
    pub(crate) fn reconcile_active_input(&mut self) {
        self.reconcile_active_input_with_diff(false);
    }

    /// Reconciles active keyboard sink against dock activation without hijacking hidden panels.
    pub(crate) fn reconcile_active_input_with_diff(&mut self, diff_toolbar: bool) {
        super::input::focus::reconcile_shell_focus_lifecycle(self);
        if self.active_input != ActiveInput::Editor || !self.is_active(PanelId::Project) {
            self.w6.explorer_tree_focused = false;
        }
        if (diff_toolbar || self.preview_active) && self.w6.find_open {
            self.w6.close_find();
        }
        match self.active_input {
            ActiveInput::Search if !self.is_active(PanelId::Search) => {
                self.active_input = ActiveInput::Editor;
            }
            ActiveInput::Commit if !self.is_active(PanelId::Commit) => {
                self.active_input = ActiveInput::Editor;
            }
            ActiveInput::Terminal if !self.is_active(PanelId::Terminal) => {
                self.active_input = ActiveInput::Editor;
            }
            ActiveInput::GitLogFilter
                if !self.is_active(PanelId::Git)
                    || self.git_console
                    || !self.git_filter_bar_open =>
            {
                self.active_input = ActiveInput::Editor;
            }
            ActiveInput::EditorFind if !self.w6.find_open => {
                self.active_input = ActiveInput::Editor;
            }
            ActiveInput::BranchFilter | ActiveInput::NewBranch
                if self.open_popup != Some(PopupKind::Branch) =>
            {
                self.active_input = ActiveInput::Editor;
            }
            _ => {}
        }
    }

    /// Returns the current drawer mode for the supplied logical viewport height.
    #[allow(
        dead_code,
        reason = "Retained for callers checking thresholds without active Diff chrome."
    )]
    pub(crate) fn drawer_mode(&self, viewport_height: f32) -> DrawerMode {
        drawer_mode(viewport_height, self.bottom, false)
    }

    /// Returns the current drawer mode accounting for active Diff toolbar chrome.
    pub(crate) fn drawer_mode_with_diff(
        &self,
        viewport_height: f32,
        diff_toolbar_active: bool,
    ) -> DrawerMode {
        drawer_mode(viewport_height, self.bottom, diff_toolbar_active)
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
        let (open, active) =
            replacement.map_or((false, current.active), |next| (current.open, next));
        self.set_dock(area, DockState { open, active });
    }
}
