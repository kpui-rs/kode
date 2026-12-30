// @author kongweiguang
#![deny(unsafe_code)]

//! Cached `O(dirty_files * depth)` upward Git status propagation for Explorer parent directories.
//!
//! Rebuilds strictly when the backing Git snapshot `Arc` identities change so per-frame emission
//! performs only `O(log(dirty_dirs))` lookups with zero full-tree or linear entry scans.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use kode_core::workspace::GitFileStatus;
use kode_git::{ChangeTreeEntry, FolderStateSummary};
use kpui::prelude::StyleId;

use crate::workbench_app::controller::git_multi_repo::{
    GitMultiRepoUi, entry_file_status, normalize_repo_prefix,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::theme::UiTheme;

/// Cached upward-propagated directory Git statuses guarded by `Weak` identities to avoid ABA reuse.
#[derive(Default)]
struct GitDirStatusCache {
    commit_folders: Weak<BTreeMap<String, FolderStateSummary>>,
    commit_entries: Option<Weak<[ChangeTreeEntry]>>,
    multi_groups: Vec<(String, Weak<[ChangeTreeEntry]>)>,
    dir_statuses: BTreeMap<String, GitFileStatus>,
    root_dirty: bool,
    #[cfg(test)]
    rebuilds: u64,
}

thread_local! {
    static GIT_DIR_STATUS_CACHE: RefCell<GitDirStatusCache> =
        RefCell::new(GitDirStatusCache::default());
}

/// Priority rank used when propagating Git status upward to ancestor directories.
///
/// Enforces `Conflict > Modified (incl. Deleted) > Added > Untracked > Clean/Ignored`.
#[must_use]
pub(super) const fn dir_status_priority(status: GitFileStatus) -> u8 {
    match status {
        GitFileStatus::Clean | GitFileStatus::Ignored => 0,
        GitFileStatus::Untracked => 1,
        GitFileStatus::Added => 2,
        GitFileStatus::Modified | GitFileStatus::Deleted => 3,
        GitFileStatus::Conflict => 4,
    }
}

/// Maps a child file's Git status to the status propagated upward to ancestor directories.
///
/// A deleted file modifies its parent directory rather than marking the directory conflicted.
#[must_use]
pub(super) const fn propagated_dir_status(status: GitFileStatus) -> Option<GitFileStatus> {
    match status {
        GitFileStatus::Conflict => Some(GitFileStatus::Conflict),
        GitFileStatus::Modified | GitFileStatus::Deleted => Some(GitFileStatus::Modified),
        GitFileStatus::Added => Some(GitFileStatus::Added),
        GitFileStatus::Untracked => Some(GitFileStatus::Untracked),
        GitFileStatus::Clean | GitFileStatus::Ignored => None,
    }
}

/// Returns the higher-priority Git status when merging directory status signals.
#[must_use]
pub(super) const fn merge_dir_status(
    current: GitFileStatus,
    incoming: GitFileStatus,
) -> GitFileStatus {
    if dir_status_priority(incoming) > dir_status_priority(current) {
        incoming
    } else {
        current
    }
}

/// Propagates dirty file statuses upward along every `/` ancestor prefix in `O(dirty_files * depth)`.
///
/// Keeps the root key `""` out of the returned map so depth-0 workspace root labels stay calm
/// body ink, while returning `root_dirty` separately so the root row still shows its dirty dot.
#[must_use]
pub(super) fn build_propagated_dir_statuses(
    commit_folders: &BTreeMap<String, FolderStateSummary>,
    commit_entries: &[ChangeTreeEntry],
    multi: Option<&GitMultiRepoUi>,
) -> (BTreeMap<String, GitFileStatus>, bool) {
    let mut map: BTreeMap<String, GitFileStatus> = BTreeMap::new();
    let mut root_dirty = false;

    for entry in commit_entries {
        if let Some(status) = propagated_dir_status(entry_file_status(entry)) {
            root_dirty = true;
            propagate_path_ancestors(&mut map, entry.path(), status);
        }
    }

    for (folder, summary) in commit_folders {
        let trimmed = normalize_dir_key(folder);
        if summary.conflicts() > 0 {
            root_dirty = true;
            if !trimmed.is_empty() {
                insert_dir_status(&mut map, &trimmed, GitFileStatus::Conflict);
                propagate_path_ancestors(&mut map, &trimmed, GitFileStatus::Conflict);
            }
        } else if !trimmed.is_empty() && commit_entries.is_empty() {
            root_dirty = true;
            insert_dir_status(&mut map, &trimmed, GitFileStatus::Modified);
            propagate_path_ancestors(&mut map, &trimmed, GitFileStatus::Modified);
        } else if !folder.is_empty() || summary.total() > 0 {
            root_dirty = true;
        }
    }

    if let Some(multi_ui) = multi
        && multi_ui.is_multi_repo()
    {
        for group in &multi_ui.commit_groups {
            if group.entries.is_empty() {
                continue;
            }
            let prefix = normalize_repo_prefix(&group.relative_path);
            for entry in group.entries.iter() {
                let Some(status) = propagated_dir_status(entry_file_status(entry)) else {
                    continue;
                };
                root_dirty = true;
                if prefix.is_empty() {
                    propagate_path_ancestors(&mut map, entry.path(), status);
                } else {
                    let rel = entry.path().replace('\\', "/");
                    let full = format!("{prefix}/{rel}");
                    propagate_path_ancestors(&mut map, &full, status);
                }
            }
        }
    }

    (map, root_dirty)
}

/// Inserts `status` into every ancestor directory prefix of `path` (excluding `""`).
fn propagate_path_ancestors(
    map: &mut BTreeMap<String, GitFileStatus>,
    path: &str,
    status: GitFileStatus,
) {
    let normalized = path.replace('\\', "/");
    let mut remainder = normalized.trim_end_matches('/');
    while let Some((dir, _)) = remainder.rsplit_once('/') {
        if dir.is_empty() {
            break;
        }
        insert_dir_status(map, dir, status);
        remainder = dir;
    }
}

/// Merges `status` into `map[dir]`, preserving the highest-priority status signal.
fn insert_dir_status(map: &mut BTreeMap<String, GitFileStatus>, dir: &str, status: GitFileStatus) {
    if let Some(existing) = map.get_mut(dir) {
        *existing = merge_dir_status(*existing, status);
    } else {
        map.insert(dir.to_owned(), status);
    }
}

/// Normalizes a directory path to forward slashes with no trailing slash.
fn normalize_dir_key(path: &str) -> std::borrow::Cow<'_, str> {
    if path.contains('\\') {
        std::borrow::Cow::Owned(path.replace('\\', "/").trim_end_matches('/').to_owned())
    } else {
        std::borrow::Cow::Borrowed(path.trim_end_matches('/'))
    }
}

