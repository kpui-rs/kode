// @author kongweiguang

//! Phase 9 W4 controller helpers: scroll prefetch entry and refs group collapse payloads.

use std::collections::BTreeSet;

use kode_git::{
    CommitChangedFile, CommitDetails, CommitFileTreeNode, GitCliRepo, GitRefEntry, GitRefKind,
    SharedGitService, build_commit_file_tree, flatten_commit_files,
};

use super::virtual_row::VirtualUncommittedRow;

/// Returns the branch filter implied by clicking a ref row (`None` for `HEAD`).
pub(crate) fn branch_filter_for_ref(entry: &GitRefEntry) -> Option<String> {
    if entry.kind == GitRefKind::Head {
        None
    } else {
        Some(entry.name.clone())
    }
}

/// Lazily opens `GitCliRepo` from the enclosing repo root so subdirectory opens stay wired.
pub(crate) fn ensure_repo(
    root: &std::path::Path,
    service: Option<&SharedGitService>,
    repo: &mut Option<GitCliRepo>,
    last_error: &mut Option<String>,
) -> Result<(), String> {
    if repo.is_none() {
        let dir = service
            .map(|svc| svc.dirs().worktree_root.clone())
            .or_else(|| {
                kode_git::resolve_git_dirs_in_ancestors(root)
                    .ok()
                    .map(|d| d.worktree_root)
            });
        *repo = dir.and_then(|d| GitCliRepo::open(&d).ok());
    }
    if repo.is_none() {
        let msg = crate::workbench_app::i18n::tr("git-repo-unavailable");
        *last_error = Some(msg.clone());
        return Err(msg);
    }
    Ok(())
}

/// Returns the bounded console entry count from the shared service snapshot.
pub(crate) fn console_entry_count(service: &SharedGitService) -> usize {
    service.console_snapshot().len()
}

/// Inputs for projecting the visible changed-file tree nodes.
pub(crate) struct FileNodesInput<'a> {
    pub(crate) details: Option<&'a CommitDetails>,
    pub(crate) uncommitted: Option<&'a VirtualUncommittedRow>,
    pub(crate) virtual_row_selected: bool,
    pub(crate) tree_mode: bool,
    pub(crate) collapsed_dirs: &'a BTreeSet<String>,
}

/// Projects visible changed-file tree nodes for either Virtual Row 0 or a selected commit.
pub(crate) fn project_file_nodes(input: FileNodesInput<'_>) -> Vec<CommitFileTreeNode> {
    if input.virtual_row_selected
        && let Some(row) = input.uncommitted
    {
        return super::virtual_row::build_virtual_file_tree(
            row,
            input.tree_mode,
            input.collapsed_dirs,
        );
    }
    let files: &[CommitChangedFile] = input.details.map_or(&[], |item| item.files.as_slice());
    if input.tree_mode {
        build_commit_file_tree(files, input.collapsed_dirs)
    } else {
        flatten_commit_files(files)
    }
}

/// High-bit sentinel range used by `GitLogSelectBranch` to toggle collapsed ref groups and modes.
pub(crate) const REF_GROUP_COLLAPSE_BASE: u64 = 1_u64 << 63;
/// Sentinel payload toggling grouped (`ref-2`) vs per-repository (`ref-3`) branch tree mode.
pub(crate) const REF_TOGGLE_GROUP_BY_REPO_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 16;
/// Sentinel payload toggling the grouped `origin` remote folder.
pub(crate) const REF_TOGGLE_ORIGIN_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 17;
/// Sentinel payload expanding all branch tree groups and repository sections.
pub(crate) const REF_EXPAND_ALL_GROUPS_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 18;
/// Sentinel payload collapsing all branch tree groups and repository sections.
pub(crate) const REF_COLLAPSE_ALL_GROUPS_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 19;
/// Sentinel range encoding per-repo branch expand/collapse toggles (`base + repo_index`).
pub(crate) const REF_REPO_EXPAND_BASE: u64 = REF_GROUP_COLLAPSE_BASE + 0x100;
/// Sentinel range selecting one repository under the `Local` section (`base + repo_index`).
pub(crate) const REF_REPO_SELECT_LOCAL_BASE: u64 = REF_GROUP_COLLAPSE_BASE + 0x1_000;
/// Sentinel range selecting one repository under the `Remote` section (`base + repo_index`).
pub(crate) const REF_REPO_SELECT_REMOTE_BASE: u64 = REF_GROUP_COLLAPSE_BASE + 0x2_000;

/// Stable bit mask for one ref group inside `WpE4State::collapsed_ref_groups`.
pub(crate) const fn ref_group_bit(kind: GitRefKind) -> u8 {
    match kind {
        GitRefKind::Head => 1 << 0,
        GitRefKind::Local => 1 << 1,
        GitRefKind::Remote => 1 << 2,
        GitRefKind::Tag => 1 << 3,
    }
}

/// Encodes one collapsible ref group as a route payload inside the reserved sentinel range.
pub(crate) const fn ref_group_collapse_payload(kind: GitRefKind) -> u64 {
    REF_GROUP_COLLAPSE_BASE + ref_group_bit(kind) as u64
}

/// Encodes a per-repo branch expand/collapse toggle payload.
pub(crate) const fn ref_repo_expand_payload(repo_index: usize) -> u64 {
    REF_REPO_EXPAND_BASE + repo_index as u64
}

/// Encodes a per-repo selection payload tagged with its tree section (`Local` or `Remote`).
pub(crate) const fn ref_repo_select_payload(repo_index: usize, section: GitRefKind) -> u64 {
    match section {
        GitRefKind::Remote => REF_REPO_SELECT_REMOTE_BASE + repo_index as u64,
        _ => REF_REPO_SELECT_LOCAL_BASE + repo_index as u64,
    }
}

/// Decodes a per-repo selection payload back into `(repo_index, section)`.
pub(crate) const fn ref_repo_select_from_payload(raw: u64) -> Option<(usize, GitRefKind)> {
    if raw >= REF_REPO_SELECT_REMOTE_BASE {
        Some(((raw - REF_REPO_SELECT_REMOTE_BASE) as usize, GitRefKind::Remote))
    } else if raw >= REF_REPO_SELECT_LOCAL_BASE {
        Some(((raw - REF_REPO_SELECT_LOCAL_BASE) as usize, GitRefKind::Local))
    } else {
        None
    }
}

/// Decodes a per-repo expand/collapse toggle payload if inside the reserved range.
pub(crate) const fn ref_repo_index_from_expand_payload(raw: u64) -> Option<usize> {
    if raw >= REF_REPO_EXPAND_BASE && raw < REF_REPO_SELECT_LOCAL_BASE {
        Some((raw - REF_REPO_EXPAND_BASE) as usize)
    } else {
        None
    }
}

/// Decodes a sentinel route payload back into its ref group.
pub(crate) const fn ref_group_from_collapse_payload(raw: u64) -> Option<GitRefKind> {
    if raw < REF_GROUP_COLLAPSE_BASE || raw >= REF_TOGGLE_GROUP_BY_REPO_PAYLOAD {
        return None;
    }
    match raw - REF_GROUP_COLLAPSE_BASE {
        1 => Some(GitRefKind::Head),
        2 => Some(GitRefKind::Local),
        4 => Some(GitRefKind::Remote),
        8 => Some(GitRefKind::Tag),
        _ => None,
    }
}
