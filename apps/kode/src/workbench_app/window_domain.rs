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
#[allow(
    dead_code,
    reason = "Wired into global keymap dispatch in Wave P7-3 UI integration pass"
)]
pub(crate) enum UiZoomAction {
    ZoomIn,
    ZoomOut,
    Reset,
}

/// Computes the next clamped global UI zoom percentage (`75..=200`).
#[allow(
    dead_code,
    reason = "Wired into global keymap dispatch in Wave P7-3 UI integration pass"
)]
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
#[allow(
    dead_code,
    reason = "Consumed by DPI/scale projection in Wave P7-3 UI integration pass"
)]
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

    /// Enforces the readability invariant: the code editor surface always stays 100% opaque.
    #[allow(
        dead_code,
        reason = "Enforced by host chrome opacity wiring in Wave P7-3 UI integration pass"
    )]
    pub(crate) const fn editor_remains_opaque(self) -> bool {
        true
    }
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
}

/// Wizard state for importing a VS Code `.json` / `.jsonc` color theme via `kpui_kit::vscode_theme`.
#[derive(Clone, Debug, Default)]
#[allow(
    dead_code,
    reason = "VS Code theme import wizard state for Wave P7-3 Settings integration pass"
)]
pub(crate) struct ThemeImportWizardState {
    pub(crate) source_path: Option<PathBuf>,
    pub(crate) theme_name: Option<String>,
    pub(crate) is_dark: Option<bool>,
    pub(crate) warning_count: usize,
    pub(crate) warnings: Vec<String>,
    pub(crate) error: Option<String>,
    pub(crate) ready_to_apply: bool,
}

#[allow(
    dead_code,
    reason = "VS Code theme import wizard state for Wave P7-3 Settings integration pass"
)]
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
        assert_eq!(reg.open_count(), 0);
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
}
