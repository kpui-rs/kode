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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
/// Maximum active-buffer line count recomputed automatically after unsaved keystrokes.
const MAX_SYNC_GUTTER_RECOMPUTE_LINES: usize = 1000;
/// Debounce window coalescing unsaved keystroke bursts before live gutter diff runs.
pub(crate) const GUTTER_DEBOUNCE: Duration = Duration::from_millis(120);

/// Holds the computed key, revision metadata, and debounce state for one async gutter channel.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ComputedGutterKey { rel_path: String, doc_rev: u64, saved_rev: u64, source_gen: u64 }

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
    /// Unsaved edit awaiting debounce expiry before live gutter diff recomputes.
    pending_debounce: Option<(ComputedGutterKey, Instant)>,
    /// Guards spawning at most one sleeping wakeup thread across rapid keystroke bursts.
    debounce_timer_armed: bool,
}

impl Default for GutterChannel {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx, rx, in_flight_head: None, in_flight_blame: None, base_blob: None,
            computed_key: None, pending_debounce: None, debounce_timer_armed: false,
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
    let Some((root, rel_path)) = active_repo_rel_path(state) else { return; };
    let tx = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else { return; };
        if guard.base_blob.as_ref().is_some_and(|(p, _)| p == &rel_path)
            || guard.in_flight_head.as_deref() == Some(rel_path.as_str()) { return; }
        guard.in_flight_head = Some(rel_path.clone());
        guard.tx.clone()
    };
    let path_for_worker = rel_path.clone();
    let _ = spawn_git_async(root, vec!["show".to_owned(), format!("HEAD:{rel_path}")], false, move |res| {
        let text = res.ok().filter(|r| r.success).and_then(|r| String::from_utf8(r.stdout).ok());
        let _ = tx.send(GutterJobResult::HeadBlob { rel_path: path_for_worker, text });
        if let Some(handle) = wake { handle.notify(); }
    });
}

/// Schedules a non-blocking `git blame --line-porcelain <rel_path>` fetch for the active file.
pub(crate) fn request_blame_async(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>) {
    let Some((root, rel_path)) = active_repo_rel_path(state) else { return; };
    let tx = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else { return; };
        if guard.in_flight_blame.as_deref() == Some(rel_path.as_str()) { return; }
        guard.in_flight_blame = Some(rel_path.clone());
        guard.tx.clone()
    };
    let path_for_worker = rel_path.clone();
    let _ = spawn_git_async(root, vec!["blame".to_owned(), "--line-porcelain".to_owned(), "--".to_owned(), rel_path], true, move |res| {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let parsed = res.ok().filter(|r| r.success).and_then(|r| String::from_utf8(r.stdout).ok())
            .map(|text| parse_blame_porcelain(&text)).unwrap_or_default();
        let lines = parsed.into_iter().enumerate().map(|(i, info)| ((i + 1) as u64, info, now_secs)).collect();
        let _ = tx.send(GutterJobResult::Blame { rel_path: path_for_worker, lines });
        if let Some(handle) = wake { handle.notify(); }
    });
}

/// Drains completed async HEAD/blame payloads non-blockingly and refreshes `state.shell.w6.git_gutter`.
pub(crate) fn poll_gutter_async(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    let drained: Vec<GutterJobResult> = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else { return false; };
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
                    guard.pending_debounce = None;
                }
                if !missing { changed |= recompute_active_gutter(state); }
                else if state.shell.w6.git_gutter_path.as_deref() == Some(rel_path.as_str()) {
                    state.shell.w6.git_gutter = None;
                    state.shell.w6.git_gutter_path = None;
                    changed = true;
                }
            }
            GutterJobResult::Blame { rel_path, lines } if active_repo_rel_path(state).is_some_and(|(_, cur)| cur == rel_path) => {
                state.shell.w6.blame_lines = lines;
                changed = true;
            }
            GutterJobResult::Blame { .. } => {}
        }
    }
    changed
}