/// Returns whether a cached `Weak` still points to the exact live `Arc` instance.
fn weak_matches_arc<T: ?Sized>(weak: &Weak<T>, arc: &Arc<T>) -> bool {
    weak.upgrade().is_some_and(|live| Arc::ptr_eq(&live, arc))
}

/// Refreshes the thread-local cache only when any backing Git snapshot `Arc` changed.
fn ensure_cache_current(cache: &mut GitDirStatusCache, context: &RenderContext<'_>) {
    let folders = &context.view.commit_folders;
    let entries = &context.view.commit_entries;
    let multi = &context.shell.w6.git_multi;
    let multi_active = multi.is_multi_repo();

    let multi_matches = if multi_active {
        cache.multi_groups.len() == multi.commit_groups.len()
            && cache
                .multi_groups
                .iter()
                .zip(multi.commit_groups.iter())
                .all(|((pfx, weak), grp)| {
                    pfx == &grp.relative_path && weak_matches_arc(weak, &grp.entries)
                })
    } else {
        cache.multi_groups.is_empty()
    };

    let entries_match = cache
        .commit_entries
        .as_ref()
        .is_some_and(|weak| weak_matches_arc(weak, entries));
    if weak_matches_arc(&cache.commit_folders, folders) && entries_match && multi_matches {
        return;
    }

    let (dir_statuses, root_dirty) =
        build_propagated_dir_statuses(folders, entries, multi_active.then_some(multi));
    cache.commit_folders = Arc::downgrade(folders);
    cache.commit_entries = Some(Arc::downgrade(entries));
    cache.multi_groups = if multi_active {
        multi
            .commit_groups
            .iter()
            .map(|grp| (grp.relative_path.clone(), Arc::downgrade(&grp.entries)))
            .collect()
    } else {
        Vec::new()
    };
    cache.dir_statuses = dir_statuses;
    cache.root_dirty = root_dirty;
    #[cfg(test)]
    {
        cache.rebuilds = cache.rebuilds.saturating_add(1);
    }
}

