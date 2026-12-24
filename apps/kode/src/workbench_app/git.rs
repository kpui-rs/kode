// @author kongweiguang

//! Live Git repository and side-by-side diff state for one workbench workspace.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::workspace::GitFileStatus;
use kode_git::{
    BranchList, ChangeTreeEntry, CommitPreflightSnapshot, FolderStateSummary, GitCliRepo,
    GitCommitOutcome, GitDiffSnapshot, HunkId, RepoOpState, SideBySideView,
    aggregate_folder_states, build_change_entries, detect_repo_op_state, list_branches,
};
use kpui::types::DocPx;

/// Maximum buffer size materialized for synchronous worktree Git diffing.
pub(crate) const MAX_GIT_DIFF_BYTES: u64 = 1024 * 1024;
/// Maximum single-line byte span admitted to synchronous worktree Git diffing.
const MAX_GIT_DIFF_LINE_BYTES: u64 = 64 * 1024;

/// One live changed path projected from Git's porcelain status output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitChangedFile {
    pub(crate) path: String,
    pub(crate) status: GitFileStatus,
}

/// Repository panel state retained independently from the editor buffer.
#[derive(Debug)]
pub(crate) struct GitPanel {
    root: PathBuf,
    repo: Option<GitCliRepo>,
    branch: String,
    change_count: usize,
    changed_files: Vec<GitChangedFile>,
    commit_entries: Vec<ChangeTreeEntry>,
    folder_summaries: BTreeMap<String, FolderStateSummary>,
    reviewed_preflight: Option<CommitPreflightSnapshot>,
    branches: BranchList,
    repo_op_state: RepoOpState,
    diff: Option<GitDiffSnapshot>,
    diff_rows: u64,
    last_warning: Option<String>,
}