/// Recomputes live gutter bars immediately when stale (used by direct regression tests).
#[cfg(test)]
pub(crate) fn refresh_active_gutter_if_stale(state: &mut WorkbenchState) -> bool {
    let Some((rel_path, doc_rev, saved_rev, source_gen, line_count)) = active_gutter_meta(state) else { return false; };
    let next_key = ComputedGutterKey { rel_path: rel_path.clone(), doc_rev, saved_rev, source_gen };
    let should_recompute = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else { return false; };
        let has_blob = guard.base_blob.as_ref().is_some_and(|(p, b)| p == &rel_path && b.is_some());
        if !has_blob || guard.computed_key.as_ref() == Some(&next_key) { return false; }
        let prev = guard.computed_key.as_ref().filter(|k| k.rel_path == rel_path);
        if line_count > MAX_SYNC_GUTTER_RECOMPUTE_LINES && !is_save_reload_or_init(prev, &next_key) {
            guard.computed_key = Some(next_key);
            guard.pending_debounce = None;
            false
        } else {
            guard.pending_debounce = None;
            true
        }
    };
    should_recompute && recompute_active_gutter(state)
}

/// Refreshes live gutter bars with a `GUTTER_DEBOUNCE` delay on unsaved keystroke bursts.
///
/// Initial HEAD-blob load, explicit Save, Reload, and Checkout bypass debounce and recompute
/// immediately. Rapid unsaved edits reuse a single one-shot timer thread that notifies `wake`.
pub(crate) fn refresh_active_gutter_debounced(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>) -> bool {
    refresh_active_gutter_debounced_at(state, wake, Instant::now())
}

fn refresh_active_gutter_debounced_at(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>, now: Instant) -> bool {
    let Some((rel_path, doc_rev, saved_rev, source_gen, line_count)) = active_gutter_meta(state) else { return false; };
    let next_key = ComputedGutterKey { rel_path: rel_path.clone(), doc_rev, saved_rev, source_gen };
    let (recompute, arm_wake) = {
        let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() else { return false; };
        if !guard.base_blob.as_ref().is_some_and(|(p, b)| p == &rel_path && b.is_some()) {
            guard.pending_debounce = None;
            return false;
        }
        if guard.computed_key.as_ref() == Some(&next_key) {
            guard.pending_debounce = None;
            return false;
        }
        let prev = guard.computed_key.as_ref().filter(|k| k.rel_path == rel_path);
        if is_save_reload_or_init(prev, &next_key) {
            guard.pending_debounce = None;
            (true, false)
        } else if line_count > MAX_SYNC_GUTTER_RECOMPUTE_LINES {
            guard.computed_key = Some(next_key);
            guard.pending_debounce = None;
            return false;
        } else if guard.pending_debounce.as_ref().is_some_and(|(k, d)| k == &next_key && now >= *d) {
            guard.pending_debounce = None;
            (true, false)
        } else {
            if !guard.pending_debounce.as_ref().is_some_and(|(k, _)| k == &next_key) {
                guard.pending_debounce = Some((next_key, now + GUTTER_DEBOUNCE));
            }
            let arm = !guard.debounce_timer_armed && wake.is_some();
            if arm { guard.debounce_timer_armed = true; }
            (false, arm)
        }
    };
    if arm_wake && let Some(handle) = wake {
        spawn_debounce_timer(Arc::clone(&state.shell.w6.git_gutter_sync.inner), handle);
    }
    recompute && recompute_active_gutter(state)
}

fn is_save_reload_or_init(prev: Option<&ComputedGutterKey>, next: &ComputedGutterKey) -> bool {
    prev.is_none()
        || prev.is_some_and(|k| k.source_gen != next.source_gen)
        || (next.doc_rev == next.saved_rev && prev.is_some_and(|k| k.saved_rev != next.saved_rev))
}

