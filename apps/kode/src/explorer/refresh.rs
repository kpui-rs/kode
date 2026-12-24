// @author kongweiguang

//! Topological refresh queue helpers for ignore-policy changes in `ExplorerController`.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use kode_core::workspace::{PreparedDirectory, WorkspaceError, WorkspaceTree};

use super::ExplorerError;

/// Tracks one in-flight directory worker alongside cancellation and refresh ordering metadata.
pub(super) struct PendingExpansion {
    pub(super) directory: String,
    pub(super) receiver: Receiver<Result<PreparedDirectory, WorkspaceError>>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) cancelled: bool,
    pub(super) is_refresh: bool,
    pub(super) join: JoinHandle<()>,
}

/// Spawns one directory worker tagged with whether it advances the topological refresh queue.
pub(super) fn spawn_expansion(
    workspace: &WorkspaceTree,
    directory: String,
    is_refresh: bool,
) -> Result<PendingExpansion, ExplorerError> {
    let tracked_dir = normalize_dir_path(&directory);
    let request = workspace.begin_expansion(&directory)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (sender, receiver) = mpsc::channel();
    let join = thread::Builder::new()
        .name("kode-explorer-expand".to_owned())
        .spawn(move || {
            if worker_cancel.load(Ordering::Acquire) {
                return;
            }
            let prepared = request.prepare();
            if !worker_cancel.load(Ordering::Acquire) {
                let _ = sender.send(prepared);
            }
        })
        .map_err(ExplorerError::ThreadSpawn)?;
    Ok(PendingExpansion {
        directory: tracked_dir,
        receiver,
        cancel,
        cancelled: false,
        is_refresh,
        join,
    })
}

/// Completed non-cancelled outcomes extracted from `pending`.
pub(super) struct PolledBatch {
    pub(super) prepared: Vec<Result<PreparedDirectory, ExplorerError>>,
    pub(super) advance_refresh: bool,
}

/// Drains finished expansion workers, discarding cancelled results without applying them.
pub(super) fn drain_completed(pending: &mut Vec<PendingExpansion>) -> PolledBatch {
    let mut prepared = Vec::new();
    let mut advance_refresh = false;
    let mut index = 0;
    while index < pending.len() {
        match pending[index].receiver.try_recv() {
            Ok(result) => {
                let item = pending.remove(index);
                if item.join.join().is_err() {
                    if !item.cancelled {
                        prepared.push(Err(ExplorerError::WorkerPanicked));
                    }
                    continue;
                }
                if item.cancelled {
                    continue;
                }
                if item.is_refresh {
                    advance_refresh = true;
                }
                prepared.push(result.map_err(ExplorerError::Workspace));
            }
            Err(TryRecvError::Disconnected) if pending[index].join.is_finished() => {
                let item = pending.remove(index);
                let _ = item.join.join();
                if !item.cancelled {
                    if item.is_refresh {
                        advance_refresh = true;
                    }
                    prepared.push(Err(ExplorerError::WorkerPanicked));
                }
            }
            Err(TryRecvError::Disconnected | TryRecvError::Empty) => index += 1,
        }
    }
    PolledBatch {
        prepared,
        advance_refresh,
    }
}

/// Collects loaded, pending, and queued directories plus all ancestors in topological order.
///
/// Refreshing strictly root-first ensures every child worker snapshots its parent's updated
/// `.gitignore` matcher rather than a stale pre-toggle copy.
pub(super) fn collect_refresh_targets(
    workspace: &WorkspaceTree,
    pending: &[PendingExpansion],
    queued: impl IntoIterator<Item = String>,
) -> VecDeque<String> {
    let mut seed: BTreeSet<String> = workspace
        .known_paths()
        .into_iter()
        .filter(|path| {
            workspace.is_loaded(path) && workspace.entry(path).is_some_and(|e| e.is_dir())
        })
        .collect();
    for item in pending {
        seed.insert(item.directory.clone());
    }
    for dir in queued {
        seed.insert(dir);
    }
    let mut expanded = BTreeSet::new();
    expanded.insert(String::new());
    for dir in seed {
        insert_with_ancestors(&mut expanded, &dir);
    }
    let mut ordered: Vec<String> = expanded.into_iter().collect();
    ordered.sort_by(|a, b| dir_depth(a).cmp(&dir_depth(b)).then_with(|| a.cmp(b)));
    ordered.into_iter().collect()
}

/// Normalizes a workspace-relative directory path for ancestor comparisons.
pub(super) fn normalize_dir_path(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_string()
}

/// Returns whether `ancestor` equals `path` or is a strict parent directory of `path`.
pub(super) fn is_ancestor_or_self(ancestor: &str, path: &str) -> bool {
    if ancestor.is_empty() || ancestor == path {
        return true;
    }
    path.strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Enqueues `directory` and any unloaded, non-in-flight ancestors in `(depth, path)` order.
pub(super) fn enqueue_refresh_target(
    workspace: &WorkspaceTree,
    pending: &[PendingExpansion],
    queue: &mut VecDeque<String>,
    directory: &str,
) {
    let mut all: BTreeSet<String> = queue.drain(..).collect();
    let mut ancestors = BTreeSet::new();
    insert_with_ancestors(&mut ancestors, directory);
    for dir in ancestors {
        if dir == directory {
            all.insert(dir);
            continue;
        }
        let inflight = pending
            .iter()
            .any(|item| !item.cancelled && item.directory == dir);
        if !workspace.is_loaded(&dir) && !inflight {
            all.insert(dir);
        }
    }
    let mut ordered: Vec<String> = all.into_iter().collect();
    ordered.sort_by(|a, b| dir_depth(a).cmp(&dir_depth(b)).then_with(|| a.cmp(b)));
    *queue = ordered.into_iter().collect();
}

/// Inserts a normalized directory path and every ancestor directory up to root (`""`).
fn insert_with_ancestors(target: &mut BTreeSet<String>, path: &str) {
    let normalized = path.replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        target.insert(String::new());
        return;
    }
    let mut current = trimmed;
    loop {
        target.insert(current.to_string());
        let Some((parent, _)) = current.rsplit_once('/') else {
            break;
        };
        current = parent;
    }
}

/// Returns topological depth where workspace root `""` has depth 0.
fn dir_depth(path: &str) -> usize {
    if path.is_empty() {
        0
    } else {
        path.bytes().filter(|&byte| byte == b'/').count() + 1
    }
}
