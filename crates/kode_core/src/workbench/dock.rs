// @author kongweiguang
#![deny(unsafe_code)]

//! Validated dock layout presets and stable workbench panel identities.

use std::collections::BTreeSet;
use std::fmt;

/// Maximum panel entries accepted in one dock preset.
pub const MAX_DOCK_PANELS: usize = 16;
/// Stable version-seven tool-window catalog; editor documents are not tool-window duplicates.
pub const PANEL_IDS: &[&str] = &[
    "project",
    "search",
    "commit",
    "outline",
    "git",
    "terminal",
    "problems",
    "output",
    "plugins",
    "notifications",
    "preview",
];
/// Editor identity retained only for layout compatibility and migration handling.
pub const EDITOR_PANEL_ID: &str = "editor";
/// Version-one identifiers accepted at the session migration boundary.
pub const LEGACY_PANEL_IDS: &[&str] = &["explorer", "extensions", "source-control", "run"];
/// Prefix used for a preserved slot whose implementation is temporarily unavailable.
pub const PLACEHOLDER_PANEL_PREFIX: &str = "placeholder:";
/// Prefix used for extension-owned panel identities.
pub const PLUGIN_PANEL_PREFIX: &str = "plugin:";
/// Layout-compatible IDs in addition to the stable tool-window catalog.
pub const LAYOUT_COMPAT_PANEL_IDS: &[&str] = &[EDITOR_PANEL_ID];

/// One visible dock panel and its normalized share of a dock region.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DockPane {
    panel_id: String,
    ratio: f64,
}

impl DockPane {
    /// Creates a panel placement after validating its host identifier and ratio.
    pub fn new(panel_id: impl Into<String>, ratio: f64) -> Result<Self, DockError> {
        let panel_id = panel_id.into();
        if !is_known_panel(&panel_id) {
            return Err(DockError::UnknownPanel);
        }
        if !ratio.is_finite() || ratio <= 0.0 || ratio > 1.0 {
            return Err(DockError::InvalidRatio);
        }
        Ok(Self { panel_id, ratio })
    }

    /// Returns the stable host panel identifier.
    #[must_use]
    pub fn panel_id(&self) -> &str {
        &self.panel_id
    }

    /// Returns the panel's normalized region ratio.
    #[must_use]
    pub const fn ratio(&self) -> f64 {
        self.ratio
    }
}

/// A complete, bounded panel arrangement identified by a stable preset name.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DockPreset {
    id: String,
    panes: Vec<DockPane>,
}

impl DockPreset {
    /// Creates a preset and rejects duplicate panels and oversized layouts.
    pub fn new(id: impl Into<String>, panes: Vec<DockPane>) -> Result<Self, DockError> {
        let id = id.into();
        if id.is_empty() || id.len() > 128 || panes.is_empty() {
            return Err(DockError::InvalidPreset);
        }
        if panes.len() > MAX_DOCK_PANELS {
            return Err(DockError::PanelCountExceeded);
        }
        let mut seen = BTreeSet::new();
        if panes.iter().any(|pane| !seen.insert(pane.panel_id.clone())) {
            return Err(DockError::DuplicatePanel);
        }
        let total = panes.iter().map(DockPane::ratio).sum::<f64>();
        if !total.is_finite() || total > 1.0 + f64::EPSILON * 8.0 {
            return Err(DockError::InvalidRatio);
        }
        Ok(Self { id, panes })
    }

    /// Returns the stable preset identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the panel placements in declaration order.
    #[must_use]
    pub fn panes(&self) -> &[DockPane] {
        &self.panes
    }
}

/// Failure from a dock preset's closed panel set or count and ratio budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DockError {
    /// The preset identifier is invalid or it has no panels.
    InvalidPreset,
    /// A panel identifier is not registered by the host.
    UnknownPanel,
    /// The same panel appears more than once.
    DuplicatePanel,
    /// A ratio is non-finite, non-positive, above one, or sums above one.
    InvalidRatio,
    /// The preset exceeds the panel count cap.
    PanelCountExceeded,
}

