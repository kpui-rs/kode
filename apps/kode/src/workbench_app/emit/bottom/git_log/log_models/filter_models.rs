// @author kongweiguang
#![deny(unsafe_code)]

//! Pure filter-bar dropdown models, date presets, and candidate builders for Git Log.

use std::collections::BTreeSet;

use kode_git::{CommitDetails, GitLogCommit, GitLogFilter, GitRefEntry, GitRefKind};

use super::VirtualUncommittedRow;
use super::branch_models::format_epoch_iso_utc;
use crate::workbench_app::i18n::tr;

const MAX_FILTER_CANDIDATES: usize = 64;
const SECS_PER_DAY: i64 = 86_400;

/// Active filter dropdown popover inside the Git Log filter toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum GitLogFilterDropdown {
    #[default]
    None,
    Branch,
    Author,
    Date,
    Path,
}

impl GitLogFilterDropdown {
    /// Returns the localized chip label for this dropdown.
    pub(crate) fn label(self) -> String {
        match self {
            Self::None => String::new(),
            Self::Branch => tr("git-filter-branch"),
            Self::Author => tr("git-filter-user"),
            Self::Date => tr("git-filter-date"),
            Self::Path => tr("git-w21-paths"),
        }
    }

    /// Returns `true` when any dropdown popover is currently open.
    pub(crate) const fn is_open(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Encodes this dropdown as a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Branch => 1,
            Self::Author => 2,
            Self::Date => 3,
            Self::Path => 4,
        }
    }

    /// Decodes a route payload into a typed dropdown selector.
    #[allow(
        dead_code,
        reason = "Wired by Integration Owner when shared messages.rs adds Git Log dropdown route variants."
    )]
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Branch),
            2 => Some(Self::Author),
            3 => Some(Self::Date),
            4 => Some(Self::Path),
            _ => None,
        }
    }
}

/// Built-in localized date range presets for the Date filter dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DatePreset {
    #[default]
    All,
    Last24Hours,
    Last7Days,
    Last30Days,
}

impl DatePreset {
    /// Canonical dropdown display order matching route payload indices `0..=3`.
    pub(crate) const ALL: [Self; 4] = [
        Self::All,
        Self::Last24Hours,
        Self::Last7Days,
        Self::Last30Days,
    ];

    /// Returns the localized label shown inside the date dropdown and active chip.
    pub(crate) fn label(self) -> String {
        match self {
            Self::All => tr("git-date-all"),
            Self::Last24Hours => tr("git-date-24h"),
            Self::Last7Days => tr("git-date-7d"),
            Self::Last30Days => tr("git-date-30d"),
        }
    }

    /// Encodes this preset as a compact route payload matching its index in [`Self::ALL`].
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::All => 0,
            Self::Last24Hours => 1,
            Self::Last7Days => 2,
            Self::Last30Days => 3,
        }
    }

    /// Returns `true` when this preset restricts commits to a relative time window.
    #[must_use]
    pub(crate) const fn is_active(self) -> bool {
        !matches!(self, Self::All)
    }

    /// Computes an inclusive ISO-8601 UTC start timestamp relative to `now_epoch_secs`.
    pub(crate) fn to_date_from(self, now_epoch_secs: i64) -> Option<String> {
        let secs_back = match self {
            Self::All => return None,
            Self::Last24Hours => SECS_PER_DAY,
            Self::Last7Days => 7_i64.saturating_mul(SECS_PER_DAY),
            Self::Last30Days => 30_i64.saturating_mul(SECS_PER_DAY),
        };
        let target_secs = now_epoch_secs.saturating_sub(secs_back);
        Some(format_epoch_iso_utc(target_secs))
    }
}

/// Deduplicated candidate lists populating the 4 interactive Git Log filter dropdowns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilterCandidates {
    pub(crate) branches: Vec<String>,
    pub(crate) local_branches: Vec<String>,
    pub(crate) remote_branches: Vec<String>,
    pub(crate) authors: Vec<String>,
    pub(crate) date_presets: Vec<(DatePreset, Option<String>)>,
    pub(crate) repo_paths: Vec<String>,
    pub(crate) paths: Vec<String>,
}

