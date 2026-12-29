// @author kongweiguang
#![deny(unsafe_code)]

//! `workbench.startupView` preference (`ST-05`), Welcome recent-project actions (`ST-04`),
//! and Quick Open keep-open toggle (`QO-04`) routed cleanly without touching `settings_h3.rs`.

use kode_core::workbench::jsonc::{JsonValue, JsoncParser};

use super::messages::WorkbenchState;
use super::shell_state::{ActiveInput, PanelId};

const TAG_SHIFT: u32 = 56;
const PAYLOAD_MASK: u64 = (1_u64 << TAG_SHIFT) - 1;
const TAG_SET_STARTUP_VIEW: u64 = 1;
const TAG_PIN_RECENT: u64 = 2;
const TAG_REMOVE_RECENT: u64 = 3;
const TAG_TOGGLE_QO_KEEP_OPEN: u64 = 4;

/// Persisted `workbench.startupView` policy controlling what opens on a fresh launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum StartupViewMode {
    /// Keep the Welcome Start Page visible until the user opens a file.
    #[default]
    StartPage,
    /// Open a blank untitled editor tab ready for immediate typing.
    NewFile,
    /// Reveal and focus the integrated terminal panel on launch.
    Terminal,
}

impl StartupViewMode {
    /// Ordered startup view modes exercised by unit tests.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::StartPage, Self::NewFile, Self::Terminal];

    /// Parses a JSONC string value, safely falling back to [`Self::StartPage`].
    #[must_use]
    pub(crate) fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "newfile" | "new-file" | "new_file" | "untitled" => Self::NewFile,
            "terminal" => Self::Terminal,
            _ => Self::StartPage,
        }
    }

    /// Reconstructs a startup view mode from its compact UI selector index (`0..=2`).
    #[must_use]
    pub(crate) const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::StartPage),
            1 => Some(Self::NewFile),
            2 => Some(Self::Terminal),
            _ => None,
        }
    }

    /// Returns the canonical persisted JSONC string literal value.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::StartPage => "startPage",
            Self::NewFile => "newFile",
            Self::Terminal => "terminal",
        }
    }

    /// Returns the Fluent localization key in `common.ftl`.
    #[must_use]
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::StartPage => "common-startup-start-page",
            Self::NewFile => "common-startup-new-file",
            Self::Terminal => "common-startup-terminal",
        }
    }

    /// Reads an explicitly configured `workbench.startupView` value from JSONC source.
    ///
    /// Returns `None` when omitted so default workspace entry-file hydration remains intact
    /// for existing callers and tests.
    #[must_use]
    pub(crate) fn from_jsonc_source(source: &str) -> Option<Self> {
        let root = JsoncParser.parse(source).ok()?;
        let raw = root.get("workbench.startupView").and_then(JsonValue::as_str)?;
        Some(Self::from_config(raw))
    }
}

/// Compact `Route<u64>` payloads for Welcome and Quick Open secondary actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WelcomeRouteAction {
    SetStartupView(u8),
    TogglePinRecent(u64),
    RemoveRecent(u64),
    ToggleQuickOpenKeepOpen,
}

impl WelcomeRouteAction {
    /// Encodes an action into a single 64-bit route payload.
    #[must_use]
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::SetStartupView(idx) => (TAG_SET_STARTUP_VIEW << TAG_SHIFT) | (idx as u64),
            Self::TogglePinRecent(path_id) => (TAG_PIN_RECENT << TAG_SHIFT) | (path_id & PAYLOAD_MASK),
            Self::RemoveRecent(path_id) => (TAG_REMOVE_RECENT << TAG_SHIFT) | (path_id & PAYLOAD_MASK),
            Self::ToggleQuickOpenKeepOpen => TAG_TOGGLE_QO_KEEP_OPEN << TAG_SHIFT,
        }
    }

    /// Decodes a 64-bit route payload safely without panicking on unknown tags.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Option<Self> {
        let tag = raw >> TAG_SHIFT;
        let payload = raw & PAYLOAD_MASK;
        match tag {
            TAG_SET_STARTUP_VIEW if payload < 3 => Some(Self::SetStartupView(payload as u8)),
            TAG_PIN_RECENT => Some(Self::TogglePinRecent(payload)),
            TAG_REMOVE_RECENT => Some(Self::RemoveRecent(payload)),
            TAG_TOGGLE_QO_KEEP_OPEN => Some(Self::ToggleQuickOpenKeepOpen),
            _ => None,
        }
    }
}

