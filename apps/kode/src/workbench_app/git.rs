// @author kongweiguang

//! Live Git repository and side-by-side diff state for one workbench workspace.

pub(crate) mod exec_worker;
mod porcelain;
pub(crate) use self::porcelain::GitRefreshTicket;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::i18n::ArgValue;
use kode_core::workspace::GitFileStatus;
use kode_git::{
    BranchList, ChangeTreeEntry, CommitPreflightSnapshot, FolderStateSummary, GitCliRepo,
    GitCommitOutcome, GitDiffSnapshot, HunkId, RepoOpState, SharedGitService, SideBySideView,
    aggregate_folder_states, build_change_entries, detect_repo_op_state, list_branches,
};
use kpui::types::DocPx;
use super::i18n::{tr, tr_args};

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
    service: Option<Arc<SharedGitService>>,
    branch: String,
    changed_files: Vec<GitChangedFile>,
    commit_entries: Vec<ChangeTreeEntry>,
    folder_summaries: BTreeMap<String, FolderStateSummary>,
    reviewed_preflight: Option<CommitPreflightSnapshot>,
    branches: BranchList,
    repo_op_state: RepoOpState,
    diff: Option<GitDiffSnapshot>,
    diff_rows: u64,
    last_warning: Option<String>,
    git_gen: u64,
    latest_ticket: u64,
    deferred_commit_metadata: bool,
    pending_status: Option<Receiver<Result<porcelain::AsyncGitSnapshot, (GitRefreshTicket, String)>>>,
}

impl GitPanel {
    /// Returns the enclosing repository worktree root when a shared service resolved one.
    fn repo_root_dir(&self) -> &std::path::Path {
        self.service.as_deref().map_or(self.root.as_path(), |s| s.dirs().worktree_root.as_path())
    }

    /// Opens the real worktree adapter sharing `service` with `GitLogController`.
    pub(crate) fn new_with_service(root: impl Into<PathBuf>, service: Option<Arc<SharedGitService>>) -> Self {
        let mut panel = Self::new_lazy(root, service);
        let repo_root = panel.service.as_deref().map(|s| s.dirs().worktree_root.clone())
            .or_else(|| kode_git::resolve_git_dirs_in_ancestors(&panel.root).ok().map(|d| d.worktree_root));
        panel.repo = repo_root.and_then(|dir| GitCliRepo::open(&dir).ok());
        if let Err(error) = panel.refresh() { panel.last_warning = Some(error); }
        panel
    }

    /// Creates a pure in-memory panel placeholder with zero Git subprocesses on cold start.
    pub(crate) fn new_lazy(root: impl Into<PathBuf>, service: Option<Arc<SharedGitService>>) -> Self {
        Self {
            root: root.into(), repo: None, service, branch: String::new(),
            changed_files: Vec::new(), commit_entries: Vec::new(), folder_summaries: BTreeMap::new(),
            reviewed_preflight: None, branches: BranchList::default(), repo_op_state: RepoOpState::Normal,
            diff: None, diff_rows: 0, last_warning: None, git_gen: 1, latest_ticket: 0,
            deferred_commit_metadata: false, pending_status: None,
        }
    }

    /// Installs the background-opened repository handle and shared service without blocking.
    pub(crate) fn set_repo_and_service(&mut self, repo: Option<GitCliRepo>, service: Option<Arc<SharedGitService>>) {
        self.service = service;
        if repo.is_none() && self.branch.is_empty() { self.branch = String::from("No repository"); }
        self.repo = repo;
        // Replay a Commit metadata load requested before background `.git` discovery finished.
        if self.repo.is_some() && std::mem::take(&mut self.deferred_commit_metadata) {
            self.ensure_commit_metadata_loaded();
        }
    }

    /// Returns whether a deferred Commit metadata load is still pending repo attachment.
    #[cfg(test)]
    pub(crate) const fn deferred_commit_metadata_for_test(&self) -> bool {
        self.deferred_commit_metadata
    }

    /// Returns whether a live Git repository handle has been attached.
    pub(crate) const fn has_repo(&self) -> bool { self.repo.is_some() }

    /// Lazily captures Commit panel metadata, queuing if hydration has not yet attached a repo.
    pub(crate) fn ensure_commit_metadata_loaded(&mut self) {
        if self.repo.is_none() {
            self.deferred_commit_metadata = true;
        } else if self.reviewed_preflight.is_none() && self.branches.local().is_empty() {
            self.refresh_commit_metadata();
        }
    }

    /// Returns the shared repository service handle when attached.
    #[cfg(test)]
    pub(crate) const fn service(&self) -> Option<&Arc<SharedGitService>> {
        self.service.as_ref()
    }