/// Looks up the propagated `(status, is_dirty)` for a directory in `O(log(dirty_dirs))`.
#[must_use]
pub(super) fn lookup_dir_git_status(
    context: &RenderContext<'_>,
    dir_path: &str,
) -> (GitFileStatus, bool) {
    let key = normalize_dir_key(dir_path);
    GIT_DIR_STATUS_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        ensure_cache_current(&mut cache, context);
        if key.is_empty() {
            return (GitFileStatus::Clean, cache.root_dirty);
        }
        match cache.dir_statuses.get(key.as_ref()).copied() {
            Some(status) => (status, true),
            None => (GitFileStatus::Clean, false),
        }
    })
}

/// Distinguishes file labels from directory labels for `.gitignore`-specific dimming rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowLabelKind {
    File,
    Directory,
}

/// Resolves base-sized label ink for files and directories with WCAG AA+ selection contrast.
///
/// On Dark selected rows (`#2E436E`), text stays crisp white (`9.79:1`). On Light selected rows
/// (`#C9DDFD`), conflicts route through `explorer_git_deleted` (`#B81612`, `4.82:1`) instead of
/// `err` (`#C41A16`, `4.35:1`) so every Git status stays above WCAG AA (`>= 4.5:1`).
#[must_use]
pub(super) fn row_label_git_style(
    context: &RenderContext<'_>,
    label: &str,
    status: GitFileStatus,
    kind: RowLabelKind,
    is_selected: bool,
) -> StyleId {
    let text = &context.styles.text;
    let is_dark = context.shell.theme == UiTheme::Dark;
    if is_selected && is_dark {
        return text.white;
    }
    if (kind == RowLabelKind::File && super::row_helpers::is_dimmed_filename(label))
        || status == GitFileStatus::Ignored
    {
        return text.explorer_git_ignored;
    }
    let conflict_style = if is_selected && !is_dark {
        text.explorer_git_deleted
    } else {
        text.explorer_git_conflict
    };
    match status {
        GitFileStatus::Clean => text.body,
        GitFileStatus::Added => text.explorer_git_added,
        GitFileStatus::Modified => text.explorer_git_modified,
        GitFileStatus::Deleted => text.explorer_git_deleted,
        GitFileStatus::Untracked => {
            if is_selected && !is_dark {
                text.explorer_git_added
            } else {
                text.explorer_git_untracked
            }
        }
        GitFileStatus::Ignored => text.explorer_git_ignored,
        GitFileStatus::Conflict => conflict_style,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn propagate_pairs(pairs: &[(&str, GitFileStatus)]) -> (BTreeMap<String, GitFileStatus>, bool) {
        let mut map = BTreeMap::new();
        let mut root_dirty = false;
        for &(path, raw_status) in pairs {
            if let Some(status) = propagated_dir_status(raw_status) {
                root_dirty = true;
                propagate_path_ancestors(&mut map, path, status);
            }
        }
        (map, root_dirty)
    }

    #[test]
    fn priority_enforces_conflict_over_modified_over_added_over_untracked() {
        assert_eq!(
            merge_dir_status(GitFileStatus::Untracked, GitFileStatus::Added),
            GitFileStatus::Added
        );
        assert_eq!(
            merge_dir_status(GitFileStatus::Added, GitFileStatus::Modified),
            GitFileStatus::Modified
        );
        assert_eq!(
            merge_dir_status(GitFileStatus::Modified, GitFileStatus::Conflict),
            GitFileStatus::Conflict
        );
        assert_eq!(
            merge_dir_status(GitFileStatus::Conflict, GitFileStatus::Untracked),
            GitFileStatus::Conflict
        );
        assert_eq!(
            propagated_dir_status(GitFileStatus::Deleted),
            Some(GitFileStatus::Modified)
        );
        assert_eq!(propagated_dir_status(GitFileStatus::Ignored), None);
        assert_eq!(propagated_dir_status(GitFileStatus::Clean), None);
    }

    #[test]
    fn propagates_nested_and_compacted_dirs_with_exact_priority() {
        let (map, root_dirty) = propagate_pairs(&[
            ("docs/new_dir/note.md", GitFileStatus::Untracked),
            ("src/added/new.rs", GitFileStatus::Added),
            ("src/nested/deep/file.rs", GitFileStatus::Modified),
            ("deleted_only/gone.rs", GitFileStatus::Deleted),
            ("src/conflict_pkg/mod.rs", GitFileStatus::Conflict),
            ("clean_dir/ignored.log", GitFileStatus::Ignored),
        ]);
        assert!(root_dirty);
        assert!(!map.contains_key(""));
        assert_eq!(map.get("docs"), Some(&GitFileStatus::Untracked));
        assert_eq!(map.get("docs/new_dir"), Some(&GitFileStatus::Untracked));
        assert_eq!(map.get("src/added"), Some(&GitFileStatus::Added));
        assert_eq!(map.get("src/nested"), Some(&GitFileStatus::Modified));
        assert_eq!(map.get("src/nested/deep"), Some(&GitFileStatus::Modified));
        assert_eq!(map.get("deleted_only"), Some(&GitFileStatus::Modified));
        assert_eq!(map.get("src/conflict_pkg"), Some(&GitFileStatus::Conflict));
        assert_eq!(map.get("src"), Some(&GitFileStatus::Conflict));
        assert_eq!(map.get("clean_dir"), None);
    }

    #[test]
    fn windows_backslashes_normalize_during_ancestor_propagation() {
        let (map, root_dirty) = propagate_pairs(&[(r"src\nested\lib.rs", GitFileStatus::Modified)]);
        assert!(root_dirty);
        assert_eq!(map.get("src"), Some(&GitFileStatus::Modified));
        assert_eq!(map.get("src/nested"), Some(&GitFileStatus::Modified));
    }

    #[test]
    fn multi_repo_entries_propagate_with_workspace_prefix() {
        use crate::workbench_app::controller::git_multi_repo::{
            GitMultiRepoUi, GitRepoUiEntry, RepoCommitGroupUi,
        };
        let dir = std::env::temp_dir().join(format!(
            "kode-w30-dir-git-multi-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let sub = dir.join("services/api");
        let _ = std::fs::create_dir_all(sub.join("src"));
        let _ = std::fs::write(sub.join("src/handler.rs"), "pub fn ok() {}\n");
        let _ = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&sub)
            .status();
        let entries = kode_git::GitCliRepo::open(&sub)
            .ok()
            .and_then(|repo| repo.status().ok())
            .map(|snap| kode_git::build_change_entries(snap.entries()))
            .unwrap_or_default();
        if !entries.is_empty() {
            let multi = GitMultiRepoUi {
                repos: vec![GitRepoUiEntry::default(), GitRepoUiEntry::default()],
                commit_groups: vec![RepoCommitGroupUi {
                    relative_path: "services/api".to_owned(),
                    entries: Arc::from(entries),
                    ..RepoCommitGroupUi::default()
                }],
                ..GitMultiRepoUi::default()
            };
            let (map, root_dirty) =
                build_propagated_dir_statuses(&BTreeMap::new(), &[], Some(&multi));
            assert!(root_dirty);
            assert_eq!(map.get("services"), Some(&GitFileStatus::Untracked));
            assert_eq!(map.get("services/api"), Some(&GitFileStatus::Untracked));
            assert_eq!(map.get("services/api/src"), Some(&GitFileStatus::Untracked));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn synthetic_commit_folders_still_mark_dirty_and_conflict() {
        let mut folders = BTreeMap::new();
        folders.insert("src".to_owned(), FolderStateSummary::default());
        let (map, root_dirty) = build_propagated_dir_statuses(&folders, &[], None);
        assert!(root_dirty);
        assert_eq!(map.get("src"), Some(&GitFileStatus::Modified));
    }

    #[test]
    fn light_and_dark_selected_row_git_colors_meet_wcag_aa() {
        let lum = |c: kpui::types::Color| {
            let [r, g, b, _] = c.to_rgba8_premul();
            let lin = |ch: u8| {
                let v = f32::from(ch) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
        };
        let cr = |a: kpui::types::Color, b: kpui::types::Color| {
            let (l1, l2) = (lum(a), lum(b));
            (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
        };
        let light = UiTheme::Light.colors();
        let light_sel = crate::workbench_app::chrome::layout::docks::explorer_selected_row_bg(
            UiTheme::Light,
            light,
        );
        for (name, fg) in [
            ("body", light.text_body),
            ("git_m", light.git_m),
            ("git_a", light.git_a),
            ("git_d_conflict", light.git_d),
            ("ignored_dim", light.text_dim),
        ] {
            let ratio = cr(fg, light_sel);
            assert!(
                ratio >= 4.5,
                "Light selected {name} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
            );
        }
        let dark = UiTheme::Dark.colors();
        let dark_sel = crate::workbench_app::chrome::layout::docks::explorer_selected_row_bg(
            UiTheme::Dark,
            dark,
        );
        assert!(
            cr(kpui::types::Color::WHITE, dark_sel) >= 7.0,
            "Dark selected white text must clear WCAG AAA 7.0:1"
        );
        for (name, fg) in [("git_m", dark.git_m), ("git_a", dark.git_a), ("dim", dark.text_dim)] {
            assert!(
                cr(fg, dark.dock) >= 4.5,
                "Dark unselected {name} must clear WCAG AA 4.5:1 on dock"
            );
        }
    }
}
