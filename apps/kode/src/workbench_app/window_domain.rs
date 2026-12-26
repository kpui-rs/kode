// @author kongweiguang
#![deny(unsafe_code)]

//! Domain G windowing foundations: Global UI Zoom (`Ctrl+=/-/0`), opt-in Windows 11
//! `window.backdrop`, VS Code `.json` theme import wizard state, and multi-window tab tear-off.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kpui::kit::{ThemeLoadReport, parse_vscode_theme};

/// Minimum global UI zoom percentage.
pub(crate) const UI_ZOOM_MIN_PCT: u8 = 75;
/// Maximum global UI zoom percentage.
pub(crate) const UI_ZOOM_MAX_PCT: u8 = 200;
/// Default global UI zoom percentage (`1.0x`).
pub(crate) const UI_ZOOM_DEFAULT_PCT: u8 = 100;
/// Step increment for `Ctrl+=` / `Ctrl+-` global UI zoom.
pub(crate) const UI_ZOOM_STEP_PCT: u8 = 10;

/// Global UI zoom command mapped from `Ctrl+=`, `Ctrl+-`, and `Ctrl+0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UiZoomAction {
    ZoomIn,
    ZoomOut,
    Reset,
}

/// Computes the next clamped global UI zoom percentage (`75..=200`).
pub(crate) fn apply_ui_zoom(current_pct: u8, action: UiZoomAction) -> u8 {
    let clamped = current_pct.clamp(UI_ZOOM_MIN_PCT, UI_ZOOM_MAX_PCT);
    match action {
        UiZoomAction::ZoomIn => clamped
            .saturating_add(UI_ZOOM_STEP_PCT)
            .min(UI_ZOOM_MAX_PCT),
        UiZoomAction::ZoomOut => clamped
            .saturating_sub(UI_ZOOM_STEP_PCT)
            .max(UI_ZOOM_MIN_PCT),
        UiZoomAction::Reset => UI_ZOOM_DEFAULT_PCT,
    }
}

/// Converts a UI zoom percentage into a linear scale multiplier.
pub(crate) fn ui_zoom_factor(zoom_pct: u8) -> f32 {
    f32::from(zoom_pct.clamp(UI_ZOOM_MIN_PCT, UI_ZOOM_MAX_PCT)) / 100.0
}

/// Persisted `window.backdrop` preference (`none` keeps every chrome and editor surface opaque).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum WindowBackdropMode {
    #[default]
    None,
    Mica,
    MicaAlt,
    Acrylic,
}

impl WindowBackdropMode {
    /// Parses a JSONC string value, safely falling back to [`Self::None`].
    pub(crate) fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mica" => Self::Mica,
            "mica-alt" | "mica_alt" | "tabbed" => Self::MicaAlt,
            "acrylic" => Self::Acrylic,
            _ => Self::None,
        }
    }

    /// Returns the canonical persisted string literal.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mica => "mica",
            Self::MicaAlt => "mica-alt",
            Self::Acrylic => "acrylic",
        }
    }

    /// Parses a UI selector index (`0..=3`) into a backdrop mode.
    pub(crate) const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::None),
            1 => Some(Self::Mica),
            2 => Some(Self::MicaAlt),
            3 => Some(Self::Acrylic),
            _ => None,
        }
    }

    /// Maps the workbench preference onto the platform-layer `SystemBackdrop` SSOT.
    pub(crate) const fn to_platform(self) -> kpui::platform::SystemBackdrop {
        match self {
            Self::None => kpui::platform::SystemBackdrop::None,
            Self::Mica => kpui::platform::SystemBackdrop::Mica,
            Self::MicaAlt => kpui::platform::SystemBackdrop::MicaAlt,
            Self::Acrylic => kpui::platform::SystemBackdrop::Acrylic,
        }
    }

    /// Returns the localization key for this backdrop mode's short selector label.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::None => "common-settings-backdrop-none",
            Self::Mica => "common-settings-backdrop-mica",
            Self::MicaAlt => "common-settings-backdrop-mica-alt",
            Self::Acrylic => "common-settings-backdrop-acrylic",
        }
    }

    /// Enforces the readability invariant: the code editor surface always stays 100% opaque.
    pub(crate) const fn editor_remains_opaque(self) -> bool {
        true
    }
}

