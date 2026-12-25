// @author kongweiguang

//! Live `repo_gen`-fenced Virtual Row 0 capture and bounded 10-lane graph layout builders.

use std::collections::BTreeSet;

use kode_git::{
    CommitChangedFile, CommitFileTreeNode, DiffstatBlock, GitCliRepo, GitLogCommit, GraphRowLayout,
    StageCheckState, build_change_entries, build_commit_file_tree, compute_commit_graph_lanes,
    flatten_commit_files,
};

pub(super) use crate::workbench_app::emit::bottom::git_log::log_models::{
    VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedFile, VirtualUncommittedRow,
    WorkingTreeDiffRequest,
};

/// Captures a live `repo_gen`-fenced Virtual Row 0 snapshot from `repo`.
pub(crate) fn capture_virtual_uncommitted(
    repo: &GitCliRepo,
    repo_gen: u64,
) -> Option<VirtualUncommittedRow> {
    let snapshot = repo.status().ok()?;
    let entries = build_change_entries(snapshot.entries());
    let files = entries
        .into_iter()
        .map(|entry| VirtualUncommittedFile {
            path: entry.path().to_owned(),
            badge: entry.badge(),
            stage_state: entry.stage_state(),
            is_untracked: entry.is_untracked(),
            is_deleted: entry.is_deleted(),
            is_conflict: entry.stage_state() == StageCheckState::Conflict,
        })
        .collect();
    VirtualUncommittedRow::from_files(repo_gen, files)
}

/// Builds collapsible folder-tree or flat rows for Virtual Row 0 in the right details pane.
pub(crate) fn build_virtual_file_tree(
    row: &VirtualUncommittedRow,
    tree_mode: bool,
    collapsed_dirs: &BTreeSet<String>,
) -> Vec<CommitFileTreeNode> {
    let files: Vec<CommitChangedFile> = row
        .files
        .iter()
        .map(|file| CommitChangedFile {
            path: file.path.clone(),
            old_path: None,
            status: file.badge.to_owned(),
            added: 0,
            removed: 0,
            binary: false,
            bars: [DiffstatBlock::Empty; 5],
        })
        .collect();
    if tree_mode {
        build_commit_file_tree(&files, collapsed_dirs)
    } else {
        flatten_commit_files(&files)
    }
}

/// Computes bounded 10-lane vector graph layouts for the loaded commits in display order.
pub(crate) fn compute_graph_layouts(commits: &[GitLogCommit]) -> Vec<GraphRowLayout> {
    let inputs: Vec<(String, Vec<String>)> = commits
        .iter()
        .map(|commit| {
            let parents = commit
                .parents
                .iter()
                .map(|parent| parent.as_str().to_owned())
                .collect();
            (commit.oid.as_str().to_owned(), parents)
        })
        .collect();
    compute_commit_graph_lanes(&inputs)
}
