// @author kongweiguang
#![deny(unsafe_code)]

//! Precomputed canonical matching and existence cache for Project Switcher rows.

use std::cell::RefCell;
use std::collections::HashMap;

use kode_core::recent_workspaces::RecentWorkspaceEntry;

#[derive(Default)]
struct SwitcherPathCache {
    active_root: String,
    /// Maps raw entry path -> `(is_active, missing_on_disk)`.
    entries: HashMap<String, (bool, bool)>,
}

thread_local! {
    static SWITCHER_PATH_CACHE: RefCell<Option<SwitcherPathCache>> = const { RefCell::new(None) };
}

/// Refreshes cached canonical workspace matching and `exists` probes off hot `emit`.
pub(crate) fn refresh_path_cache(entries: &[RecentWorkspaceEntry], active_root: &str) {
    let active_norm = super::normalize_workspace_key(active_root);
    let active_canon = std::fs::canonicalize(kode_core::strip_verbatim_prefix(active_root).as_ref())
        .map(|p| super::normalize_workspace_key(&p.to_string_lossy()))
        .unwrap_or_default();
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        let is_active = is_active_workspace_with_canon(&entry.path, &active_norm, &active_canon);
        let missing = !is_active && super::path_missing(&entry.path);
        map.insert(entry.path.clone(), (is_active, missing));
    }
    SWITCHER_PATH_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(SwitcherPathCache {
            active_root: active_root.to_owned(),
            entries: map,
        });
    });
}

/// Looks up precomputed `(is_active, missing)` for `path` without touching the filesystem.
pub(super) fn cached_entry_flags(path: &str, active_root: &str) -> (bool, bool) {
    let fast_active = super::normalize_workspace_key(path)
        .eq_ignore_ascii_case(&super::normalize_workspace_key(active_root));
    if fast_active {
        return (true, false);
    }
    SWITCHER_PATH_CACHE.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|cache| cache.active_root == active_root)
            .and_then(|cache| cache.entries.get(path).copied())
            .unwrap_or((false, false))
    })
}

fn is_active_workspace_with_canon(path: &str, active_norm: &str, active_canon: &str) -> bool {
    let candidate = super::normalize_workspace_key(path);
    if candidate.eq_ignore_ascii_case(active_norm) {
        return true;
    }
    if candidate.is_empty() || active_norm.is_empty() || active_canon.is_empty() {
        return false;
    }
    std::fs::canonicalize(kode_core::strip_verbatim_prefix(path).as_ref())
        .map(|left| {
            super::normalize_workspace_key(&left.to_string_lossy()).eq_ignore_ascii_case(active_canon)
        })
        .unwrap_or(false)
}
