// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking HEAD blob diff -> `GitGutterSnapshot`, async blame cache, and hunk popover wiring.
//!
//! Zero UI-thread `Command::new("git")` or `recv_timeout`: all subprocesses run through
//! `exec_worker::spawn_git_async` and wake the event loop via `AsyncWakeHandle::notify()`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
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
use crate::workbench_app::messages::WorkbenchState;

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
    Blame { rel_path: String, doc_rev: u64, req_gen: u64, lines: Vec<(u64, BlameLineInfo, i64)> },
}

#[derive(Debug)]
struct GutterChannel {
    tx: Sender<GutterJobResult>,
    rx: Receiver<GutterJobResult>,
    in_flight_head: Option<String>,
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
            tx, rx, in_flight_head: None, base_blob: None,
            computed_key: None, pending_debounce: None, debounce_timer_armed: false,
        }
    }
}

/// Right-click context menu snapshot anchored to a specific editor gutter line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GutterContextMenuState {
    pub(crate) line_number: u64,
    pub(crate) anchor_pos: (f32, f32),
    pub(crate) commit_oid: Option<String>,
}

/// Cloneable async state handle stored inside `Wave6ShellState`.
#[derive(Clone, Debug, Default)]
pub(crate) struct GutterAsyncState {
    inner: Arc<Mutex<GutterChannel>>,
    blame: super::blame_ui::BlameCacheState,
    blame_active_rev: Arc<AtomicU64>,
    gutter_menu: Arc<Mutex<Option<GutterContextMenuState>>>,
}

impl GutterAsyncState {
    /// Returns `true` when the active visible `blame_lines` belong to `active_path`.
    #[must_use]
    pub(crate) fn blame_matches_active(&self, active_path: &str) -> bool {
        self.blame.matches_active_path(active_path)
    }

    /// Bumps the monotonic revision whenever active blame lines or ownership change.
    pub(crate) fn bump_blame_rev(&self) { self.blame_active_rev.fetch_add(1, Ordering::Relaxed); }

    /// Returns the monotonic revision for active blame data (used by impact hashing).
    #[must_use]
    pub(crate) fn blame_rev(&self) -> u64 { self.blame_active_rev.load(Ordering::Relaxed) }

    /// Returns the open gutter context menu snapshot, if any.
    #[must_use]
    pub(crate) fn gutter_menu(&self) -> Option<GutterContextMenuState> {
        self.gutter_menu.lock().ok().and_then(|g| g.clone())
    }

    /// Stores or clears the open gutter context menu snapshot.
    pub(crate) fn set_gutter_menu(&self, menu: Option<GutterContextMenuState>) {
        if let Ok(mut guard) = self.gutter_menu.lock() { *guard = menu; }
    }

    /// Returns the open anchored blame commit popover snapshot, if any.
    #[must_use]
    pub(crate) fn blame_popover(&self) -> Option<crate::workbench_app::emit::overlays::blame_popover::BlamePopoverState> { self.blame.popover() }

    /// Stores or clears the open anchored blame commit popover snapshot.
    pub(crate) fn set_blame_popover(&self, p: Option<crate::workbench_app::emit::overlays::blame_popover::BlamePopoverState>) { self.blame.set_popover(p); }

