// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 23 Git safety state, per-repo commit drafts, async `(repo_id, generation)` gating,
//! active operation actions (`Continue` / `Skip` / `Abort` / `Mark as Resolved`), and Reflog tab.

mod workers;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kode_git::commit_flow::reflog::ReflogEntry;
use kode_git::commit_flow::safety::{ActiveGitOp, SnapshotGate, SnapshotStamp, repo_root_hash};

use self::workers::{
    OpActionKind, W23AsyncPayload, active_repo_root, drain_payloads, lookup_interned,
    request_active_op_refresh, request_reflog_refresh, spawn_mark_resolved, spawn_op_action,
    spawn_reflog_checkout,
};
use super::w22_actions::{encode_branch_action, open_new_branch_from_here};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::WorkbenchState;

/// High-bit tag namespace multiplexed onto `extra_w9.branch_toggle_menu` (`0x10..=0x1E`).
pub(crate) const ACTION_W23_LOG_TAB: u64 = 0x10 << 56;
pub(crate) const ACTION_W23_CONSOLE_TAB: u64 = 0x11 << 56;
pub(crate) const ACTION_W23_REFLOG_TAB: u64 = 0x12 << 56;
pub(crate) const ACTION_W23_REFLOG_REFRESH: u64 = 0x13 << 56;
pub(crate) const ACTION_W23_REFLOG_CHECKOUT: u64 = 0x14 << 56;
pub(crate) const ACTION_W23_REFLOG_NEW_BRANCH: u64 = 0x15 << 56;
pub(crate) const ACTION_W23_OP_CONTINUE: u64 = 0x16 << 56;
pub(crate) const ACTION_W23_OP_SKIP: u64 = 0x17 << 56;
pub(crate) const ACTION_W23_OP_ABORT: u64 = 0x18 << 56;
pub(crate) const ACTION_W23_MARK_RESOLVED: u64 = 0x19 << 56;
pub(crate) const ACTION_W23_REFLOG_SHOW_MORE: u64 = 0x1A << 56;
pub(crate) const ACTION_W23_REFLOG_COPY_OID: u64 = 0x1B << 56;
pub(crate) const ACTION_W23_REFLOG_FOCUS_FILTER: u64 = 0x1C << 56;
pub(crate) const ACTION_W23_REFLOG_CLEAR_FILTER: u64 = 0x1D << 56;
pub(crate) const ACTION_W23_REFLOG_REVEAL: u64 = 0x1E << 56;

/// Page step for incremental reflog loading, matching `load_reflog`'s bounded default.
pub(crate) const REFLOG_PAGE_STEP: usize = 50;
/// Hard ceiling for reflog entries requested from Git (`load_reflog` clamps to `1..=500`).
pub(crate) const REFLOG_MAX_LIMIT: usize = 500;

/// Packs a Wave 23 tag and optional interned string ID for `extra_w9.branch_toggle_menu`.
#[must_use]
pub(crate) const fn encode_w23_action(tag: u64, payload: u64) -> u64 {
    encode_branch_action(tag, payload)
}

/// Normalizes a repository root path into a stable cross-platform draft/identity key.
#[must_use]
pub(crate) fn normalize_repo_key(root: &Path) -> String {
    let mut key = root.to_string_lossy().replace('\\', "/");
    while key.len() > 1 && key.ends_with('/') {
        let _ = key.pop();
    }
    if cfg!(windows) {
        key = key.to_ascii_lowercase();
    }
    key
}

/// Per-repository commit message drafts keyed by normalized repository root path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommitDraftMap {
    drafts: HashMap<String, String>,
}

impl CommitDraftMap {
    /// Saves `message` under `repo_root`, removing the entry when blank/whitespace-only.
    pub(crate) fn save(&mut self, repo_root: &Path, message: &str) {
        let key = normalize_repo_key(repo_root);
        if message.trim().is_empty() {
            self.drafts.remove(&key);
        } else {
            self.drafts.insert(key, message.to_owned());
        }
    }

    /// Returns a cloned draft for `repo_root`, or an empty string if none is saved.
    #[must_use]
    pub(crate) fn load(&self, repo_root: &Path) -> String {
        self.drafts
            .get(&normalize_repo_key(repo_root))
            .cloned()
            .unwrap_or_default()
    }

    /// Removes the saved draft for `repo_root` after a successful commit.
    pub(crate) fn clear(&mut self, repo_root: &Path) {
        self.drafts.remove(&normalize_repo_key(repo_root));
    }