fn spawn_debounce_timer(inner: Arc<Mutex<GutterChannel>>, wake: AsyncWakeHandle) {
    let thread_inner = Arc::clone(&inner);
    let spawned = std::thread::Builder::new().name("kode-gutter-debounce".to_owned()).spawn(move || {
        loop {
            let sleep_for = {
                let Ok(mut guard) = thread_inner.lock() else { return; };
                let Some((_, deadline)) = guard.pending_debounce.as_ref() else {
                    guard.debounce_timer_armed = false; return;
                };
                let now = Instant::now();
                if now >= *deadline { guard.debounce_timer_armed = false; break; }
                deadline.saturating_duration_since(now)
            };
            std::thread::sleep(sleep_for);
        }
        wake.notify();
    });
    if spawned.is_err() && let Ok(mut guard) = inner.lock() { guard.debounce_timer_armed = false; }
}

/// Recomputes `state.shell.w6.git_gutter` from cached HEAD blob and current live buffer text.
pub(crate) fn recompute_active_gutter(state: &mut WorkbenchState) -> bool {
    let Some((rel_path, doc_rev, saved_rev, source_gen, _)) = active_gutter_meta(state) else { return false; };
    let base_blob = state.shell.w6.git_gutter_sync.inner.lock().ok()
        .and_then(|g| g.base_blob.as_ref().filter(|(p, _)| p == &rel_path).and_then(|(_, b)| b.clone()));
    let Some(base_text) = base_blob else { return false; };
    let current = state.controller.try_borrow().ok().and_then(|c| {
        c.active_tab()?.buffer().read_bounded_text_window(ByteOffset::ZERO, MAX_BOUNDED_WINDOW_BYTES).ok()
    });
    let Some(cur_text) = current else { return false; };
    let snap = compute_gutter_snapshot(0, 0, &base_text, &cur_text);
    let changed = state.shell.w6.git_gutter.as_ref() != Some(&snap)
        || state.shell.w6.git_gutter_path.as_deref() != Some(rel_path.as_str());
    state.shell.w6.git_gutter = Some(snap);
    state.shell.w6.git_gutter_path = Some(rel_path.clone());
    if let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() {
        guard.computed_key = Some(ComputedGutterKey { rel_path, doc_rev, saved_rev, source_gen });
        guard.pending_debounce = None;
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
pub(crate) fn active_git_gutter<'a>(context: &'a RenderContext<'_>) -> Option<&'a GitGutterSnapshot> {
    active_git_gutter_for_path(context, &context.view.active_path)
}

/// Returns the cached `GitGutterSnapshot` only when it matches the provided file path.
#[must_use]
pub(crate) fn active_git_gutter_for_path<'a>(context: &'a RenderContext<'_>, path: &str) -> Option<&'a GitGutterSnapshot> {
    let active = path.replace('\\', "/");
    let cached = context.shell.w6.git_gutter_path.as_deref()?;
    if active.is_empty() || cached != active { return None; }
    context.shell.w6.git_gutter.as_ref()
}

/// Emits the Gutter Word-Diff popover with live Prev/Next/Close/Show Full Diff routes.
pub(crate) fn emit_gutter_diff_popup_if_open(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, snap: Option<&GitGutterSnapshot>) {
    let (Some(hunk_idx), Some(snap)) = (context.shell.w6.gutter_popup_hunk, snap) else { return; };
    let Some(hunk) = snap.hunks().get(hunk_idx) else { return; };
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
pub(crate) fn gutter_bar_click_action(context: &RenderContext<'_>, line_number: u64) -> Option<kpui::prelude::BoundAction> {
    active_git_gutter(context)?.hunks().iter().enumerate()
        .find(|(_, h)| line_number >= h.start_line && line_number <= h.end_line)
        .map(|(idx, _)| context.routes.w10.gutter_popup_op.bind(1000 + idx as u64))
}

fn active_repo_rel_path(state: &WorkbenchState) -> Option<(PathBuf, String)> {
    let c = state.controller.try_borrow().ok()?;
    if !c.is_git_repo() { return None; }
    // Skip synthetic tabs (e.g. Welcome or untitled buffers) with no backing file on disk.
    c.active_tab()?.buffer().metadata().path()?;
    let rel = c.active_display_path()?;
    if rel.is_empty() || rel.starts_with("untitled") { return None; }
    Some((PathBuf::from(c.workspace_root_str()), rel.replace('\\', "/")))
}

/// Reports whether a HEAD-blob request is currently in flight (test inspection helper).
#[cfg(test)]
pub(crate) fn is_head_request_in_flight(state: &WorkbenchState) -> bool {
    state.shell.w6.git_gutter_sync.inner.lock().is_ok_and(|g| g.in_flight_head.is_some())
}

/// Returns the negative-cache-aware base blob slot for `rel_path` (test inspection helper).
#[cfg(test)]
pub(crate) fn cached_base_blob_entry(state: &WorkbenchState) -> Option<(String, Option<String>)> {
    state.shell.w6.git_gutter_sync.inner.lock().ok().and_then(|g| g.base_blob.clone())
}

/// Injects a completed HEAD blob into the async gutter channel without spawning git (test helper).
#[cfg(test)]
pub(crate) fn enqueue_head_blob_for_test(state: &WorkbenchState, rel_path: &str, text: &str) {
    if let Ok(mut guard) = state.shell.w6.git_gutter_sync.inner.lock() {
        guard.base_blob = Some((rel_path.to_owned(), Some(text.to_owned())));
        let _ = guard.tx.send(GutterJobResult::HeadBlob { rel_path: rel_path.to_owned(), text: Some(text.to_owned()) });
    }
}

fn diff_lines_lcs(base: &[&str], cur: &[&str]) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let (m, n, cols) = (base.len(), cur.len(), cur.len() + 1);
    let mut dp = vec![0_u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if base[i] == cur[j] { dp[(i + 1) * cols + (j + 1)] + 1 }
                else { dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)]) };
        }
    }
    let (mut i, mut j, mut statuses, mut hunks) = (0_usize, 0_usize, BTreeMap::new(), Vec::new());
    while i < m || j < n {
        if i < m && j < n && base[i] == cur[j] { i += 1; j += 1; continue; }
        let (bi0, cj0) = (i, j);
        while (i < m || j < n) && !(i < m && j < n && base[i] == cur[j]) {
            if i < m && (j == n || dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)]) { i += 1; } else { j += 1; }
        }
        push_hunk(&base[bi0..i], &cur[cj0..j], cj0, &mut statuses, &mut hunks);
    }
    (statuses, hunks)
}