/// Extra context supplied by `GitLogController` so active filters never hide sibling options.
pub(crate) struct FilterCandidateContext<'a> {
    pub(crate) refs: &'a [GitRefEntry],
    pub(crate) commits: &'a [GitLogCommit],
    pub(crate) known_authors: &'a BTreeSet<String>,
    pub(crate) selected_details: Option<&'a CommitDetails>,
    pub(crate) virtual_uncommitted: Option<&'a VirtualUncommittedRow>,
    pub(crate) known_paths: &'a BTreeSet<String>,
    pub(crate) repo_folders: &'a [String],
    pub(crate) now_epoch_secs: i64,
}

impl FilterCandidates {
    /// Builds grouped, deduplicated candidates preserving previously seen authors and folders.
    pub(crate) fn build_with_context(ctx: FilterCandidateContext<'_>) -> Self {
        let (mut local_set, mut remote_set, mut branch_set) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for entry in ctx.refs {
            let trimmed = entry.name.trim();
            if entry.kind == GitRefKind::Head || trimmed.is_empty() {
                continue;
            }
            match entry.kind {
                GitRefKind::Local => {
                    local_set.insert(trimmed.to_owned());
                    branch_set.insert(trimmed.to_owned());
                }
                GitRefKind::Remote => {
                    remote_set.insert(trimmed.to_owned());
                    branch_set.insert(trimmed.to_owned());
                }
                _ => {
                    branch_set.insert(trimmed.to_owned());
                }
            }
        }
        let mut author_set: BTreeSet<String> = ctx.known_authors.iter().cloned().collect();
        for commit in ctx.commits {
            if !commit.author.trim().is_empty() {
                author_set.insert(commit.author.trim().to_owned());
            }
        }
        let mut repo_path_set: BTreeSet<String> = ctx
            .repo_folders
            .iter()
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .collect();
        let mut file_path_set: BTreeSet<String> = ctx.known_paths.iter().cloned().collect();
        if let Some(details) = ctx.selected_details {
            for file in &details.files {
                record_path_and_top_folder(&file.path, &mut repo_path_set, &mut file_path_set);
            }
        }
        if let Some(uncommitted) = ctx.virtual_uncommitted {
            for file in &uncommitted.files {
                record_path_and_top_folder(&file.path, &mut repo_path_set, &mut file_path_set);
            }
        }
        for path in ctx.known_paths {
            if let Some(folder) = top_level_folder(path) {
                repo_path_set.insert(folder);
            }
        }
        let date_presets = DatePreset::ALL
            .into_iter()
            .map(|preset| (preset, preset.to_date_from(ctx.now_epoch_secs)))
            .collect();
        Self {
            branches: branch_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            local_branches: local_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            remote_branches: remote_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            authors: author_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            date_presets,
            repo_paths: repo_path_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
            paths: file_path_set.into_iter().take(MAX_FILTER_CANDIDATES).collect(),
        }
    }
}

/// Extracts the first directory segment from a relative file path (ignoring root-level files).
pub(crate) fn top_level_folder(path: &str) -> Option<String> {
    let normalized = path.trim().replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    let (head, _tail) = trimmed.split_once('/')?;
    (!head.is_empty()).then(|| head.to_owned())
}

fn record_path_and_top_folder(
    raw_path: &str,
    folders: &mut BTreeSet<String>,
    files: &mut BTreeSet<String>,
) {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return;
    }
    files.insert(trimmed.to_owned());
    if let Some(folder) = top_level_folder(trimmed) {
        folders.insert(folder);
    }
}

/// Formats one filter chip label consistently across the filter bar, popovers, and tests.
pub(crate) fn format_filter_chip_label(name: &str, value: Option<&str>, compact: bool) -> String {
    if let Some(val) = value.filter(|s| !s.trim().is_empty()) {
        if compact {
            format!("{name} \u{25be}")
        } else {
            let clipped = if val.chars().count() > 14 {
                let prefix: String = val.chars().take(13).collect();
                format!("{prefix}\u{2026}")
            } else {
                val.to_owned()
            };
            format!("{name}: {clipped} \u{25be}")
        }
    } else {
        format!("{name} \u{25be}")
    }
}

/// Counts active filter dimensions so UI chips and clear-filter cues stay accurate.
pub(crate) fn count_active_filters(filter: &GitLogFilter) -> usize {
    let mut count = 0_usize;
    if !filter.query.trim().is_empty() {
        count += 1;
    }
    if filter.branch.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    if filter.author.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    if filter.date_from.as_deref().is_some_and(|s| !s.is_empty())
        || filter.date_to.as_deref().is_some_and(|s| !s.is_empty())
    {
        count += 1;
    }
    if filter.path.as_deref().is_some_and(|s| !s.is_empty()) {
        count += 1;
    }
    count
}