    /// Pre-populates the blame cache inside unit and integration tests.
    #[cfg(test)]
    pub(crate) fn blame_store_for_test(&self, rel_path: &str, doc_rev: u64, lines: Vec<(u64, BlameLineInfo, i64)>) {
        self.blame.store(rel_path, doc_rev, lines);
    }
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
    if state.shell.w6.blame_visible { request_blame_async(state, wake.clone()); }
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

/// Computes an `O(1)` editor-region signature for visible Git Blame annotations.
#[must_use]
pub(crate) fn blame_gutter_impact_hash(shell: &crate::workbench_app::shell_state::ShellState) -> u64 {
    let pop_h = crate::workbench_app::emit::overlays::blame_popover::blame_popover_impact_hash(shell);
    if !shell.w6.blame_visible && shell.w6.blame_lines.is_empty() && pop_h == 0 { return 0; }
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ u64::from(shell.w6.blame_visible) ^ pop_h.rotate_left(29);
    h = h.rotate_left(7) ^ shell.w6.git_gutter_sync.blame_rev();
    h = h.rotate_left(11) ^ (shell.w6.blame_lines.len() as u64);
    for entry in [shell.w6.blame_lines.first(), shell.w6.blame_lines.last()].into_iter().flatten() {
        h = h.rotate_left(5) ^ entry.0 ^ (entry.1.author_time_secs as u64);
        for &b in entry.1.oid.as_str().as_bytes() { h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3); }
    }
    if h == 0 { 1 } else { h }
}

/// Toggles inline Git Blame cleanly: clears when disabled or fetches cached/async blame when enabled.
pub(crate) fn set_blame_visible(state: &mut WorkbenchState, visible: bool) {
    state.shell.w6.blame_visible = visible;
    state.shell.w6.git_gutter_sync.bump_blame_rev();
    if !visible {
        state.shell.w6.blame_lines.clear();
        state.shell.w6.git_gutter_sync.blame.clear_active();
        state.shell.w6.git_gutter_sync.set_blame_popover(None);
        return;
    }
    let wake = state.controller.try_borrow().ok().and_then(|c| c.wake_handle());
    request_blame_async(state, wake);
}

