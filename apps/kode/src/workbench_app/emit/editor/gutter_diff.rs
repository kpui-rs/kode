// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking HEAD blob diff -> `GitGutterSnapshot`, async blame cache, and hunk popover wiring.
//!
//! Zero UI-thread `Command::new("git")` or `recv_timeout`: all subprocesses run through
//! `exec_worker::spawn_git_async` and wake the event loop via `AsyncWakeHandle::notify()`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use kode_buffer::{ByteOffset, MAX_BOUNDED_WINDOW_BYTES};
use kode_git::{BlameLineInfo, parse_blame_porcelain};
use kpui::prelude::{NodeKey, SlotWriter};

use super::gutter_bars::{GitGutterSnapshot, GitHunkInfo, GitLineStatus};
use super::gutter_diff_popup::{GutterPopupActions, emit as emit_gutter_popup};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::git::exec_worker::spawn_git_async;
use crate::workbench_app::messages::{Command, WorkbenchState};

/// Maximum line count compared with the exact LCS matrix before falling back to linear diffing.
const MAX_LCS_LINES: usize = 512;
/// Maximum active-buffer line count recomputed synchronously on unsaved keystrokes.
const MAX_SYNC_GUTTER_RECOMPUTE_LINES: usize = 1000;

/// Cache key guarding synchronous gutter recomputation against redundant work per revision.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ComputedGutterKey {
    rel_path: String,
    doc_rev: u64,
    saved_rev: u64,
    source_gen: u64,
}

enum GutterJobResult {
    HeadBlob { rel_path: String, text: Option<String> },
    Blame { rel_path: String, lines: Vec<(u64, BlameLineInfo, i64)> },
}

#[derive(Debug)]
struct GutterChannel {
    tx: Sender<GutterJobResult>,
    rx: Receiver<GutterJobResult>,
    in_flight_head: Option<String>,
    in_flight_blame: Option<String>,
    /// Cached HEAD blob per repo-relative path; inner `None` negative-caches missing/untracked files.
    base_blob: Option<(String, Option<String>)>,
    /// Last `(path, doc_rev, saved_rev, source_gen)` processed for live gutter refresh.
    computed_key: Option<ComputedGutterKey>,
}

impl Default for GutterChannel {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            in_flight_head: None,
            in_flight_blame: None,
            base_blob: None,
            computed_key: None,
        }
    }
}

/// Cloneable async state handle stored inside `Wave6ShellState`.
#[derive(Clone, Debug, Default)]
pub(crate) struct GutterAsyncState {
    inner: Arc<Mutex<GutterChannel>>,
}

/// Computes a real line-level `GitGutterSnapshot` with status bars and hunk previews.
#[must_use]
pub(crate) fn compute_gutter_snapshot(
    doc_rev: u64,
    repo_gen: u64,
    base_text: &str,
    current_text: &str,
) -> GitGutterSnapshot {
    let base_lines: Vec<&str> = base_text.lines().collect();
    let cur_lines: Vec<&str> = current_text.lines().collect();
    let (statuses, hunks) = if base_lines.len() <= MAX_LCS_LINES && cur_lines.len() <= MAX_LCS_LINES {
        diff_lines_lcs(&base_lines, &cur_lines)
    } else {
        diff_lines_linear(&base_lines, &cur_lines)
    };
    GitGutterSnapshot::new(doc_rev, repo_gen, statuses).with_hunks(hunks)
}

/// Schedules a non-blocking `git show HEAD:<rel_path>` fetch when the base blob is missing or stale.
pub(crate) fn ensure_head_blob_requested(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>) {
    let Some((root, rel_path)) = active_repo_rel_path(state) else {
        return;
    };
    let tx = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else {
            return;
        };
        if guard.base_blob.as_ref().is_some_and(|(p, _)| p == &rel_path)
            || guard.in_flight_head.as_deref() == Some(rel_path.as_str())
        {
            return;
        }
        guard.in_flight_head = Some(rel_path.clone());
        guard.tx.clone()
    };
    let path_for_worker = rel_path.clone();
    let args = vec!["show".to_owned(), format!("HEAD:{rel_path}")];
    let _ = spawn_git_async(root, args, false, move |res| {
        let text = res.ok().filter(|r| r.success).and_then(|r| String::from_utf8(r.stdout).ok());
        let _ = tx.send(GutterJobResult::HeadBlob { rel_path: path_for_worker, text });
        if let Some(handle) = wake {
            handle.notify();
        }
    });
}

