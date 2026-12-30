// @author kongweiguang
#![deny(unsafe_code)]

//! Ephemeral UI view state for the two-column Settings -> Plugins manager.

use std::sync::{Mutex, OnceLock};

use kode_core::plugins::{PluginDescriptor, PluginSource};

use crate::workbench_app::services::plugin_service::{PluginFilterTab, PluginServiceSnapshot};

/// Active tab inside the right-hand plugin detail pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PluginDetailTab {
    #[default]
    Overview,
    Settings,
    AdditionalInfo,
}

/// Filter mode cycled by the inline funnel control inside the Plugins search input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PluginFunnelFilter {
    #[default]
    All,
    Installed,
    Enabled,
    Disabled,
    Bundled,
}

impl PluginFunnelFilter {
    /// Advances to the next filter preset in the funnel cycle.
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::All => Self::Installed,
            Self::Installed => Self::Enabled,
            Self::Enabled => Self::Disabled,
            Self::Disabled => Self::Bundled,
            Self::Bundled => Self::All,
        }
    }

    /// Projects this funnel mode onto the service's coarse filter tab for reducer compatibility.
    pub(crate) const fn to_tab(self) -> PluginFilterTab {
        match self {
            Self::All | Self::Enabled | Self::Disabled => PluginFilterTab::All,
            Self::Installed => PluginFilterTab::Installed,
            Self::Bundled => PluginFilterTab::Builtin,
        }
    }

    /// Returns the localized label key for the active funnel filter.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::All => "settings-plugins-filter-all",
            Self::Installed => "settings-plugins-group-installed",
            Self::Enabled => "settings-plugins-filter-enabled",
            Self::Disabled => "settings-plugins-filter-disabled",
            Self::Bundled => "settings-plugins-group-bundled",
        }
    }

    /// Tests whether a plugin descriptor matches this filter mode.
    pub(crate) fn matches(self, desc: &PluginDescriptor) -> bool {
        match self {
            Self::All => true,
            Self::Installed => !matches!(desc.source, PluginSource::Builtin),
            Self::Enabled => desc.enabled,
            Self::Disabled => !desc.enabled,
            Self::Bundled => matches!(desc.source, PluginSource::Builtin),
        }
    }
}

/// Process-scoped ephemeral UI state for Settings -> Plugins controls.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PluginViewState {
    pub(crate) detail_tab: PluginDetailTab,
    pub(crate) installed_expanded: bool,
    pub(crate) bundled_expanded: bool,
    pub(crate) gear_menu_open: bool,
    pub(crate) funnel_filter: PluginFunnelFilter,
}

impl Default for PluginViewState {
    fn default() -> Self {
        Self {
            detail_tab: PluginDetailTab::Overview,
            installed_expanded: true,
            bundled_expanded: true,
            gear_menu_open: false,
            funnel_filter: PluginFunnelFilter::All,
        }
    }
}

fn slot() -> &'static Mutex<PluginViewState> {
    static STATE: OnceLock<Mutex<PluginViewState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(PluginViewState::default()))
}

/// Returns a copy of the current ephemeral Plugins UI state.
pub(crate) fn view_state() -> PluginViewState {
    slot().lock().map(|g| *g).unwrap_or_default()
}

/// Mutates the ephemeral Plugins UI state via closure.
pub(crate) fn update(f: impl FnOnce(&mut PluginViewState)) {
    if let Ok(mut guard) = slot().lock() {
        f(&mut guard);
    }
}

/// Closes the gear popover cleanly when leaving the Plugins page or dismissing Settings.
pub(crate) fn close_gear_menu() {
    update(|s| s.gear_menu_open = false);
}

/// Resets ephemeral Plugins view state to defaults (used by tests for clean isolation).
#[cfg(test)]
pub(crate) fn reset_for_test() {
    update(|s| *s = PluginViewState::default());
}

/// Filters plugin descriptors by both active search query and funnel mode.
pub(crate) fn visible_plugins<'a>(
    snap: &'a PluginServiceSnapshot,
    query: &str,
    funnel: PluginFunnelFilter,
) -> Vec<&'a PluginDescriptor> {
    let needle = query.trim().to_ascii_lowercase();
    let base = snap.filtered_descriptors(query);
    if !base.is_empty() || needle.is_empty() {
        return base.into_iter().filter(|desc| funnel.matches(desc)).collect();
    }
    // Also support matching author names in the inline plugin search input.
    snap.descriptors
        .iter()
        .filter(|desc| match snap.filter {
            PluginFilterTab::All => true,
            PluginFilterTab::Installed => !desc.source.is_builtin(),
            PluginFilterTab::Builtin => desc.source.is_builtin(),
            PluginFilterTab::User => desc.source.is_user(),
        })
        .filter(|desc| funnel.matches(desc))
        .filter(|desc| desc.manifest.author.to_ascii_lowercase().contains(&needle))
        .collect()
}