impl fmt::Display for DockError {
    /// Reports the validation category without exposing untrusted panel payloads.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid dock preset: {self:?}")
    }
}

impl std::error::Error for DockError {}

/// Returns whether an ID belongs to the stable v7 tool-window catalog.
#[must_use]
pub fn is_stable_panel(panel_id: &str) -> bool {
    PANEL_IDS.contains(&panel_id)
}

/// Returns whether an ID is a legacy v1 panel name handled by session migration.
#[must_use]
pub fn is_legacy_panel(panel_id: &str) -> bool {
    LEGACY_PANEL_IDS.contains(&panel_id)
}

/// Returns whether an ID is a non-empty extension-owned panel identity.
#[must_use]
pub fn is_plugin_panel(panel_id: &str) -> bool {
    valid_prefixed_id(panel_id, PLUGIN_PANEL_PREFIX)
}

/// Returns whether an ID explicitly marks a preserved placeholder slot.
#[must_use]
pub fn is_placeholder_panel(panel_id: &str) -> bool {
    valid_prefixed_id(panel_id, PLACEHOLDER_PANEL_PREFIX)
}

/// Returns whether a panel can be retained in a persisted session layout.
#[must_use]
pub fn is_session_panel(panel_id: &str) -> bool {
    is_known_panel(panel_id) || is_legacy_panel(panel_id)
}

/// Returns whether a stable, compatibility, plugin, or placeholder panel is host-visible.
#[must_use]
pub fn is_known_panel(panel_id: &str) -> bool {
    is_stable_panel(panel_id)
        || panel_id == EDITOR_PANEL_ID
        || is_plugin_panel(panel_id)
        || is_placeholder_panel(panel_id)
}

/// Validates the suffix of a namespaced persistent panel ID.
fn valid_prefixed_id(panel_id: &str, prefix: &str) -> bool {
    let Some(suffix) = panel_id.strip_prefix(prefix) else {
        return false;
    };
    !suffix.is_empty()
        && panel_id.len() <= 128
        && !suffix
            .chars()
            .any(|character| character.is_whitespace() || character <= '\u{001f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rejects negative or unknown placements before a preset reaches the dock host.
    #[test]
    fn dock_preset_rejects_invalid_ratios_and_unknown_panels() {
        assert_eq!(
            DockPane::new("terminal", -0.2),
            Err(DockError::InvalidRatio)
        );
        assert_eq!(DockPane::new("mystery", 0.2), Err(DockError::UnknownPanel));
        let pane = match DockPane::new("terminal", 0.5) {
            Ok(pane) => pane,
            Err(error) => panic!("unexpected dock error: {error}"),
        };
        assert!(DockPreset::new("split", vec![pane]).is_ok());
    }

    /// Rejects layouts whose panel count exceeds the fixed validation budget.
    #[test]
    fn dock_preset_rejects_oversized_panel_counts() {
        let panes = (0..MAX_DOCK_PANELS + 1)
            .map(|index| DockPane::new("editor", 0.01 / (index as f64 + 1.0)))
            .collect::<Result<Vec<_>, _>>();
        let duplicate_error = match panes {
            Ok(panes) => DockPreset::new("many", panes),
            Err(error) => Err(error),
        };
        assert!(matches!(
            duplicate_error,
            Err(DockError::PanelCountExceeded)
        ));
    }

    /// Confirms the v7 catalog is stable while legacy names require migration.
    #[test]
    fn stable_catalog_and_compatibility_ids_are_distinct() {
        for panel in [
            "project",
            "search",
            "commit",
            "outline",
            "git",
            "terminal",
            "problems",
            "output",
            "plugins",
            "notifications",
            "preview",
        ] {
            assert!(is_stable_panel(panel));
            assert!(is_known_panel(panel));
        }
        assert!(!is_stable_panel("editor"));
        assert!(is_known_panel("editor"));
        assert!(!is_known_panel("explorer"));
        assert!(is_session_panel("explorer"));
        assert!(is_plugin_panel("plugin:example"));
        assert!(is_placeholder_panel("placeholder:run"));
    }
}