/// Schedules a non-blocking `git blame --line-porcelain <rel_path>` fetch for the active file.
pub(crate) fn request_blame_async(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>) {
    let Some((root, rel_path)) = active_repo_rel_path(state) else {
        return;
    };
    let tx = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else {
            return;
        };
        if guard.in_flight_blame.as_deref() == Some(rel_path.as_str()) {
            return;
        }
        guard.in_flight_blame = Some(rel_path.clone());
        guard.tx.clone()
    };
    let path_for_worker = rel_path.clone();
    let args = vec!["blame".to_owned(), "--line-porcelain".to_owned(), "--".to_owned(), rel_path];
    let _ = spawn_git_async(root, args, true, move |res| {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let parsed = res
            .ok()
            .filter(|r| r.success)
            .and_then(|r| String::from_utf8(r.stdout).ok())
            .map(|text| parse_blame_porcelain(&text))
            .unwrap_or_default();
        let lines = parsed
            .into_iter()
            .enumerate()
            .map(|(idx, info)| ((idx + 1) as u64, info, now_secs))
            .collect();
        let _ = tx.send(GutterJobResult::Blame { rel_path: path_for_worker, lines });
        if let Some(handle) = wake {
            handle.notify();
        }
    });
}

/// Drains completed async HEAD/blame payloads non-blockingly and refreshes `state.shell.w6.git_gutter`.
pub(crate) fn poll_gutter_async(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    let drained: Vec<GutterJobResult> = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else {
            return false;
        };
        let mut items = Vec::new();
        while let Ok(item) = guard.rx.try_recv() {
            match &item {
                GutterJobResult::HeadBlob { .. } => guard.in_flight_head = None,
                GutterJobResult::Blame { .. } => guard.in_flight_blame = None,
            }
            items.push(item);
        }
        items
    };
    for item in drained {
        match item {
            GutterJobResult::HeadBlob { rel_path, text } => {
                let missing = text.is_none();
                if let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() {
                    guard.base_blob = Some((rel_path.clone(), text));
                    guard.computed_key = None;
                }
                if missing {
                    if state.shell.w6.git_gutter_path.as_deref() == Some(rel_path.as_str()) {
                        state.shell.w6.git_gutter = None;
                        state.shell.w6.git_gutter_path = None;
                        changed = true;
                    }
                } else {
                    changed |= recompute_active_gutter(state);
                }
            }
            GutterJobResult::Blame { rel_path, lines } => {
                if active_repo_rel_path(state).is_some_and(|(_, cur)| cur == rel_path) {
                    state.shell.w6.blame_lines = lines;
                    changed = true;
                }
            }
        }
    }
    changed
}

/// Recomputes live gutter bars when the cached HEAD blob is stale for `(rel_path, doc_rev)`.
///
/// Unchanged revisions short-circuit in `O(1)`. Files above `MAX_SYNC_GUTTER_RECOMPUTE_LINES`
/// skip synchronous full-file diffing on unsaved keystrokes and recompute only on initial load,
/// explicit save, reload, or checkout so large-file typing latency stays untouched.
pub(crate) fn refresh_active_gutter_if_stale(state: &mut WorkbenchState) -> bool {
    let Some((rel_path, doc_rev, saved_rev, source_gen, line_count)) = active_gutter_meta(state)
    else {
        return false;
    };
    let next_key = ComputedGutterKey {
        rel_path: rel_path.clone(),
        doc_rev,
        saved_rev,
        source_gen,
    };
    let should_recompute = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else {
            return false;
        };
        let has_blob = guard
            .base_blob
            .as_ref()
            .is_some_and(|(p, b)| p == &rel_path && b.is_some());
        if !has_blob || guard.computed_key.as_ref() == Some(&next_key) {
            return false;
        }
        let prev = guard.computed_key.as_ref().filter(|k| k.rel_path == rel_path);
    let is_save_reload_or_init = prev.is_none()
        || prev.is_some_and(|k| k.source_gen != source_gen)
        || (doc_rev == saved_rev && prev.is_some_and(|k| k.saved_rev != saved_rev));
    if line_count > MAX_SYNC_GUTTER_RECOMPUTE_LINES && !is_save_reload_or_init {
        guard.computed_key = Some(next_key);
        false
    } else {
        true
    }
    };
    should_recompute && recompute_active_gutter(state)
}

