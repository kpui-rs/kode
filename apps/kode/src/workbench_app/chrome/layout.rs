// @author kongweiguang

//! Exact v7 layout-style types and independent registration entry points.

mod controls;
mod docks;
mod editor;
mod frame;

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, StyleId, ValueState};

use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Complete layout-style bundle used by all emission regions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellStyles {
    pub(crate) frame: FrameStyles,
    pub(crate) dock: DockStyles,
    pub(crate) editor: EditorStyles,
    pub(crate) controls: ControlStyles,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameStyles {
    pub(crate) root_stack: StyleId,
    pub(crate) root: StyleId,
    pub(crate) workbench: StyleId,
    pub(crate) topbar: StyleId,
    pub(crate) topbar_group: StyleId,
    pub(crate) body: StyleId,
    pub(crate) stripe: StyleId,
    pub(crate) stripe_zone: StyleId,
    pub(crate) stripe_button: StyleId,
    pub(crate) stripe_button_active: StyleId,
    pub(crate) statusbar: StyleId,
    pub(crate) spacer: StyleId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DockStyles {
    pub(crate) left: StyleId,
    pub(crate) right: StyleId,
    pub(crate) bottom: StyleId,
    pub(crate) full: StyleId,
    pub(crate) header: StyleId,
    pub(crate) body: StyleId,
    pub(crate) input: StyleId,
    pub(crate) commit_bar: StyleId,
    pub(crate) commit_footer: StyleId,
    pub(crate) tree_row: StyleId,
    pub(crate) tree_row_selected: StyleId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorStyles {
    pub(crate) area: StyleId,
    pub(crate) card: StyleId,
    pub(crate) tabbar: StyleId,
    pub(crate) tabs_scroll: StyleId,
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
    pub(crate) tab_accent: StyleId,
    pub(crate) tab_accent_idle: StyleId,
    pub(crate) tab_actions: StyleId,
    pub(crate) surface: StyleId,
    pub(crate) row: StyleId,
    pub(crate) row_active: StyleId,
    pub(crate) gutter: StyleId,
    pub(crate) code_layer: StyleId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ControlStyles {
    pub(crate) scrim: StyleId,
    pub(crate) settings_card: StyleId,
    pub(crate) settings_nav: StyleId,
    pub(crate) settings_body: StyleId,
    pub(crate) settings_main: StyleId,
    pub(crate) dialog: StyleId,
    pub(crate) menu: StyleId,
    pub(crate) button: StyleId,
    pub(crate) button_primary: StyleId,
    pub(crate) icon_button: StyleId,
    pub(crate) window_button: StyleId,
    pub(crate) badge: StyleId,
}

/// Registers independent style groups to keep each construction path small and auditable.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ShellStyles, RegisterError> {
    Ok(ShellStyles {
        frame: frame::register(setup, colors)?,
        dock: docks::register(setup, colors)?,
        editor: editor::register(setup, colors)?,
        controls: controls::register(setup, colors)?,
    })
}