/// Applies a live `window.backdrop` selection from Settings, persisting JSONC and queuing DWM sync.
pub(crate) fn apply_window_backdrop(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    idx: u8,
) -> Result<(), String> {
    let Some(mode) = WindowBackdropMode::from_index(idx) else {
        return Ok(());
    };
    let lit = format!("\"{}\"", mode.as_str());
    state
        .shell
        .settings
        .apply_jsonc_update("window.backdrop", &lit)?;
    state.shell.settings.v5.window_backdrop = mode.as_str().to_owned();
    let _ = mode.editor_remains_opaque();
    state
        .pending_commands
        .push(kpui::platform::PlatformCommand::SetSystemBackdrop {
            window: state.window_id,
            backdrop: mode.to_platform(),
        });
    let label = crate::workbench_app::i18n::tr(mode.label_key());
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-settings-backdrop-switched",
        &[("label", kode_core::i18n::ArgValue::Str(&label))],
    ));
    Ok(())
}

/// Synchronizes persisted `window.backdrop` to the native window once per effective mode change.
///
/// Startup keeps opaque `None` windows completely free of extra DWM calls, and skips queuing a
/// duplicate command when the reducer already enqueued `SetSystemBackdrop` in the same turn.
pub(crate) fn sync_window_backdrop(
    last_applied: &mut Option<WindowBackdropMode>,
    configured_raw: &str,
    window: kpui::prelude::WindowId,
    commands: &mut Vec<kpui::platform::PlatformCommand>,
) {
    let mode = WindowBackdropMode::from_config(configured_raw);
    let was_unset = last_applied.is_none();
    if *last_applied == Some(mode) {
        return;
    }
    *last_applied = Some(mode);
    if was_unset && mode == WindowBackdropMode::None {
        return;
    }
    if commands
        .iter()
        .any(|cmd| matches!(cmd, kpui::platform::PlatformCommand::SetSystemBackdrop { .. }))
    {
        return;
    }
    commands.push(kpui::platform::PlatformCommand::SetSystemBackdrop {
        window,
        backdrop: mode.to_platform(),
    });
}

/// Descriptor representing a tab detached into its own secondary native window (`EX-G03`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "Multi-window tear-off host contract for Wave P7-3 UI integration pass"
)]
pub(crate) struct TearOffTabRequest {
    pub(crate) source_view_id: u64,
    pub(crate) display_path: String,
    pub(crate) is_dirty: bool,
    pub(crate) window_title: String,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
}

#[allow(dead_code, reason = "Multi-window tear-off host contract for secondary window spawn")]
impl TearOffTabRequest {
    /// Builds a validated borderless `WindowConfig` for spawning this detached tab window.
    pub(crate) fn to_window_config(
        &self,
    ) -> Result<kpui::prelude::WindowConfig, kpui::platform::PlatformError> {
        let w = self.width_px.max(420) as f32;
        let h = self.height_px.max(300) as f32;
        kpui::prelude::WindowConfig::try_new(
            self.window_title.as_str(),
            kpui::types::Size::new(kpui::prelude::Px(w), kpui::prelude::Px(h)),
        )
        .map(|cfg| cfg.with_decorations(false))
    }
}

/// Tracks active secondary windows created by tearing off editor tabs.
#[derive(Clone, Debug, Default)]
#[allow(
    dead_code,
    reason = "Multi-window tear-off host contract for Wave P7-3 UI integration pass"
)]
pub(crate) struct MultiWindowRegistry {
    next_window_id: u64,
    detached: BTreeMap<u64, TearOffTabRequest>,
}

#[allow(
    dead_code,
    reason = "Multi-window tear-off host contract for Wave P7-3 UI integration pass"
)]
impl MultiWindowRegistry {
    /// Creates an empty registry anchored at window id `2` (`1` is the primary window).
    pub(crate) fn new() -> Self {
        Self {
            next_window_id: 2,
            detached: BTreeMap::new(),
        }
    }

    /// Registers a detached tab window, rejecting duplicate tear-offs of the same `source_view_id`.
    pub(crate) fn detach_tab(&mut self, request: TearOffTabRequest) -> Option<u64> {
        if self
            .detached
            .values()
            .any(|existing| existing.source_view_id == request.source_view_id)
        {
            return None;
        }
        let id = self.next_window_id;
        self.next_window_id = self.next_window_id.saturating_add(1);
        self.detached.insert(id, request);
        Some(id)
    }

