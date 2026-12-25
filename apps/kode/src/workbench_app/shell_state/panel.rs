// @author kongweiguang

//! Stable panel identities, physical stripe zones, and dock placement values.

use kpui::render::IconSource;

use crate::icons::KodeIcon;

/// Stable `PANEL_IDS` shared by stripes, docks, overflow menus, and session migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PanelId {
    Project,
    Search,
    Commit,
    Outline,
    Git,
    Terminal,
    Problems,
    Output,
    Plugins,
    Notifications,
    Preview,
}

impl PanelId {
    pub(crate) const ALL: [Self; 11] = [
        Self::Project,
        Self::Search,
        Self::Commit,
        Self::Outline,
        Self::Git,
        Self::Terminal,
        Self::Problems,
        Self::Output,
        Self::Plugins,
        Self::Notifications,
        Self::Preview,
    ];

    /// Returns the stable numeric identity used in integer-only click routes.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Project => 0,
            Self::Search => 1,
            Self::Commit => 2,
            Self::Outline => 3,
            Self::Git => 4,
            Self::Terminal => 5,
            Self::Problems => 6,
            Self::Output => 7,
            Self::Plugins => 8,
            Self::Notifications => 9,
            Self::Preview => 10,
        }
    }

    /// Decodes a panel identity, rejecting unknown values instead of aliasing Project.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Project),
            1 => Some(Self::Search),
            2 => Some(Self::Commit),
            3 => Some(Self::Outline),
            4 => Some(Self::Git),
            5 => Some(Self::Terminal),
            6 => Some(Self::Problems),
            7 => Some(Self::Output),
            8 => Some(Self::Plugins),
            9 => Some(Self::Notifications),
            10 => Some(Self::Preview),
            _ => None,
        }
    }

    /// Returns the Fluent localization key for this panel title.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Project => "common-panel-project",
            Self::Search => "common-panel-search",
            Self::Commit => "common-panel-commit",
            Self::Outline => "common-panel-outline",
            Self::Git => "common-panel-git",
            Self::Terminal => "common-panel-terminal",
            Self::Problems => "common-panel-problems",
            Self::Output => "common-panel-output",
            Self::Plugins => "common-panel-plugins",
            Self::Notifications => "common-panel-notifications",
            Self::Preview => "common-panel-preview",
        }
    }

    /// Returns the localized v7 dock title.
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(self.label_key())
    }

    /// Returns the open content-addressed `KodeIcon` source for this panel.
    pub(crate) const fn icon_source(self) -> IconSource {
        match self {
            Self::Project => KodeIcon::Project.source(),
            Self::Search => KodeIcon::Search.source(),
            Self::Commit => KodeIcon::GitCommit.source(),
            Self::Outline => KodeIcon::Outline.source(),
            Self::Git => KodeIcon::GitBranch.source(),
            Self::Terminal => KodeIcon::Terminal.source(),
            Self::Problems => KodeIcon::Problems.source(),
            Self::Output => KodeIcon::Output.source(),
            Self::Plugins => KodeIcon::Plugins.source(),
            Self::Notifications => KodeIcon::Notifications.source(),
            Self::Preview => KodeIcon::Preview.source(),
        }
    }

    /// Returns the requested v7 default stripe zone.
    pub(crate) const fn default_zone(self) -> StripeZone {
        match self {
            Self::Project | Self::Search | Self::Commit => StripeZone::LeftTop,
            Self::Git | Self::Terminal | Self::Problems | Self::Output => StripeZone::LeftBottom,
            Self::Outline | Self::Plugins | Self::Preview => StripeZone::RightTop,
            Self::Notifications => StripeZone::RightBottom,
        }
    }
}

/// Logical dock destination, independent from the stripe's physical zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockArea {
    Left,
    Right,
    Bottom,
}

impl DockArea {
    pub(crate) const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Bottom];

    /// Returns the stable route representation.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Left => 0,
            Self::Right => 1,
            Self::Bottom => 2,
        }
    }

    /// Decodes a dock destination without panicking on invalid input.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Left),
            1 => Some(Self::Right),
            2 => Some(Self::Bottom),
            _ => None,
        }
    }
}

/// Physical stripe zone. `LeftBottom` intentionally maps to the independent bottom dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StripeZone {
    LeftTop,
    LeftBottom,
    RightTop,
    RightBottom,
}

impl StripeZone {
    /// Maps a physical zone to its dock destination using the v7 prototype contract.
    pub(crate) const fn dock_area(self) -> DockArea {
        match self {
            Self::LeftTop => DockArea::Left,
            Self::RightTop | Self::RightBottom => DockArea::Right,
            Self::LeftBottom => DockArea::Bottom,
        }
    }
}

/// One panel's persistent stripe placement and hidden state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PanelPlacement {
    pub(crate) zone: StripeZone,
    pub(crate) hidden: bool,
}

/// Open state and active tool for one independent dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockState {
    pub(crate) open: bool,
    pub(crate) active: PanelId,
}

/// Commit list grouping mode; switching modes never mutates the Git index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CommitGroup {
    #[default]
    Status,
    Directory,
    Flat,
}

/// Interactive confirmation prompt shown inside the Commit panel before staging/unstaging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitActionPrompt {
    /// Shown when clicking a partially staged (`◩`) file checkbox.
    PartiallyStaged { path: String },
    /// Shown when checking a file that currently has unsaved edits in an open editor tab.
    DirtyOpenFile { path: String },
}

/// Retry banner state bound strictly to a commit OID whose push failed or was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingPushRetry {
    pub(crate) oid: String,
    pub(crate) remote: String,
    pub(crate) branch: String,
    pub(crate) reason: String,
    pub(crate) rejected: bool,
}

/// Guidance banner shown when `git pull --ff-only` cannot fast-forward cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdatePromptState {
    pub(crate) title: &'static str,
    pub(crate) message: String,
}