/// Schedules a non-blocking `git blame --line-porcelain <repo_rel_path>` fetch cached per `(display_path, doc_rev)`.
pub(crate) fn request_blame_async(state: &mut WorkbenchState, wake: Option<AsyncWakeHandle>) {
    let Some(target) = super::blame_ui::resolve_active_blame_target(state) else { return; };
    let blame_cache = state.shell.w6.git_gutter_sync.blame.clone();
    if let Some(lines) = blame_cache.lookup_cached(&target.display_path, target.doc_rev) {
        if state.shell.w6.blame_lines != lines { state.shell.w6.blame_lines = lines; state.shell.w6.git_gutter_sync.bump_blame_rev(); }
        return;
    }
    let Some(req_gen) = blame_cache.begin_in_flight(&target.display_path, target.doc_rev) else { return; };
    let Ok(tx) = state.shell.w6.git_gutter_sync.inner.lock().map(|g| g.tx.clone()) else { return; };
    let path_for_worker = target.display_path;
    let _ = spawn_git_async(target.repo_root, vec!["blame".to_owned(), "--line-porcelain".to_owned(), "--".to_owned(), target.repo_rel_path], true, move |res| {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let parsed = res.ok().filter(|r| r.success).and_then(|r| String::from_utf8(r.stdout).ok())
            .map(|text| parse_blame_porcelain(&text)).unwrap_or_default();
        let lines = parsed.into_iter().enumerate().map(|(i, info)| ((i + 1) as u64, info, now_secs)).collect();
        let _ = tx.send(GutterJobResult::Blame { rel_path: path_for_worker, doc_rev: target.doc_rev, req_gen, lines });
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
            if matches!(&item, GutterJobResult::HeadBlob { .. }) { guard.in_flight_head = None; }
            items.push(item);
        }
        items
    };
    if drained.is_empty() { return false; }
    let active_blame_key = drained.iter().any(|item| matches!(item, GutterJobResult::Blame { .. })).then(|| super::blame_ui::resolve_active_blame_target(state).map(|t| (t.display_path, t.doc_rev))).flatten();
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
            GutterJobResult::Blame { rel_path, doc_rev, req_gen, lines } => {
                let is_current = state.shell.w6.git_gutter_sync.blame.finish_in_flight(&rel_path, doc_rev, req_gen);
                let active_match = active_blame_key.as_ref().is_some_and(|(cur, rev)| cur == &rel_path && *rev == doc_rev);
                if active_match {
                    state.shell.w6.git_gutter_sync.blame.store_with_activation(&rel_path, doc_rev, lines.clone(), is_current);
                    if is_current {
                        state.shell.w6.blame_lines = lines;
                        state.shell.w6.git_gutter_sync.bump_blame_rev();
                        changed = true;
                    }
                }
            }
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

/// Emits the Gutter inline change preview popover with live hunk toolbar routes.
pub(crate) fn emit_gutter_diff_popup_if_open(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, snap: Option<&GitGutterSnapshot>) {
    let (Some(hunk_idx), Some(snap)) = (context.shell.w6.gutter_popup_hunk, snap) else { return; };
    let Some(hunk) = snap.hunks().get(hunk_idx) else { return; };
    let op = context.routes.w10.gutter_popup_op;
    let actions = GutterPopupActions {
        prev_hunk: Some(op.bind(0)), next_hunk: Some(op.bind(1)), stage_hunk: Some(op.bind(4)),
        revert_hunk: Some(op.bind(2)), copy_old_text: (!hunk.removed_lines.is_empty()).then(|| op.bind(6)),
        show_full_diff: Some(op.bind(7)), close_popup: Some(op.bind(5)),
    };
    emit_gutter_popup(writer, context, node, hunk, hunk_idx, snap.hunks().len(), actions);
}

/// Resolves the click binding opening the Word-Diff popover for the hunk covering `line_number`.
pub(crate) fn gutter_bar_click_action(context: &RenderContext<'_>, line_number: u64) -> Option<kpui::prelude::BoundAction> {
    active_git_gutter(context)?.hunks().iter().enumerate()
        .find(|(_, h)| line_number >= h.start_line && line_number <= h.end_line)
        .map(|(idx, _)| context.routes.w10.gutter_popup_op.bind(1000 + idx as u64))
}

fn active_repo_rel_path_and_rev(state: &WorkbenchState) -> Option<(PathBuf, String, u64)> {
    let c = state.controller.try_borrow().ok()?;
    if !c.is_git_repo() { return None; }
    let buf = c.active_tab()?.buffer();
    buf.metadata().path()?;
    let rel = c.active_display_path()?;
    if rel.is_empty() || rel.starts_with("untitled") { return None; }
    Some((PathBuf::from(c.workspace_root_str()), rel.replace('\\', "/"), buf.revision().raw()))
}

pub(crate) fn active_repo_rel_path(state: &WorkbenchState) -> Option<(PathBuf, String)> {
    active_repo_rel_path_and_rev(state).map(|(root, rel, _)| (root, rel))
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
            hunks.push(GitHunkInfo { start_line: line, end_line: line, status: GitLineStatus::Modified, removed_lines: vec![base[idx].to_owned()], added_lines: vec![cur[idx].to_owned()] });
        }
    }
    if cur.len() > base.len() { push_hunk(&[], &cur[common..], common, &mut statuses, &mut hunks); }
    else if base.len() > cur.len() { push_hunk(&base[common..], &[], common, &mut statuses, &mut hunks); }
    (statuses, hunks)
}

fn push_hunk(removed: &[&str], added: &[&str], cur_start_0: usize, statuses: &mut BTreeMap<u64, GitLineStatus>, hunks: &mut Vec<GitHunkInfo>) {
    let status = match (removed.is_empty(), added.is_empty()) { (true, false) => GitLineStatus::Added, (false, true) => GitLineStatus::Deleted, _ => GitLineStatus::Modified };
    let start_line = (cur_start_0 + 1) as u64;
    let end_line = if added.is_empty() { start_line } else { (cur_start_0 + added.len()) as u64 };
    for line in start_line..=end_line { statuses.insert(line, status); }
    hunks.push(GitHunkInfo { start_line, end_line, status, removed_lines: removed.iter().map(|s| (*s).to_owned()).collect(), added_lines: added.iter().map(|s| (*s).to_owned()).collect() });
}

#[cfg(test)]
#[path = "gutter_diff_tests.rs"]
mod tests;