/// Recomputes `state.shell.w6.git_gutter` from cached HEAD blob and current live buffer text.
pub(crate) fn recompute_active_gutter(state: &mut WorkbenchState) -> bool {
    let Some((rel_path, doc_rev, saved_rev, source_gen, _)) = active_gutter_meta(state) else {
        return false;
    };
    let base_blob = state.shell.w6.git_gutter_sync.inner.lock().ok().and_then(|g| {
        g.base_blob.as_ref().filter(|(p, _)| p == &rel_path).and_then(|(_, b)| b.clone())
    });
    let Some(base_text) = base_blob else { return false; };
    let current = state.controller.try_borrow().ok().and_then(|c| {
        c.active_tab()?
            .buffer()
            .read_bounded_text_window(ByteOffset::ZERO, MAX_BOUNDED_WINDOW_BYTES)
            .ok()
    });
    let Some(cur_text) = current else { return false; };
    let snap = compute_gutter_snapshot(0, 0, &base_text, &cur_text);
    let changed = state.shell.w6.git_gutter.as_ref() != Some(&snap)
        || state.shell.w6.git_gutter_path.as_deref() != Some(rel_path.as_str());
    state.shell.w6.git_gutter = Some(snap);
    state.shell.w6.git_gutter_path = Some(rel_path.clone());
    if let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() {
        guard.computed_key = Some(ComputedGutterKey { rel_path, doc_rev, saved_rev, source_gen });
    }
    changed
}

fn active_gutter_meta(state: &WorkbenchState) -> Option<(String, u64, u64, u64, usize)> {
    let c = state.controller.try_borrow().ok()?;
    if !c.is_git_repo() { return None; }
    let buf = c.active_tab()?.buffer();
    buf.metadata().path()?;
    let rel = c.active_display_path()?;
    if rel.is_empty() || rel.starts_with("untitled") { return None; }
    Some((rel.replace('\\', "/"), buf.revision().raw(), buf.saved_revision().raw(), buf.source_generation().raw(), buf.line_count() as usize))
}

/// Returns the cached `GitGutterSnapshot` only when it matches the currently active file path.
#[must_use]
pub(crate) fn active_git_gutter<'a>(
    context: &'a RenderContext<'_>,
) -> Option<&'a GitGutterSnapshot> {
    active_git_gutter_for_path(context, &context.view.active_path)
}

/// Returns the cached `GitGutterSnapshot` only when it matches the provided file path.
#[must_use]
pub(crate) fn active_git_gutter_for_path<'a>(
    context: &'a RenderContext<'_>,
    path: &str,
) -> Option<&'a GitGutterSnapshot> {
    let active = path.replace('\\', "/");
    let cached = context.shell.w6.git_gutter_path.as_deref()?;
    if active.is_empty() || cached != active {
        return None;
    }
    context.shell.w6.git_gutter.as_ref()
}

/// Emits the Gutter Word-Diff popover with live Prev/Next/Close/Show Full Diff routes.
pub(crate) fn emit_gutter_diff_popup_if_open(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snap: Option<&GitGutterSnapshot>,
) {
    let (Some(hunk_idx), Some(snap)) = (context.shell.w6.gutter_popup_hunk, snap) else {
        return;
    };
    let Some(hunk) = snap.hunks().get(hunk_idx) else {
        return;
    };
    let actions = GutterPopupActions {
        prev_hunk: Some(context.routes.w10.gutter_popup_op.bind(0)),
        next_hunk: Some(context.routes.w10.gutter_popup_op.bind(1)),
        stage_hunk: Some(context.routes.w10.gutter_popup_op.bind(4)),
        revert_hunk: Some(context.routes.w10.gutter_popup_op.bind(2)),
        show_full_diff: Some(context.routes.command.bind(Command::OpenGitLog.raw())),
        close_popup: Some(context.routes.w10.gutter_popup_op.bind(5)),
    };
    emit_gutter_popup(writer, context, node, hunk, hunk_idx, snap.hunks().len(), actions);
}

/// Resolves the click binding opening the Word-Diff popover for the hunk covering `line_number`.
pub(crate) fn gutter_bar_click_action(
    context: &RenderContext<'_>,
    line_number: u64,
) -> Option<kpui::prelude::BoundAction> {
    active_git_gutter(context)?
        .hunks()
        .iter()
        .enumerate()
        .find(|(_, h)| line_number >= h.start_line && line_number <= h.end_line)
        .map(|(idx, _)| context.routes.w10.gutter_popup_op.bind(1000 + idx as u64))
}