    /// Saves `current_message` under `prev_root` and returns the saved draft for `next_root`.
    pub(crate) fn switch_repo(
        &mut self,
        prev_root: Option<&Path>,
        next_root: &Path,
        current_message: &str,
    ) -> String {
        if let Some(prev) = prev_root {
            self.save(prev, current_message);
        }
        self.load(next_root)
    }

    /// Returns the number of repositories currently holding non-empty drafts.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.drafts.len()
    }
}

/// Shell-owned presentation state for Wave 23 conflict banner, reflog recovery, and drafts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct W23GitSafetyUi {
    pub(crate) active_op: ActiveGitOp,
    pub(crate) reflog_active: bool,
    pub(crate) reflog_loading: bool,
    pub(crate) reflog_entries: Vec<ReflogEntry>,
    pub(crate) reflog_error: Option<String>,
    pub(crate) reflog_filter: String,
    pub(crate) reflog_fetch_limit: usize,
    pub(crate) reflog_has_more: bool,
    pub(crate) op_gate: SnapshotGate,
    pub(crate) reflog_gate: SnapshotGate,
    pub(crate) drafts: CommitDraftMap,
    pub(crate) active_draft_repo: Option<PathBuf>,
    pub(crate) ui_rev: u64,
    pub(crate) last_polled_repo_id: u64,
}

impl W23GitSafetyUi {
    /// Advances the UI revision counter so `ImpactSnapshot` invalidates the affected dock cleanly.
    pub(crate) fn bump_rev(&mut self) {
        self.ui_rev = self.ui_rev.saturating_add(1);
    }

    /// Returns the active bounded reflog page limit (`50..=500`).
    #[must_use]
    pub(crate) fn effective_reflog_limit(&self) -> usize {
        if self.reflog_fetch_limit == 0 {
            REFLOG_PAGE_STEP
        } else {
            self.reflog_fetch_limit.clamp(REFLOG_PAGE_STEP, REFLOG_MAX_LIMIT)
        }
    }

    /// Expands the reflog page limit by one step up to `REFLOG_MAX_LIMIT`.
    pub(crate) fn grow_reflog_limit(&mut self) -> Option<usize> {
        let current = self.effective_reflog_limit();
        let next = current.saturating_add(REFLOG_PAGE_STEP).min(REFLOG_MAX_LIMIT);
        if next == current {
            return None;
        }
        self.reflog_fetch_limit = next;
        self.bump_rev();
        Some(next)
    }

    /// Matches a reflog row against a case-insensitive selector, SHA, action, or subject query.
    #[must_use]
    pub(crate) fn reflog_matches(entry: &ReflogEntry, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        entry.selector.to_ascii_lowercase().contains(&needle)
            || entry.short_oid.to_ascii_lowercase().contains(&needle)
            || entry.oid.to_ascii_lowercase().contains(&needle)
            || entry.action.to_ascii_lowercase().contains(&needle)
            || entry.subject.to_ascii_lowercase().contains(&needle)
    }

    /// Accepts an async active-op snapshot only if its `(repo_id, generation)` is latest.
    pub(crate) fn apply_op_snapshot(&mut self, stamp: SnapshotStamp, op: ActiveGitOp) -> bool {
        if !self.op_gate.accept(stamp) {
            return false;
        }
        if self.active_op != op {
            self.active_op = op;
            self.bump_rev();
        }
        true
    }

    /// Accepts an async reflog snapshot and records whether another page may exist in Git.
    pub(crate) fn apply_reflog_snapshot_with_limit(
        &mut self,
        stamp: SnapshotStamp,
        requested_limit: usize,
        result: Result<Vec<ReflogEntry>, String>,
    ) -> bool {
        if !self.reflog_gate.accept(stamp) {
            return false;
        }
        self.reflog_loading = false;
        match result {
            Ok(entries) => {
                self.reflog_has_more =
                    entries.len() >= requested_limit && requested_limit < REFLOG_MAX_LIMIT;
                self.reflog_entries = entries;
                self.reflog_error = None;
            }
            Err(err) => {
                self.reflog_error = Some(err);
            }
        }
        self.bump_rev();
        true
    }
}

