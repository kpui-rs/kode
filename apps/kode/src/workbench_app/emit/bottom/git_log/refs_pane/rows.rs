// @author kongweiguang

//! Winc Branches pane grouping and `/`-split hierarchy builder (`Favorites`, `Recent`, `Other`,
//! `Remote`, `Tags` with zero standalone `HEAD` section).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use kode_git::{GitRefEntry, GitRefKind};

use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::tr;

/// One flattened row emitted inside the Winc Branches pane.
#[derive(Debug)]
pub(super) enum RefRow<'a> {
    Header {
        title: String,
        id: u64,
        count: usize,
        kind: GitRefKind,
        collapsed: bool,
    },
    Folder {
        label: String,
        depth: usize,
        id: u64,
    },
    Entry {
        index: usize,
        entry: &'a GitRefEntry,
        label: String,
        depth: usize,
        is_favorite: bool,
    },
}

/// Collects visible rows in Winc order: `Favorites`, `Recent` / `Other` (locals), `Remote`, `Tags`
/// with NO `"HEAD (Current Branch)"` section and `/`-split folder hierarchy.
pub(super) fn collect_ref_rows_winc<'a>(
    refs: &'a [GitRefEntry],
    query: &str,
    collapsed_mask: u8,
    favorites: &BTreeSet<String>,
    recent: &VecDeque<String>,
) -> Vec<RefRow<'a>> {
    let needle = query.trim().to_lowercase();
    let mut fav_items = Vec::new();
    let mut recent_locals = Vec::new();
    let mut other_locals = Vec::new();
    let mut remotes = Vec::new();
    let mut tags = Vec::new();

    for (index, entry) in refs.iter().enumerate() {
        // Winc omits the standalone "HEAD (Current Branch)" group; current branch shows an accent checkmark.
        if entry.kind == GitRefKind::Head || !ref_matches(entry, &needle) {
            continue;
        }
        let is_fav = favorites.contains(&entry.full_ref);
        if is_fav {
            fav_items.push((index, entry));
        }
        match entry.kind {
            GitRefKind::Local if !is_fav => {
                if recent.iter().any(|r| r == &entry.name || r == &entry.full_ref) {
                    recent_locals.push((index, entry));
                } else {
                    other_locals.push((index, entry));
                }
            }
            GitRefKind::Remote if !is_fav => remotes.push((index, entry)),
            GitRefKind::Tag => tags.push((index, entry)),
            _ => {}
        }
    }

    let mut rows = Vec::new();
    let mut next_folder_id = 50_000_u64;
    let has_recent = !recent_locals.is_empty();
    let local_collapsed = collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Local) != 0;
    let groups = [
        ("git-branch-section-favorites", 10_u64, GitRefKind::Head, fav_items, true, collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Head) != 0, true),
        ("git-branch-section-recent", 11, GitRefKind::Local, recent_locals, false, local_collapsed, true),
        (if has_recent { "git-log-ref-other" } else { "git-log-ref-local" }, 12, GitRefKind::Local, other_locals, false, local_collapsed, true),
        ("git-log-ref-remote", 13, GitRefKind::Remote, remotes, false, collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Remote) != 0, true),
        ("git-log-ref-tag", 14, GitRefKind::Tag, tags, false, collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Tag) != 0, false),
    ];
    for (title_key, id, kind, items, is_fav, collapsed, split_folders) in groups {
        push_group(&mut rows, (tr(title_key), id, kind, is_fav, collapsed, split_folders), items, &mut next_folder_id);
    }
    rows
}

fn push_group<'a>(
    out: &mut Vec<RefRow<'a>>,
    (title, id, kind, is_favorite, collapsed, split_folders): (String, u64, GitRefKind, bool, bool, bool),
    items: Vec<(usize, &'a GitRefEntry)>,
    next_folder_id: &mut u64,
) {
    if items.is_empty() {
        return;
    }
    out.push(RefRow::Header {
        title,
        id,
        count: items.len(),
        kind,
        collapsed,
    });
    if collapsed {
        return;
    }
    if split_folders {
        push_hierarchical_entries(out, items, is_favorite, next_folder_id);
    } else {
        for (index, entry) in items {
            out.push(RefRow::Entry {
                index,
                entry,
                label: entry.name.clone(),
                depth: 0,
                is_favorite,
            });
        }
    }
}

/// Inserts `/`-split folder rows with compact `depth` indentation and zero vertical guides.
fn push_hierarchical_entries<'a>(
    out: &mut Vec<RefRow<'a>>,
    items: Vec<(usize, &'a GitRefEntry)>,
    is_favorite: bool,
    next_folder_id: &mut u64,
) {
    let mut folders: BTreeMap<String, Vec<(usize, &'a GitRefEntry, String)>> = BTreeMap::new();
    let mut roots = Vec::new();
    for (index, entry) in items {
        if let Some((dir, leaf)) = entry.name.split_once('/') {
            folders
                .entry(dir.to_owned())
                .or_default()
                .push((index, entry, leaf.to_owned()));
        } else {
            roots.push((index, entry));
        }
    }
    for (index, entry) in roots {
        out.push(RefRow::Entry {
            index,
            entry,
            label: entry.name.clone(),
            depth: 0,
            is_favorite,
        });
    }
    for (folder, children) in folders {
        let id = *next_folder_id;
        *next_folder_id += 1;
        out.push(RefRow::Folder {
            label: folder,
            depth: 0,
            id,
        });
        for (index, entry, leaf) in children {
            out.push(RefRow::Entry {
                index,
                entry,
                label: leaf,
                depth: 1,
                is_favorite,
            });
        }
    }
}

/// Case-insensitive substring match across display name and full ref path.
pub(super) fn ref_matches(entry: &GitRefEntry, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    entry.name.to_lowercase().contains(needle) || entry.full_ref.to_lowercase().contains(needle)
}