impl GitPanel {
    /// Opens the real worktree adapter before the controller's non-fatal refresh boundary.
    pub(crate) fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let repo = GitCliRepo::open(&root).ok();
        let mut panel = Self {
            root,
            repo,
            branch: String::from("No repository"),
            change_count: 0,
            changed_files: Vec::new(),
            commit_entries: Vec::new(),
            folder_summaries: BTreeMap::new(),
            reviewed_preflight: None,
            branches: BranchList::default(),
            repo_op_state: RepoOpState::Normal,
            diff: None,
            diff_rows: 0,
            last_warning: None,
        };
        if let Err(error) = panel.refresh() {
            panel.last_warning = Some(error);
        }
        panel
    }

    /// Refreshes Git atomically while preserving the last good projection on failure.
    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let branch = git_output(&self.root, &["branch", "--show-current"])
            .ok_or_else(|| String::from("Git branch refresh failed"))?;
        let status = git_output(&self.root, &["status", "--porcelain"])
            .ok_or_else(|| String::from("Git status refresh failed"))?;
        self.branch = if branch.is_empty() {
            String::from("detached")
        } else {
            branch
        };
        self.changed_files = parse_changed_files(&status);
        self.change_count = self.changed_files.len();
        self.refresh_commit_metadata();
        Ok(())
    }

    /// Refreshes tri-state index entries, collapsed-safe folder summaries, and branch metadata.
    pub(crate) fn refresh_commit_metadata(&mut self) {
        let Some(repo) = self.repo.as_ref() else {
            self.commit_entries.clear();
            self.folder_summaries.clear();
            self.reviewed_preflight = None;
            self.branches = BranchList::default();
            self.repo_op_state = RepoOpState::Normal;
            return;
        };
        // Publish commit entries, folder summaries, and preflight atomically from one validated capture.
        let mut next_branch = None;
        match CommitPreflightSnapshot::capture_reviewed(repo) {
            Ok((entries, preflight)) => {
                next_branch = branch_label_from_preflight(&preflight);
                self.folder_summaries = aggregate_folder_states(&entries);
                self.commit_entries = entries;
                self.reviewed_preflight = Some(preflight);
            }
            Err(_) => {
                // Clear on failure (unmerged conflicts or unstable index) so stale snapshots cannot commit.
                self.reviewed_preflight = None;
                if let Ok(snapshot) = repo.status() {
                    let entries = build_change_entries(snapshot.entries());
                    self.folder_summaries = aggregate_folder_states(&entries);
                    self.commit_entries = entries;
                    next_branch = branch_label_from_head(snapshot.branch().head());
                }
            }
        }
        if let Ok(list) = list_branches(repo) {
            self.branches = list;
        }
        self.repo_op_state = detect_repo_op_state(repo);
        if let Some(branch) = next_branch {
            self.branch = branch;
        }
    }

    /// Exposes the live repository handle for commit, push, update, and branch flows.
    pub(crate) const fn repo(&self) -> Option<&GitCliRepo> {
        self.repo.as_ref()
    }

    /// Returns tri-state index entries used by the Commit panel.
    pub(crate) fn commit_entries(&self) -> &[ChangeTreeEntry] {
        &self.commit_entries
    }

    /// Returns aggregated tri-state folder summaries (including collapsed subtrees).
    pub(crate) const fn folder_summaries(&self) -> &BTreeMap<String, FolderStateSummary> {
        &self.folder_summaries
    }

    /// Returns the commit preflight snapshot captured alongside the displayed commit model.
    pub(crate) const fn reviewed_preflight(&self) -> Option<&CommitPreflightSnapshot> {
        self.reviewed_preflight.as_ref()
    }

    /// Returns the live local/remote branch inventory for the Branch popup.
    pub(crate) const fn branches(&self) -> &BranchList {
        &self.branches
    }

    /// Returns the active repository multi-step operation state.
    pub(crate) const fn repo_op_state(&self) -> RepoOpState {
        self.repo_op_state
    }

    /// Publishes one combined refresh notice, clearing it after complete success.
    pub(crate) fn finish_refresh(&mut self, warnings: Vec<String>) {
        self.last_warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    }

    /// Returns the latest non-fatal refresh notice for status and diagnostics.
    pub(crate) fn last_warning(&self) -> Option<&str> {
        self.last_warning.as_deref()
    }

    /// Computes and retains one exact worktree diff, deferring oversized buffers without reading them.
    pub(crate) fn refresh_diff(
        &mut self,
        relative_path: &str,
        buffer: &TextBuffer,
    ) -> Result<(), String> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let doc_len = buffer.len();
        if doc_len > MAX_GIT_DIFF_BYTES {
            self.diff = None;
            self.diff_rows = 0;
            return Err(format!(
                "Git diff deferred for large file ({doc_len} bytes exceeds {MAX_GIT_DIFF_BYTES} byte limit)"
            ));
        }
        if let Some(oversized) = find_oversized_line_len(buffer, doc_len, MAX_GIT_DIFF_LINE_BYTES)?
        {
            self.diff = None;
            self.diff_rows = 0;
            return Err(format!(
                "Git diff deferred for oversized line ({oversized} bytes exceeds {MAX_GIT_DIFF_LINE_BYTES} byte limit)"
            ));
        }
        let text = buffer
            .read_text()
            .map_err(|error| format!("Git diff source could not be read: {error}"))?;
        let snapshot = repo
            .diff_worktree(relative_path, &text, buffer.revision())
            .map_err(|error| format!("Git worktree diff failed: {error}"))?;
        let view = SideBySideView::new(snapshot.snapshot(), DocPx(24.0))
            .map_err(|error| format!("side-by-side Git view failed: {error:?}"))?;
        self.diff_rows = view.virtual_index().row_count();
        self.diff = Some(snapshot);
        Ok(())
    }

    /// Stages one hunk through the interactive Git panel's revision-checked transaction.
    #[allow(
        dead_code,
        reason = "The native Git panel wires staged hunk actions to this transaction boundary."
    )]
    pub(crate) fn stage_hunk(
        &self,
        hunk: HunkId,
        current_document_revision: impl FnOnce() -> kode_buffer::DocumentRevision,
    ) -> Result<GitCommitOutcome, String> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let diff = self
            .diff
            .as_ref()
            .ok_or_else(|| "Git worktree diff is unavailable".to_owned())?;
        let transaction = diff
            .stage_hunk(hunk)
            .map_err(|error| format!("Git stage transaction failed: {error}"))?;
        transaction
            .execute(repo, current_document_revision)
            .map_err(|error| format!("Git stage publication failed: {error}"))
    }

    /// Unstages the current first hunk from the interactive Git panel.
    #[allow(
        dead_code,
        reason = "The native Git panel wires unstage actions to this transaction boundary."
    )]
    pub(crate) fn unstage_first_hunk(
        &self,
        relative_path: &str,
        buffer: &TextBuffer,
    ) -> Result<GitCommitOutcome, String> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let diff = repo
            .diff_staged(relative_path, buffer.revision())
            .map_err(|error| format!("Git staged diff failed: {error}"))?;
        let hunk = diff
            .snapshot()
            .hunks()
            .first()
            .ok_or_else(|| "Git staged diff has no hunk".to_owned())?
            .header()
            .id();
        let transaction = diff
            .unstage_hunk(hunk)
            .map_err(|error| format!("Git unstage transaction failed: {error}"))?;
        transaction
            .execute(repo, || buffer.revision())
            .map_err(|error| format!("Git unstage publication failed: {error}"))
    }

    /// Returns a useful work branch label for the restrained statusbar.
    pub(crate) fn branch(&self) -> &str {
        &self.branch
    }

    /// Returns the count of changed paths, excluding names and patch contents.
    pub(crate) const fn change_count(&self) -> usize {
        self.change_count
    }

    /// Resolves one path's current badge without maintaining a second Git status cache.
    pub(crate) fn status_for(&self, path: &str) -> Option<GitFileStatus> {
        self.changed_files
            .iter()
            .find(|file| file.path == path)
            .map(|file| file.status)
    }

    /// Returns the active hunk identity for the interactive diff row action.
    #[allow(
        dead_code,
        reason = "The native Git panel binds diff row actions to the current hunk identity."
    )]
    pub(crate) fn first_hunk_id(&self) -> Option<HunkId> {
        self.diff
            .as_ref()
            .and_then(|snapshot| snapshot.snapshot().hunks().first())
            .map(|hunk| hunk.header().id())
    }

    /// Returns the virtual diff row count used by the interactive Git panel.
    #[allow(
        dead_code,
        reason = "The native Git panel uses this count to size its virtual row source."
    )]
    pub(crate) const fn diff_rows(&self) -> u64 {
        self.diff_rows
    }

    /// Returns the active worktree hunk count for the interactive Git panel.
    #[allow(
        dead_code,
        reason = "The native Git panel displays this count beside the change summary."
    )]
    pub(crate) fn hunk_count(&self) -> usize {
        self.diff
            .as_ref()
            .map_or(0, |snapshot| snapshot.snapshot().hunks().len())
    }

    /// Reports whether a live repository backs the interactive Git panel.
    #[allow(
        dead_code,
        reason = "The native Git panel uses repository availability to render empty states."
    )]
    pub(crate) const fn is_available(&self) -> bool {
        self.repo.is_some()
    }
}