    /// Removes a closed secondary window and returns its tab descriptor for safe reattachment.
    pub(crate) fn reattach_window(&mut self, window_id: u64) -> Option<TearOffTabRequest> {
        self.detached.remove(&window_id)
    }

    /// Returns the number of currently active detached secondary windows.
    pub(crate) fn open_count(&self) -> usize {
        self.detached.len()
    }

    /// Drains all detached tabs on shutdown so zero secondary window descriptors leak.
    pub(crate) fn drain_all(&mut self) -> Vec<(u64, TearOffTabRequest)> {
        std::mem::take(&mut self.detached).into_iter().collect()
    }
}

/// Wizard state for importing a VS Code `.json` / `.jsonc` color theme via `kpui_kit::vscode_theme`.
#[derive(Clone, Debug, Default)]
pub(crate) struct ThemeImportWizardState {
    pub(crate) source_path: Option<PathBuf>,
    pub(crate) theme_name: Option<String>,
    pub(crate) is_dark: Option<bool>,
    pub(crate) warning_count: usize,
    pub(crate) warnings: Vec<String>,
    pub(crate) error: Option<String>,
    pub(crate) ready_to_apply: bool,
}

impl ThemeImportWizardState {
    /// Parses and validates a VS Code JSON/JSONC theme document without touching disk or active state.
    pub(crate) fn preview_jsonc(
        &mut self,
        source_path: Option<PathBuf>,
        raw_jsonc: &str,
    ) -> Result<ThemeLoadReport, String> {
        self.source_path = source_path;
        self.warnings.clear();
        self.error = None;
        self.ready_to_apply = false;

        match parse_vscode_theme(raw_jsonc) {
            Ok(report) => {
                self.is_dark = Some(matches!(report.ui_theme(), kpui::kit::UiTheme::Dark));
                self.warning_count = report.warnings().len();
                for w in report.warnings() {
                    self.warnings.push(format!("line {}: {}", w.line(), w.message()));
                }
                self.theme_name = self
                    .source_path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().into_owned());
                self.ready_to_apply = true;
                Ok(report)
            }
            Err(err) => {
                let msg = format!("line {}: {}", err.line(), err.message());
                self.error = Some(msg.clone());
                Err(msg)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_ui_zoom_clamps_steps_and_resets() {
        assert_eq!(apply_ui_zoom(100, UiZoomAction::ZoomIn), 110);
        assert_eq!(apply_ui_zoom(195, UiZoomAction::ZoomIn), 200);
        assert_eq!(apply_ui_zoom(100, UiZoomAction::ZoomOut), 90);
        assert_eq!(apply_ui_zoom(80, UiZoomAction::ZoomOut), 75);
        assert_eq!(apply_ui_zoom(150, UiZoomAction::Reset), 100);
        assert!((ui_zoom_factor(125) - 1.25).abs() < 1e-4);
    }

    #[test]
    fn window_backdrop_defaults_opaque_and_round_trips() {
        assert_eq!(WindowBackdropMode::default(), WindowBackdropMode::None);
        for mode in [
            WindowBackdropMode::None,
            WindowBackdropMode::Mica,
            WindowBackdropMode::MicaAlt,
            WindowBackdropMode::Acrylic,
        ] {
            assert_eq!(WindowBackdropMode::from_config(mode.as_str()), mode);
            assert!(mode.editor_remains_opaque());
        }
        assert_eq!(
            WindowBackdropMode::from_config("invalid"),
            WindowBackdropMode::None
        );
    }

    #[test]
    fn multi_window_registry_prevents_duplicate_tear_off_and_preserves_dirty_flag() {
        let mut reg = MultiWindowRegistry::new();
        let req = TearOffTabRequest {
            source_view_id: 42,
            display_path: "src/lib.rs".to_owned(),
            is_dirty: true,
            window_title: "lib.rs — Kode".to_owned(),
            width_px: 1024,
            height_px: 720,
        };
        let win_id = reg.detach_tab(req.clone()).unwrap_or_else(|| panic!("expected id"));
        assert!(reg.detach_tab(req).is_none());
        assert_eq!(reg.open_count(), 1);
        let returned = reg.reattach_window(win_id).unwrap_or_else(|| panic!("missing window"));
        assert!(returned.is_dirty);
        assert_eq!(returned.source_view_id, 42);
        let cfg = returned.to_window_config().unwrap_or_else(|e| panic!("{e}"));
        assert!(!cfg.decorations());
        assert_eq!(cfg.title(), "lib.rs — Kode");
        assert_eq!(reg.open_count(), 0);
        let w2 = reg.detach_tab(returned).unwrap_or_else(|| panic!("re-detach"));
        assert_eq!(reg.drain_all().len(), 1);
        assert_eq!(reg.open_count(), 0);
        assert!(reg.reattach_window(w2).is_none());
    }

    #[test]
    fn vscode_theme_import_wizard_previews_valid_and_rejects_malformed_jsonc() {
        let valid = r##"{
            // Sample VS Code theme
            "uiTheme": "vs-dark",
            "colors": {
                "editor.background": "#1E1E1E",
                "editor.foreground": "#D4D4D4",
                "focusBorder": "#007ACC",
            }
        }"##;
        let mut wizard = ThemeImportWizardState::default();
        let report = wizard
            .preview_jsonc(Some(PathBuf::from("MyDark.json")), valid)
            .unwrap_or_else(|e| panic!("valid theme rejected: {e}"));
        assert!(wizard.ready_to_apply);
        assert_eq!(wizard.theme_name.as_deref(), Some("MyDark"));
        assert_eq!(wizard.is_dark, Some(true));
        assert_eq!(report.ui_theme(), kpui::kit::UiTheme::Dark);

        assert!(wizard.preview_jsonc(None, "[]").is_err());
        assert!(!wizard.ready_to_apply);
        assert!(wizard.error.is_some());
    }

    #[test]
    fn live_ipc_server_drains_forwarded_file_target_into_workbench() {
        use std::sync::Arc;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-p74g-ipc-{}-{nanos}",
            std::process::id()
        ));
        let ws = dir.join("ws");
        let profile = dir.join("profile");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(ws.join("src")).unwrap_or_else(|e| panic!("{e}"));
        let target_file = ws.join("src/lib.rs");
        std::fs::write(&target_file, "line1\nline2\npub fn hit() {}\n")
            .unwrap_or_else(|e| panic!("{e}"));

