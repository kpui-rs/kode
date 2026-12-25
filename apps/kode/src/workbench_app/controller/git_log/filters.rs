// @author kongweiguang

//! Clock helper and re-exports for the 4 interactive Git Log filter dropdowns.

use std::time::{SystemTime, UNIX_EPOCH};

pub(super) use crate::workbench_app::emit::bottom::git_log::log_models::{
    DatePreset, FilterCandidates, GitLogFilterDropdown, count_active_filters,
};

/// Returns the current wall-clock Unix timestamp in seconds (clamped non-negative).
pub(crate) fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}