/// Executes a decoded [`WelcomeRouteAction`] against live workbench state and persistence.
pub(crate) fn reduce_welcome_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(action) = WelcomeRouteAction::decode(raw) else {
        return Ok(());
    };
    match action {
        WelcomeRouteAction::SetStartupView(idx) => {
            let Some(mode) = StartupViewMode::from_index(idx) else {
                return Ok(());
            };
            let lit = format!("\"{}\"", mode.as_str());
            state.shell.settings.apply_jsonc_update("workbench.startupView", &lit)?;
            let label = crate::workbench_app::i18n::tr(mode.label_key());
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "common-startup-switched",
                &[("label", kode_core::i18n::ArgValue::Str(&label))],
            ));
            Ok(())
        }
        WelcomeRouteAction::TogglePinRecent(path_id) => {
            let path = state
                .paths
                .try_borrow()
                .ok()
                .and_then(|p| p.get(path_id).map(str::to_owned));
            let Some(path) = path else {
                return Ok(());
            };
            let mut controller = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?;
            let _ = controller.explorer_ops_mut().recent_mut().toggle_pin(&path);
            Ok(())
        }
        WelcomeRouteAction::RemoveRecent(path_id) => {
            let path = state
                .paths
                .try_borrow()
                .ok()
                .and_then(|p| p.get(path_id).map(str::to_owned));
            let Some(path) = path else {
                return Ok(());
            };
            let mut controller = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?;
            let _ = controller.explorer_ops_mut().recent_mut().remove(&path);
            Ok(())
        }
        WelcomeRouteAction::ToggleQuickOpenKeepOpen => {
            state.shell.w6.quick_open.keep_open = !state.shell.w6.quick_open.keep_open;
            Ok(())
        }
    }
}

/// Applies an explicitly configured `workbench.startupView` once at startup.
pub(crate) fn apply_startup_view_if_configured(state: &mut WorkbenchState) -> bool {
    let Some(mode) = StartupViewMode::from_jsonc_source(&state.shell.settings.jsonc_source) else {
        return false;
    };
    match mode {
        StartupViewMode::StartPage => true,
        StartupViewMode::NewFile => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                let _ = controller.new_untitled();
            }
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        StartupViewMode::Terminal => {
            state.shell.activate_panel(PanelId::Terminal);
            state.shell.active_input = ActiveInput::Terminal;
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_view_mode_parses_round_trips_and_leaves_unset_none() {
        assert_eq!(StartupViewMode::from_jsonc_source("{}"), None);
        assert_eq!(
            StartupViewMode::from_jsonc_source("{\"workbench.startupView\":\"newFile\"}"),
            Some(StartupViewMode::NewFile)
        );
        assert_eq!(
            StartupViewMode::from_jsonc_source("{\"workbench.startupView\":\"terminal\"}"),
            Some(StartupViewMode::Terminal)
        );
        assert_eq!(
            StartupViewMode::from_jsonc_source("{\"workbench.startupView\":\"startPage\"}"),
            Some(StartupViewMode::StartPage)
        );
        for mode in StartupViewMode::ALL {
            assert_eq!(StartupViewMode::from_config(mode.as_str()), mode);
        }
        assert_eq!(StartupViewMode::from_index(3), None);
    }

    #[test]
    fn welcome_route_action_round_trips_all_variants() {
        let cases = [
            WelcomeRouteAction::SetStartupView(0),
            WelcomeRouteAction::SetStartupView(2),
            WelcomeRouteAction::TogglePinRecent(42),
            WelcomeRouteAction::RemoveRecent(99),
            WelcomeRouteAction::ToggleQuickOpenKeepOpen,
        ];
        for action in cases {
            assert_eq!(WelcomeRouteAction::decode(action.encode()), Some(action));
        }
        assert_eq!(
            WelcomeRouteAction::decode((TAG_SET_STARTUP_VIEW << TAG_SHIFT) | 5),
            None
        );
        assert_eq!(WelcomeRouteAction::decode(99_u64 << TAG_SHIFT), None);
    }
}