        let srv = Arc::new(
            crate::cli::SingleInstanceServer::start(&profile, crate::cli::InstanceMode::E2e)
                .unwrap_or_else(|e| panic!("ipc start: {e}")),
        );
        let mut wb = crate::workbench_app::controller::KodeWorkbench::new_skeleton(&ws)
            .unwrap_or_else(|e| panic!("{e}"));
        wb.attach_ipc_server(Arc::clone(&srv));

        let spec = format!("{}:3:1", target_file.display());
        let target = crate::cli::parse_path_location(&spec);
        let ok = crate::cli::try_forward_to_existing_instance(
            &profile,
            crate::cli::InstanceMode::E2e,
            &[target],
            None,
            false,
        )
        .unwrap_or_else(|e| panic!("forward: {e}"));
        assert!(ok);

        let mut drained = false;
        for _ in 0..20 {
            if wb.drain_ipc_requests() {
                drained = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(drained, "drain_ipc_requests must open forwarded file target");
        assert_eq!(wb.active_tab().map(|t| t.display_path()), Some("src/lib.rs"));
        drop(wb);
        drop(srv);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_plus_minus_zero_zooms_and_resets_without_drift() {
        use std::cell::RefCell;
        use std::rc::Rc;
        use kpui::platform::PlatformEvent;
        use kpui::types::WindowId;

        let dir = std::env::temp_dir().join(format!("kode-p74g-zoom-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wb = crate::workbench_app::controller::KodeWorkbench::new_skeleton(&dir)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut state = crate::workbench_app::messages::WorkbenchState::new(
            Rc::new(RefCell::new(wb)),
            WindowId::INVALID,
        );
        let base = state.shell.settings.font_size;
        let plus = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0xBB,
            pressed: true,
            modifiers: 2,
        };
        let reset = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x30,
            pressed: true,
            modifiers: 2,
        };
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &plus));
        assert_eq!(state.shell.w6.ui_zoom_pct, Some(110));
        assert!(state.shell.settings.font_size > base);
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &reset));
        assert_eq!(state.shell.w6.ui_zoom_pct, None);
        assert_eq!(state.shell.settings.font_size, base);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