/// Scans logical line lengths in bounded chunks so no oversized line is materialized for diff.
fn find_oversized_line_len(
    buffer: &TextBuffer,
    doc_len: u64,
    limit: u64,
) -> Result<Option<u64>, String> {
    let chunk_size = limit.max(4 * 1024);
    let mut pos = 0_u64;
    let mut current_line = 0_u64;
    while pos < doc_len {
        let end = pos.saturating_add(chunk_size).min(doc_len);
        let bytes = buffer
            .read_range(ByteOffset(pos), ByteOffset(end))
            .map_err(|error| format!("Git diff line-length check failed: {error}"))?;
        if bytes.is_empty() {
            break;
        }
        for byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                current_line = 0;
            } else {
                current_line = current_line.saturating_add(1);
                if current_line > limit {
                    return Ok(Some(current_line));
                }
            }
        }
        pos = end;
    }
    Ok(None)
}

/// Parses portable short-status rows while preserving the last good projection on command failure.
fn parse_changed_files(status: &str) -> Vec<GitChangedFile> {
    status
        .lines()
        .filter_map(|line| {
            let code = line.get(..2)?;
            let raw_path = line.get(3..)?.trim();
            if raw_path.is_empty() {
                return None;
            }
            let path = raw_path
                .rsplit_once(" -> ")
                .map_or(raw_path, |(_, destination)| destination);
            let status = match code {
                "??" => GitFileStatus::Untracked,
                "!!" => GitFileStatus::Ignored,
                "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU" => GitFileStatus::Conflict,
                _ if code.contains('D') => GitFileStatus::Deleted,
                _ if code.contains('A') => GitFileStatus::Added,
                _ => GitFileStatus::Modified,
            };
            Some(GitChangedFile {
                path: path.to_string(),
                status,
            })
        })
        .collect()
}

/// Extracts a display branch label from the validated preflight snapshot's symbolic `HEAD`.
fn branch_label_from_preflight(preflight: &CommitPreflightSnapshot) -> Option<String> {
    if let Some(sym) = preflight.symbolic_ref() {
        let name = sym.strip_prefix("refs/heads/").unwrap_or(sym);
        return Some(name.to_owned());
    }
    preflight.head_oid().map(|_| String::from("detached"))
}

/// Extracts a display branch label from one porcelain v2 `HEAD` state.
fn branch_label_from_head(head: Option<&kode_git::GitHeadState>) -> Option<String> {
    match head? {
        kode_git::GitHeadState::Branch(name) => Some(name.clone()),
        kode_git::GitHeadState::Detached => Some(String::from("detached")),
        _ => None,
    }
}

/// Runs one bounded Git command and rejects failed or non-UTF-8 status output.
fn git_output(root: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|text| text.trim().to_owned())
}