/// Drains completed async Wave 23 results, syncs per-repo commit drafts on repo switch, and
/// schedules initial active-op detection whenever the active repository changes.
pub(crate) fn poll_w23_safety(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    if let Some(root) = active_repo_root(state) {
        let repo_id = repo_root_hash(&root);
        if state.shell.branch_flow.w23.last_polled_repo_id != repo_id {
            sync_repo_draft_for_switch(state, root.clone());
            state.shell.branch_flow.w23.last_polled_repo_id = repo_id;
            state.shell.branch_flow.w23.reflog_fetch_limit = REFLOG_PAGE_STEP;
            state.shell.branch_flow.w23.reflog_has_more = false;
            state.shell.branch_flow.w23.op_gate.set_active_repo(&root);
            state
                .shell
                .branch_flow
                .w23
                .reflog_gate
                .set_active_repo(&root);
            request_active_op_refresh(state, root.clone());
            if state.shell.branch_flow.w23.reflog_active {
                request_reflog_refresh(state, root);
            }
            changed = true;
        }
    }
    let payloads = drain_payloads();
    let mut refresh_after_action = false;
    for payload in payloads {
        match payload {
            W23AsyncPayload::ActiveOp { stamp, op } => {
                changed |= state.shell.branch_flow.w23.apply_op_snapshot(stamp, op);
            }
            W23AsyncPayload::Reflog {
                stamp,
                requested_limit,
                result,
            } => {
                changed |= state.shell.branch_flow.w23.apply_reflog_snapshot_with_limit(
                    stamp,
                    requested_limit,
                    result,
                );
            }
            W23AsyncPayload::OpActionDone {
                notice,
                needs_refresh,
                console_cmd,
                exit_code,
                output,
            } => {
                if let Ok(mut c) = state.controller.try_borrow_mut() {
                    c.git_log_mut().record_git_console_now(&console_cmd, exit_code, &output);
                }
                state.shell.notice = Some(notice);
                state.shell.branch_flow.w23.bump_rev();
                refresh_after_action |= needs_refresh;
                changed = true;
            }
        }
    }
    if refresh_after_action && let Some(root) = active_repo_root(state) {
        request_active_op_refresh(state, root.clone());
        if state.shell.branch_flow.w23.reflog_active {
            request_reflog_refresh(state, root);
        }
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            controller.request_git_async_refresh();
            controller.git_log_mut().spawn_log_reload_async();
        }
    }
    changed
}

/// Saves the outgoing repository's commit draft and restores the incoming repository's draft.
pub(crate) fn sync_repo_draft_for_switch(state: &mut WorkbenchState, next_root: PathBuf) {
    let current_text = {
        let composer = state.shell.commit_composer.text();
        if !composer.is_empty() {
            composer.to_owned()
        } else {
            state.shell.commit_message.clone()
        }
    };
    let prev = state.shell.branch_flow.w23.active_draft_repo.clone();
    if prev.as_deref().map(normalize_repo_key) == Some(normalize_repo_key(&next_root)) {
        return;
    }
    let restored = state.shell.branch_flow.w23.drafts.switch_repo(
        prev.as_deref(),
        &next_root,
        &current_text,
    );
    state.shell.branch_flow.w23.active_draft_repo = Some(next_root);
    state.shell.commit_composer.replace_all(&restored, 0);
    state.shell.commit_message = restored;
}