fn diff_lines_linear(base: &[&str], cur: &[&str]) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let (mut statuses, mut hunks, common) = (BTreeMap::new(), Vec::new(), base.len().min(cur.len()));
    for idx in 0..common {
        if base[idx] != cur[idx] {
            let line = (idx + 1) as u64;
            statuses.insert(line, GitLineStatus::Modified);
            hunks.push(GitHunkInfo {
                start_line: line, end_line: line, status: GitLineStatus::Modified,
                removed_lines: vec![base[idx].to_owned()], added_lines: vec![cur[idx].to_owned()],
            });
        }
    }
    if cur.len() > base.len() { push_hunk(&[], &cur[common..], common, &mut statuses, &mut hunks); }
    else if base.len() > cur.len() { push_hunk(&base[common..], &[], common, &mut statuses, &mut hunks); }
    (statuses, hunks)
}

fn push_hunk(removed: &[&str], added: &[&str], cur_start_0: usize, statuses: &mut BTreeMap<u64, GitLineStatus>, hunks: &mut Vec<GitHunkInfo>) {
    let status = match (removed.is_empty(), added.is_empty()) {
        (true, false) => GitLineStatus::Added,
        (false, true) => GitLineStatus::Deleted,
        _ => GitLineStatus::Modified,
    };
    let start_line = (cur_start_0 + 1) as u64;
    let end_line = if added.is_empty() { start_line } else { (cur_start_0 + added.len()) as u64 };
    for line in start_line..=end_line { statuses.insert(line, status); }
    hunks.push(GitHunkInfo {
        start_line, end_line, status,
        removed_lines: removed.iter().map(|s| (*s).to_owned()).collect(),
        added_lines: added.iter().map(|s| (*s).to_owned()).collect(),
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use kpui::prelude::WindowId;
    use super::*;
    use crate::workbench_app::controller::KodeWorkbench;

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

    fn temp_repo(base: &str) -> (PathBuf, WorkbenchState) {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("kode-w23-gutter-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(&root).args(args).output().unwrap_or_else(|e| panic!("git: {e}"));
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "--quiet"]); git(&["config", "user.email", "t@example.com"]); git(&["config", "user.name", "T"]);
        std::fs::write(root.join("perf_500.rs"), base).unwrap_or_else(|e| panic!("write: {e}"));
        git(&["add", "perf_500.rs"]); git(&["commit", "--quiet", "-m", "init"]);
        let mut c = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
        c.open_file("perf_500.rs").unwrap_or_else(|e| panic!("open: {e}"));
        (root, WorkbenchState::new(Rc::new(RefCell::new(c)), WindowId::INVALID))
    }

    #[test]
    fn unsaved_keystroke_burst_debounces_until_120ms_and_save_recomputes_immediately() {
        let base: String = (0..500).map(|i| format!("let line_{i} = {i};\n")).collect();
        let (root, mut state) = temp_repo(&base);
        enqueue_head_blob_for_test(&state, "perf_500.rs", &base);
        assert!(poll_gutter_async(&mut state));
        assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(0));
        let t0 = Instant::now();
        for ch in ["a", "b"] {
            { let mut c = state.controller.borrow_mut(); c.select_byte_range(0, 0); let _ = c.replace_selection_or_insert(ch); }
            assert!(!refresh_active_gutter_debounced_at(&mut state, None, t0 + Duration::from_millis(20)));
            assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(0));
        }
        let burst = t0 + Duration::from_millis(20);
        assert!(!refresh_active_gutter_debounced_at(&mut state, None, burst + Duration::from_millis(119)));
        assert!(refresh_active_gutter_debounced_at(&mut state, None, burst + GUTTER_DEBOUNCE));
        assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(1));
        { let mut c = state.controller.borrow_mut(); c.select_byte_range(0, 0); let _ = c.replace_selection_or_insert("// save\n"); }
        assert!(!refresh_active_gutter_debounced_at(&mut state, None, burst + Duration::from_millis(200)));
        { let mut c = state.controller.borrow_mut(); c.save_active().unwrap_or_else(|e| panic!("save: {e}")); }
        assert!(refresh_active_gutter_debounced_at(&mut state, None, burst + Duration::from_millis(201)));
        assert!(state.shell.w6.git_gutter.as_ref().is_some_and(|s| !s.hunks().is_empty()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn debounce_timer_notifies_async_wake_once_after_window() {
        let base = "fn main() {\n    let x = 1;\n}\n";
        let (root, mut state) = temp_repo(base);
        enqueue_head_blob_for_test(&state, "perf_500.rs", base);
        let _ = poll_gutter_async(&mut state);
        let wake = AsyncWakeHandle::default();
        { let mut c = state.controller.borrow_mut(); c.select_byte_range(0, 0); let _ = c.replace_selection_or_insert("// x\n"); }
        assert!(!refresh_active_gutter_debounced(&mut state, Some(wake.clone())));
        assert!(!wake.take());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !wake.take() { std::thread::sleep(Duration::from_millis(10)); }
        assert!(refresh_active_gutter_debounced(&mut state, Some(wake)));
        assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(1));
        let _ = std::fs::remove_dir_all(&root);
    }
}
