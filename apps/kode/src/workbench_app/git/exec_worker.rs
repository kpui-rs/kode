// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker boundary for Git subprocess execution and bounded blob/stage reads.
//!
//! Keeping `std::process::Command::new("git")` isolated here keeps controller files free of
//! direct subprocess calls while applying `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`,
//! secret redaction, and bounded output capture consistently.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

/// Maximum bytes materialized when reading left/right image diff blobs or merge conflict stages.
pub(crate) const MAX_DIFF_BLOB_BYTES: usize = 16 * 1024 * 1024;
/// Default wait budget for worker-backed command outcomes returning synchronously to callers.
const WORKER_TIMEOUT: Duration = Duration::from_secs(30);

/// Captured redacted output of one background Git subprocess invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitOpResult {
    pub(crate) success: bool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr_redacted: String,
}

/// Spawns a non-blocking Git command on a named worker thread and notifies `on_done` on exit.
#[allow(dead_code, reason = "Used by non-blocking background Git actions and async waker hooks.")]
pub(crate) fn spawn_git_async(
    worktree: PathBuf,
    args: Vec<String>,
    literal_pathspecs: bool,
    on_done: impl FnOnce(Result<GitOpResult, String>) + Send + 'static,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("kode-git-async".to_owned())
        .spawn(move || {
            let owned_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let result = execute_git(&worktree, &owned_refs, literal_pathspecs);
            on_done(result);
        })
        .map(|_| ())
        .map_err(|err| format!("failed to spawn git worker: {err}"))
}

/// Runs one Git command on a dedicated worker thread with a bounded receive timeout.
pub(crate) fn run_git_on_worker(
    worktree: &Path,
    args: &[&str],
    literal_pathspecs: bool,
) -> Result<GitOpResult, String> {
    let dir = worktree.to_path_buf();
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("kode-git-op".to_owned())
        .spawn(move || {
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            let _ = tx.send(execute_git(&dir, &refs, literal_pathspecs));
        })
        .map_err(|err| format!("failed to spawn git worker: {err}"))?;
    rx.recv_timeout(WORKER_TIMEOUT)
        .map_err(|err| format!("git worker timed out or disconnected: {err}"))?
}

/// Reads a Git object blob (e.g. `HEAD:path`, `:1:path`, `:2:path`, `:3:path`) bounded by `MAX_DIFF_BLOB_BYTES`.
pub(crate) fn read_git_object_bytes(worktree: &Path, spec: &str) -> Option<Vec<u8>> {
    let res = run_git_on_worker(worktree, &["show", spec], false).ok()?;
    if !res.success || res.stdout.len() > MAX_DIFF_BLOB_BYTES {
        return None;
    }
    Some(res.stdout)
}

/// Reads a Git object blob as lossy UTF-8 text for 3-pane merge conflict stages.
pub(crate) fn read_git_object_text(worktree: &Path, spec: &str) -> Option<String> {
    let bytes = read_git_object_bytes(worktree, spec)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads bounded worktree file bytes for right-hand image diff previews.
pub(crate) fn read_worktree_file_bytes(worktree: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let full = worktree.join(rel_path);
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > MAX_DIFF_BLOB_BYTES as u64 {
        return None;
    }
    std::fs::read(&full).ok()
}

fn execute_git(
    worktree: &Path,
    args: &[&str],
    literal_pathspecs: bool,
) -> Result<GitOpResult, String> {
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    if literal_pathspecs {
        cmd.env("GIT_LITERAL_PATHSPECS", "1");
    }
    let output = cmd
        .arg("-C")
        .arg(worktree)
        .args(args)
        .output()
        .map_err(|err| format!("git {args:?} failed to start: {err}"))?;
    let stderr_redacted =
        kode_git::redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
    Ok(GitOpResult {
        success: output.status.success(),
        exit_code: output.status.code(),
        stdout: output.stdout,
        stderr_redacted,
    })
}

/// Pre-loaded binary image blobs or 3-way conflict Stage `1/2/3` texts for `DiffViewData`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffExtraPayloads {
    pub(crate) left_image_bytes: Option<Vec<u8>>,
    pub(crate) right_image_bytes: Option<Vec<u8>>,
    pub(crate) conflict_base_text: Option<String>,
    pub(crate) conflict_current_text: Option<String>,
    pub(crate) conflict_incoming_text: Option<String>,
}

/// Loads real image blobs or Git Stage `1/2/3` conflict texts via the bounded worker.
pub(crate) fn load_diff_extras(
    worktree: &Path,
    rel_path: &str,
    is_conflict: bool,
) -> DiffExtraPayloads {
    let mut extras = DiffExtraPayloads::default();
    if kode_git::is_image_path(rel_path) {
        let head_spec = format!("HEAD:{rel_path}");
        extras.left_image_bytes = read_git_object_bytes(worktree, &head_spec);
        extras.right_image_bytes = read_worktree_file_bytes(worktree, rel_path);
    }
    if is_conflict {
        extras.conflict_base_text = read_git_object_text(worktree, &format!(":1:{rel_path}"));
        extras.conflict_current_text = read_git_object_text(worktree, &format!(":2:{rel_path}"));
        extras.conflict_incoming_text = read_git_object_text(worktree, &format!(":3:{rel_path}"));
    }
    extras
}