/// Dispatches tagged Wave 23 actions from `extra_w9.branch_toggle_menu`.
pub(crate) fn dispatch_w23_action(
    state: &mut WorkbenchState,
    tag: u64,
    payload: u64,
) -> Result<bool, String> {
    match tag {
        ACTION_W23_LOG_TAB => {
            state.shell.branch_flow.w23.reflog_active = false;
            state.shell.git_console = false;
            state.shell.branch_flow.w23.bump_rev();
        }
        ACTION_W23_CONSOLE_TAB => {
            state.shell.branch_flow.w23.reflog_active = false;
            state.shell.git_console = true;
            state.shell.branch_flow.w23.bump_rev();
        }
        ACTION_W23_REFLOG_TAB => {
            state.shell.branch_flow.w23.reflog_active = true;
            state.shell.git_console = false;
            state.shell.branch_flow.w23.bump_rev();
            if let Some(root) = active_repo_root(state) {
                request_reflog_refresh(state, root);
            }
        }
        ACTION_W23_REFLOG_REFRESH => {
            if let Some(root) = active_repo_root(state) {
                request_reflog_refresh(state, root);
            }
        }
        ACTION_W23_REFLOG_CHECKOUT => {
            if let Some(target) = lookup_interned(state, payload)
                && let Some(root) = active_repo_root(state)
            {
                spawn_reflog_checkout(state, root, target);
            }
        }
        ACTION_W23_REFLOG_NEW_BRANCH => {
            if let Some(oid) = lookup_interned(state, payload) {
                state.shell.open_popup =
                    Some(crate::workbench_app::shell_state::PopupKind::Branch);
                open_new_branch_from_here(state, &oid);
            }
        }
        ACTION_W23_REFLOG_SHOW_MORE => {
            if state.shell.branch_flow.w23.grow_reflog_limit().is_some()
                && let Some(root) = active_repo_root(state)
            {
                request_reflog_refresh(state, root);
            }
        }
        ACTION_W23_REFLOG_COPY_OID => {
            if let Some(oid) = lookup_interned(state, payload) {
                let short = crate::workbench_app::controller::git_log::reveal::short_commit_oid(&oid).to_owned();
                state.pending_commands.push(kpui::platform::PlatformCommand::SetClipboardText { text: oid });
                let notice = crate::workbench_app::i18n::tr_args("git-blame-copied-hash", &[("short", kode_core::i18n::ArgValue::Str(&short))]);
                state.shell.notifications.push_bridged_notice_with_key(crate::workbench_app::services::notifications::ToastSeverity::Success, &notice, "Git", Some(crate::workbench_app::services::notifications::GIT_BG_PROGRESS_KEY), crate::workbench_app::messages::feedback::current_epoch_ms());
                state.shell.notice = Some(notice);
            }
        }
        ACTION_W23_REFLOG_REVEAL => {
            if let Some(oid) = lookup_interned(state, payload) {
                crate::workbench_app::controller::git_log::reveal::reveal_reflog_commit_in_git_log(state, &oid);
            }
        }
        ACTION_W23_REFLOG_FOCUS_FILTER => {
            state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::GitLogFilter;
            state.shell.branch_flow.w23.bump_rev();
        }
        ACTION_W23_REFLOG_CLEAR_FILTER => {
            state.shell.branch_flow.w23.reflog_filter.clear();
            state.shell.branch_flow.w23.bump_rev();
        }
        ACTION_W23_OP_CONTINUE => spawn_op_action(state, OpActionKind::Continue),
        ACTION_W23_OP_SKIP => spawn_op_action(state, OpActionKind::Skip),
        ACTION_W23_OP_ABORT => spawn_op_action(state, OpActionKind::Abort),
        ACTION_W23_MARK_RESOLVED => {
            if let Some(rel_path) = lookup_interned(state, payload)
                && let Some(root) = active_repo_root(state)
            {
                spawn_mark_resolved(state, root, rel_path);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

impl crate::workbench_app::controller::KodeWorkbench {
    /// Verifies live `HEAD` OID matches the reviewed snapshot before worktree mutations.
    ///
    /// Used by worktree-only discards so stat-cache updates in `.git/index` from a prior
    /// `git restore --worktree` do not produce false positives, while external `HEAD` moves
    /// still abort and trigger a refresh.
    pub(crate) fn ensure_head_fresh(&mut self) -> Result<(), String> {
        let Some(reviewed) = self.git.reviewed_preflight() else {
            return Ok(());
        };
        let Some(repo) = self.git.repo() else {
            return Err(tr("git-repo-unavailable"));
        };
        let guard = kode_git::commit_flow::safety::RepoMutationGuard::from_parts(
            reviewed.head_oid().cloned(),
            reviewed.index_fingerprint().clone(),
        );
        match guard.verify_head_against(repo) {
            Ok(()) => Ok(()),
            Err(Ok(_)) => {
                self.refresh_git_state();
                Err(tr("git-w23-stale-head"))
            }
            Err(Err(err)) => Err(format!("HEAD staleness check failed: {err}")),
        }
    }

    /// Verifies live `HEAD` OID and index fingerprint match the reviewed snapshot before mutating.
    ///
    /// When external Git changed `HEAD` or `.git/index` concurrently, refreshes state and aborts
    /// the mutation with a calm localized notice instead of silently overwriting.
    pub(crate) fn ensure_preflight_fresh(&mut self) -> Result<(), String> {
        let Some(reviewed) = self.git.reviewed_preflight() else {
            return Ok(());
        };
        let Some(repo) = self.git.repo() else {
            return Err(tr("git-repo-unavailable"));
        };
        let guard = kode_git::commit_flow::safety::RepoMutationGuard::from_parts(
            reviewed.head_oid().cloned(),
            reviewed.index_fingerprint().clone(),
        );
        match guard.verify_against(repo) {
            Ok(()) => Ok(()),
            Err(Ok(kode_git::commit_flow::safety::StalenessError::HeadMoved { .. })) => {
                self.refresh_git_state();
                Err(tr("git-w23-stale-head"))
            }
            Err(Ok(_)) => {
                self.refresh_git_state();
                Err(tr("git-w23-stale-index"))
            }
            Err(Err(err)) => Err(format!("staleness check failed: {err}")),
        }
    }
}
