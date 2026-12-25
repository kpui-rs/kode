// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker boundary for Git subprocess execution and bounded blob/stage reads.
//!
//! Keeping `std::process::Command::new("git")` isolated here keeps controller files free of
//! direct subprocess calls while applying `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`,
//! secret redaction, and bounded output capture consistently. All production execution paths
//! are strictly non-blocking (`spawn_git_async` / `spawn_diff_extras_async`); synchronous
//! waiting helpers exist only under `#[cfg(test)]`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Maximum bytes materialized when reading left/right image diff blobs or merge conflict stages.
pub(crate) const MAX_DIFF_BLOB_BYTES: usize = 16 * 1024 * 1024;

/// Captured redacted output of one background Git subprocess invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitOpResult {
    pub(crate) success: bool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr_redacted: String,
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

/// Spawns a non-blocking Git command on a named worker thread and invokes `on_done` on exit.
///
/// Returns immediately after spawning the thread so the UI/controller thread never blocks on
/// subprocess execution or `recv_timeout`.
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

/// Spawns a non-blocking worker to load image diff blobs or conflict Stage `1/2/3` texts.
pub(crate) fn spawn_diff_extras_async(
    worktree: PathBuf,
    rel_path: String,
    is_conflict: bool,
    on_done: impl FnOnce(DiffExtraPayloads) + Send + 'static,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("kode-git-extras".to_owned())
        .spawn(move || {
            let extras = execute_diff_extras(&worktree, &rel_path, is_conflict);
            on_done(extras);
        })
        .map(|_| ())
        .map_err(|err| format!("failed to spawn git extras worker: {err}"))
}

/// Loads real image blobs or Git Stage `1/2/3` conflict texts synchronously (test-only helper).
#[cfg(test)]
pub(crate) fn load_diff_extras(
    worktree: &Path,
    rel_path: &str,
    is_conflict: bool,
) -> DiffExtraPayloads {
    execute_diff_extras(worktree, rel_path, is_conflict)
}

fn execute_diff_extras(worktree: &Path, rel_path: &str, is_conflict: bool) -> DiffExtraPayloads {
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

/// Reads a Git object blob (e.g. `HEAD:path`, `:1:path`, `:2:path`, `:3:path`) on a worker thread.
fn read_git_object_bytes(worktree: &Path, spec: &str) -> Option<Vec<u8>> {
    let res = execute_git(worktree, &["show", spec], false).ok()?;
    if !res.success || res.stdout.len() > MAX_DIFF_BLOB_BYTES {
        return None;
    }
    Some(res.stdout)
}

/// Reads a Git object blob as lossy UTF-8 text for 3-pane merge conflict stages.
fn read_git_object_text(worktree: &Path, spec: &str) -> Option<String> {
    let bytes = read_git_object_bytes(worktree, spec)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads bounded worktree file bytes for right-hand image diff previews.
fn read_worktree_file_bytes(worktree: &Path, rel_path: &str) -> Option<Vec<u8>> {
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // TOKEN-ALLOW: Win32 CREATE_NO_WINDOW process flag
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn spawn_git_async_returns_immediately_without_blocking() {
        let dir = std::env::temp_dir().join(format!("kode-async-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let (tx, rx) = mpsc::channel();
        let started = Instant::now();
        spawn_git_async(dir.clone(), vec!["--version".to_owned()], false, move |res| {
            let _ = tx.send(res);
        })
        .unwrap_or_else(|e| panic!("spawn failed: {e}"));
        // Spawning must return immediately without awaiting the subprocess result.
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(50),
            "spawn_git_async took too long: {elapsed:?}"
        );
        let outcome = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("worker did not finish: {e}"))
            .unwrap_or_else(|e| panic!("git --version failed: {e}"));
        assert!(outcome.success);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