    /// Refreshes branch and changed files in ONE `porcelain=v2 -z -b` pass (no second branch spawn).
    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let root = self.repo_root_dir();
        let (parsed, _) = porcelain::fetch_and_record_status_v2(root, self.service.as_deref())?;
        self.branch = parsed.branch;
        self.changed_files = parsed.changed_files;
        self.git_gen = self.git_gen.saturating_add(1);
        self.refresh_commit_metadata();
        Ok(())
    }

    /// Submits a single-flight non-blocking background Git status refresh tagged with `ticket`.
    pub(crate) fn request_async_refresh(
        &mut self,
        on_done: impl Fn() + Send + 'static,
    ) -> GitRefreshTicket {
        if let Some(svc) = self.service.as_deref()
            && svc.begin_status_read().is_none()
        {
            return GitRefreshTicket(self.latest_ticket);
        }
        self.latest_ticket = self.latest_ticket.saturating_add(1);
        let ticket = GitRefreshTicket(self.latest_ticket);
        if self.repo.is_some() {
            self.pending_status = porcelain::spawn_async_status(
                self.repo_root_dir().to_path_buf(),
                self.service.clone(),
                ticket,
                on_done,
            );
            if self.pending_status.is_none()
                && let Some(svc) = self.service.as_deref()
            {
                let _ = svc.finish_status_read();
            }
        } else if let Some(svc) = self.service.as_deref() {
            let _ = svc.finish_status_read();
        }
        ticket
    }

    /// Non-blockingly polls any completed background Git status ticket, dropping stale results.
    pub(crate) fn poll_async_refresh(&mut self) -> bool {
        let Some(rx) = self.pending_status.as_ref() else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        self.pending_status = None;
        let rerun = self
            .service
            .as_deref()
            .is_some_and(SharedGitService::finish_status_read);
        let updated = match result {
            Ok(snapshot) if snapshot.ticket.0 == self.latest_ticket => {
                self.branch = snapshot.branch;
                self.changed_files = snapshot.changed_files;
                self.git_gen = self.git_gen.saturating_add(1);
                true
            }
            Err((ticket, warning)) if ticket.0 == self.latest_ticket => {
                self.last_warning = Some(warning);
                false
            }
            _ => false,
        };
        if rerun {
            let _ = self.request_async_refresh(|| {});
        }
        updated
    }

    /// Returns the monotonic Git projection generation for cache invalidation.
    #[must_use]
    pub(crate) const fn git_gen(&self) -> u64 {
        self.git_gen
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
            .ok_or_else(|| tr("git-repo-unavailable"))?;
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
        let text = buffer.read_text().map_err(|e| git_err("git-err-diff-read", e))?;
        let snapshot = repo
            .diff_worktree(relative_path, &text, buffer.revision())
            .map_err(|e| git_err("git-err-diff-worktree", e))?;
        let view = SideBySideView::new(snapshot.snapshot(), DocPx(f64::from(crate::theme::metrics::CODE_LINE_HEIGHT)))
            .map_err(|e| git_err("git-err-diff-side-by-side", format!("{e:?}")))?;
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
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        let diff = self
            .diff
            .as_ref()
            .ok_or_else(|| "Git worktree diff is unavailable".to_owned())?;
        let transaction = diff.stage_hunk(hunk).map_err(|e| git_err("git-err-stage-tx", e))?;
        transaction
            .execute(repo, current_document_revision)
            .map_err(|e| git_err("git-err-stage-pub", e))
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
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        let diff = repo
            .diff_staged(relative_path, buffer.revision())
            .map_err(|e| git_err("git-err-staged-diff", e))?;
        let hunk = diff
            .snapshot()
            .hunks()
            .first()
            .ok_or_else(|| "Git staged diff has no hunk".to_owned())?
            .header()
            .id();
        let transaction = diff.unstage_hunk(hunk).map_err(|e| git_err("git-err-unstage-tx", e))?;
        transaction
            .execute(repo, || buffer.revision())
            .map_err(|e| git_err("git-err-unstage-pub", e))
    }

    /// Returns a useful work branch label for the restrained statusbar.
    pub(crate) fn branch(&self) -> &str {
        &self.branch
    }

    /// Returns the count of changed paths, excluding names and patch contents.
    #[cfg(test)]
    pub(crate) const fn change_count(&self) -> usize {
        self.changed_files.len()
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
            .map_err(|e| git_err("git-err-line-len-check", e))?;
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

/// Extracts a display branch label from the validated preflight snapshot's symbolic `HEAD`.
fn branch_label_from_preflight(preflight: &CommitPreflightSnapshot) -> Option<String> {
    if let Some(sym) = preflight.symbolic_ref() {
        let name = sym.strip_prefix("refs/heads/").unwrap_or(sym);
        return Some(name.to_owned());
    }
    preflight.head_oid().map(|_| String::from("detached"))
}

fn git_err(key: &str, err: impl std::fmt::Display) -> String {
    let text = err.to_string();
    tr_args(key, &[("err", ArgValue::Str(&text))])
}

/// Extracts a display branch label from one porcelain v2 `HEAD` state.
fn branch_label_from_head(head: Option<&kode_git::GitHeadState>) -> Option<String> {
    match head? {
        kode_git::GitHeadState::Branch(name) => Some(name.clone()),
        kode_git::GitHeadState::Detached => Some(String::from("detached")),
        _ => None,
    }
}
