// @author kongweiguang
#![deny(unsafe_code)]

//! Validated dock layout presets with a closed set of host panel identifiers.

use std::collections::BTreeSet;
use std::fmt;

/// Maximum panel entries accepted in one dock preset.
pub const MAX_DOCK_PANELS: usize = 16;

const KNOWN_PANELS: &[&str] = &[
    "editor",
    "explorer",
    "extensions",
    "output",
    "preview",
    "problems",
    "run",
    "search",
    "source-control",
    "terminal",
];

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
        if !KNOWN_PANELS.contains(&panel_id.as_str()) {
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

/// Returns whether a stable panel id belongs to the built-in host panel set.
#[must_use]
pub fn is_known_panel(panel_id: &str) -> bool {
    KNOWN_PANELS.contains(&panel_id)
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
}
