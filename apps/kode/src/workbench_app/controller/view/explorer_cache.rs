// @author kongweiguang
#![deny(unsafe_code)]

//! Generation-gated Explorer row projection cache avoiding per-frame snapshot cloning.

use crate::explorer::ExplorerRow;
use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;

/// Cache key covering every input that can change Explorer row text, badges, or order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerProjectionKey {
    pub(crate) workspace_gen: u64,
    pub(crate) index_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) multi_git_rev: u64,
    pub(crate) diag_gen: u64,
    pub(crate) dirty_set_rev: u64,
    pub(crate) filter_rev: u64,
    pub(crate) compact_folders: bool,
    pub(crate) sort_mode: ExplorerSortMode,
    pub(crate) show_dotfiles: bool,
    pub(crate) folders_first: bool,
}

/// Retains propagated Explorer rows across steady-state frames for `O(visible)` slicing.
#[derive(Debug, Default)]
pub(crate) struct ExplorerProjectionCache {
    key: Option<ExplorerProjectionKey>,
    filter: String,
    rows: Vec<ExplorerRow>,
    hits: u64,
    rebuilds: u64,
}

impl ExplorerProjectionCache {
    /// Returns cached propagated rows on key match or rebuilds once via `build`.
    pub(crate) fn get_or_rebuild(
        &mut self,
        key: ExplorerProjectionKey,
        filter: &str,
        build: impl FnOnce() -> Vec<ExplorerRow>,
    ) -> &[ExplorerRow] {
        if self.key == Some(key) && self.filter == filter {
            self.hits = self.hits.saturating_add(1);
            return &self.rows;
        }
        self.rebuilds = self.rebuilds.saturating_add(1);
        self.rows = build();
        self.filter.clear();
        self.filter.push_str(filter);
        self.key = Some(key);
        &self.rows
    }

    /// Returns cumulative cache hits and rebuilds for steady-state verification.
    #[cfg(test)]
    pub(crate) const fn stats(&self) -> (u64, u64) {
        (self.hits, self.rebuilds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_cache_hits_100_percent_when_generations_hold() {
        let mut cache = ExplorerProjectionCache::default();
        let key = ExplorerProjectionKey {
            workspace_gen: 1,
            index_gen: 2,
            git_gen: 3,
            multi_git_rev: 0,
            diag_gen: 0,
            dirty_set_rev: 0,
            filter_rev: 0,
            compact_folders: true,
            sort_mode: ExplorerSortMode::Name,
            show_dotfiles: true,
            folders_first: true,
        };
        let mut build_calls = 0_usize;
        for _ in 0..100 {
            let _ = cache.get_or_rebuild(key, "", || {
                build_calls += 1;
                Vec::new()
            });
        }
        assert_eq!(build_calls, 1);
        assert_eq!(cache.stats(), (99, 1));
        let next = ExplorerProjectionKey { git_gen: 4, ..key };
        let _ = cache.get_or_rebuild(next, "", || {
            build_calls += 1;
            Vec::new()
        });
        assert_eq!(build_calls, 2);
        let type_key = ExplorerProjectionKey {
            sort_mode: ExplorerSortMode::Type,
            ..next
        };
        let _ = cache.get_or_rebuild(type_key, "", || {
            build_calls += 1;
            Vec::new()
        });
        assert_eq!(build_calls, 3);
        let hidden_key = ExplorerProjectionKey {
            show_dotfiles: false,
            ..type_key
        };
        let _ = cache.get_or_rebuild(hidden_key, "", || {
            build_calls += 1;
            Vec::new()
        });
        assert_eq!(build_calls, 4);
        let mixed_key = ExplorerProjectionKey {
            folders_first: false,
            ..hidden_key
        };
        let _ = cache.get_or_rebuild(mixed_key, "", || {
            build_calls += 1;
            Vec::new()
        });
        assert_eq!(build_calls, 5);
    }
}
