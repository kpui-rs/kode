// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 Git Log state models for inline tag creation, branch context menu, deletion confirm, and sort order.

use std::path::PathBuf;

use kode_git::GitRefKind;

use crate::workbench_app::i18n::tr;

/// Sort order applied when projecting loaded commits inside the Git Log graph table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum GitLogSortOrder {
    /// Newest commits appear at the top (default Git log order).
    #[default]
    NewestFirst,
    /// Oldest commits appear at the top (reversed display order).
    OldestFirst,
}

impl GitLogSortOrder {
    /// Toggles between newest-first and oldest-first ordering.
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::NewestFirst => Self::OldestFirst,
            Self::OldestFirst => Self::NewestFirst,
        }
    }

    /// Returns the localized accessible label describing the active sort mode.
    pub(crate) fn label(self) -> String {
        match self {
            Self::NewestFirst => tr("git-w22-sort-newest"),
            Self::OldestFirst => tr("git-w22-sort-oldest"),
        }
    }

    /// Returns `true` when commits should be displayed oldest-first.
    #[must_use]
    pub(crate) const fn is_oldest_first(self) -> bool {
        matches!(self, Self::OldestFirst)
    }
}

/// Inline prompt state backing the commit context menu `New Tag…` action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TagPromptState {
    pub(crate) target_oid: String,
    pub(crate) short_oid: String,
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_gen: u64,
    pub(crate) input: String,
    pub(crate) error: Option<String>,
}

/// Typed action offered by the left Branch/Tag tree right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BranchMenuAction {
    Checkout,
    NewBranchFromHere,
    MergeIntoCurrent,
    Delete,
}

impl BranchMenuAction {
    /// Canonical display order inside the Branch/Tag context menu.
    pub(crate) const ALL: [Self; 4] = [
        Self::Checkout,
        Self::NewBranchFromHere,
        Self::MergeIntoCurrent,
        Self::Delete,
    ];

    /// Returns the localized label for this branch menu item.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Checkout => tr("git-branch-menu-checkout"),
            Self::NewBranchFromHere => tr("git-menu-branch-here"),
            Self::MergeIntoCurrent => tr("git-w22-branch-merge"),
            Self::Delete => tr("git-w22-branch-delete"),
        }
    }

    /// Encodes this branch menu action into a compact route offset.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Checkout => 0,
            Self::NewBranchFromHere => 1,
            Self::MergeIntoCurrent => 2,
            Self::Delete => 3,
        }
    }

    /// Decodes a compact route offset back into a typed branch menu action.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Checkout),
            1 => Some(Self::NewBranchFromHere),
            2 => Some(Self::MergeIntoCurrent),
            3 => Some(Self::Delete),
            _ => None,
        }
    }
}

/// Active right-click context menu anchored to one Branch/Tag tree row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchMenuState {
    pub(crate) ref_index: usize,
    pub(crate) name: String,
    pub(crate) full_ref: String,
    pub(crate) kind: GitRefKind,
    pub(crate) is_current: bool,
    pub(crate) repo_root: PathBuf,
}

/// Pending confirmation guard before deleting a branch or tag from the Git Log tree or rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchDeleteConfirmState {
    pub(crate) name: String,
    pub(crate) full_ref: String,
    pub(crate) is_tag: bool,
    pub(crate) repo_root: PathBuf,
}

/// Formats a Unix UTC timestamp (seconds) as `YYYY-MM-DD` using Howard Hinnant's civil algorithm.
pub(crate) fn format_epoch_date_utc(epoch_secs: i64) -> String {
    const SECS_PER_DAY: i64 = 86_400;
    let days = epoch_secs.div_euclid(SECS_PER_DAY);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}")
}

/// Formats a Unix UTC timestamp (seconds) as an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
///
/// Used by Git Log date presets so relative ranges such as `Last 24 hours` filter accurately
/// against commit timestamps rather than truncating to midnight.
pub(crate) fn format_epoch_iso_utc(epoch_secs: i64) -> String {
    const SECS_PER_DAY: i64 = 86_400;
    let date = format_epoch_date_utc(epoch_secs);
    let secs_of_day = epoch_secs.rem_euclid(SECS_PER_DAY);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    format!("{date}T{hour:02}:{minute:02}:{second:02}Z")
}