fn active_repo_rel_path(state: &WorkbenchState) -> Option<(PathBuf, String)> {
    let c = state.controller.try_borrow().ok()?;
    if !c.is_git_repo() {
        return None;
    }
    // Skip synthetic tabs (e.g. Welcome or untitled buffers) with no backing file on disk.
    c.active_tab()?.buffer().metadata().path()?;
    let rel = c.active_display_path()?;
    if rel.is_empty() || rel.starts_with("untitled") {
        return None;
    }
    let root = PathBuf::from(c.workspace_root_str());
    Some((root, rel.replace('\\', "/")))
}

/// Reports whether a HEAD-blob request is currently in flight (test inspection helper).
#[cfg(test)]
pub(crate) fn is_head_request_in_flight(state: &WorkbenchState) -> bool {
    state
        .shell
        .w6
        .git_gutter_sync
        .inner
        .lock()
        .is_ok_and(|g| g.in_flight_head.is_some())
}

/// Returns the negative-cache-aware base blob slot for `rel_path` (test inspection helper).
#[cfg(test)]
pub(crate) fn cached_base_blob_entry(state: &WorkbenchState) -> Option<(String, Option<String>)> {
    state
        .shell
        .w6
        .git_gutter_sync
        .inner
        .lock()
        .ok()
        .and_then(|g| g.base_blob.clone())
}

/// Injects a completed HEAD blob into the async gutter channel without spawning git (test helper).
#[cfg(test)]
pub(crate) fn enqueue_head_blob_for_test(state: &WorkbenchState, rel_path: &str, text: &str) {
    if let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() {
        let entry = Some((rel_path.to_owned(), Some(text.to_owned())));
        guard.base_blob = entry;
        let _ = guard.tx.send(GutterJobResult::HeadBlob {
            rel_path: rel_path.to_owned(),
            text: Some(text.to_owned()),
        });
    }
}

fn diff_lines_lcs(base: &[&str], cur: &[&str]) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let m = base.len();
    let n = cur.len();
    let cols = n + 1;
    let mut dp = vec![0_u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if base[i] == cur[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0_usize, 0_usize);
    let mut statuses = BTreeMap::new();
    let mut hunks = Vec::new();
    while i < m || j < n {
        if i < m && j < n && base[i] == cur[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (bi0, cj0) = (i, j);
        while (i < m || j < n) && !(i < m && j < n && base[i] == cur[j]) {
            if i < m && (j == n || dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        push_hunk(&base[bi0..i], &cur[cj0..j], cj0, &mut statuses, &mut hunks);
    }
    (statuses, hunks)
}

fn diff_lines_linear(base: &[&str], cur: &[&str]) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let mut statuses = BTreeMap::new();
    let mut hunks = Vec::new();
    let common = base.len().min(cur.len());
    for idx in 0..common {
        if base[idx] != cur[idx] {
            let line = (idx + 1) as u64;
            statuses.insert(line, GitLineStatus::Modified);
            hunks.push(GitHunkInfo {
                start_line: line,
                end_line: line,
                status: GitLineStatus::Modified,
                removed_lines: vec![base[idx].to_owned()],
                added_lines: vec![cur[idx].to_owned()],
            });
        }
    }
    if cur.len() > base.len() {
        push_hunk(&[], &cur[common..], common, &mut statuses, &mut hunks);
    } else if base.len() > cur.len() {
        push_hunk(&base[common..], &[], common, &mut statuses, &mut hunks);
    }
    (statuses, hunks)
}

fn push_hunk(
    removed: &[&str],
    added: &[&str],
    cur_start_0: usize,
    statuses: &mut BTreeMap<u64, GitLineStatus>,
    hunks: &mut Vec<GitHunkInfo>,
) {
    let status = match (removed.is_empty(), added.is_empty()) {
        (true, false) => GitLineStatus::Added,
        (false, true) => GitLineStatus::Deleted,
        _ => GitLineStatus::Modified,
    };
    let start_line = (cur_start_0 + 1) as u64;
    let end_line = if added.is_empty() {
        start_line
    } else {
        (cur_start_0 + added.len()) as u64
    };
    for line in start_line..=end_line {
        statuses.insert(line, status);
    }
    hunks.push(GitHunkInfo {
        start_line,
        end_line,
        status,
        removed_lines: removed.iter().map(|s| (*s).to_owned()).collect(),
        added_lines: added.iter().map(|s| (*s).to_owned()).collect(),
    });
}
