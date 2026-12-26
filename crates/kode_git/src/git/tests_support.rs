// @author kongweiguang

//! Disposable real Git repositories and byte-oriented index assertions for KH-09 tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct TempRepository {
    pub(crate) root: PathBuf,
}

impl TempRepository {
    /// Creates a real isolated Git repository with deterministic local identity and EOL settings.
    pub(crate) fn new() -> Self {
        let id = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "kode-git-kh09-{}-{id}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create temporary repository: {error}"));
        let repository = Self { root };
        repository.git_checked(&["init", "--quiet"]);
        repository.git_checked(&["config", "user.name", "KH-09 Test"]);
        repository.git_checked(&["config", "user.email", "kh09@example.invalid"]);
        repository.git_checked(&["config", "core.autocrlf", "false"]);
        repository.git_checked(&["config", "core.filemode", "true"]);
        repository
    }

    /// Runs one Git command directly through `std::process::Command`.
    pub(crate) fn git(&self, arguments: &[&str]) -> Output {
        Command::new("git")
            .current_dir(&self.root)
            .args(arguments)
            .output()
            .unwrap_or_else(|error| panic!("run git {:?}: {error}", arguments))
    }

    /// Runs a Git command whose final argument requires platform-preserving path encoding.
    pub(super) fn git_os(&self, arguments: &[OsString]) -> Output {
        Command::new("git")
            .current_dir(&self.root)
            .args(arguments)
            .output()
            .unwrap_or_else(|error| panic!("run git command: {error}"))
    }

    /// Requires a Git command to succeed and includes its captured diagnostic on failure.
    pub(crate) fn git_checked(&self, arguments: &[&str]) -> Vec<u8> {
        let output = self.git(arguments);
        if !output.status.success() {
            panic!(
                "git {:?} failed: {}",
                arguments,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        output.stdout
    }

    /// Writes exact worktree bytes without newline conversion.
    pub(crate) fn write(&self, path: &str, bytes: &[u8]) {
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("create test directory: {error}"));
        }
        std::fs::write(&target, bytes)
            .unwrap_or_else(|error| panic!("write test file {}: {error}", target.display()));
    }

    /// Returns exact staged blob bytes by resolving the path with NUL-delimited `ls-files` data.
    pub(super) fn staged_bytes(&self, path: &str) -> Option<Vec<u8>> {
        let output = self.git_os(&[
            "ls-files".into(),
            "--stage".into(),
            "-z".into(),
            "--".into(),
            path.into(),
        ]);
        if !output.status.success() {
            panic!(
                "git ls-files failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let record = output.stdout.strip_suffix(&[0])?;
        let tab = record.iter().position(|byte| *byte == b'\t')?;
        let metadata = std::str::from_utf8(&record[..tab]).ok()?;
        let mut fields = metadata.split(' ');
        let _mode = fields.next()?;
        let object_id = fields.next()?;
        let cat = self.git(&["cat-file", "blob", object_id]);
        if !cat.status.success() {
            panic!(
                "git cat-file failed: {}",
                String::from_utf8_lossy(&cat.stderr)
            );
        }
        Some(cat.stdout)
    }

    /// Returns the target's octal mode from Git's stage output.
    pub(super) fn staged_mode(&self, path: &str) -> Option<u32> {
        let output = self.git_os(&[
            "ls-files".into(),
            "--stage".into(),
            "-z".into(),
            "--".into(),
            path.into(),
        ]);
        if !output.status.success() {
            panic!(
                "git ls-files failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let record = output.stdout.strip_suffix(&[0])?;
        let tab = record.iter().position(|byte| *byte == b'\t')?;
        let metadata = std::str::from_utf8(&record[..tab]).ok()?;
        u32::from_str_radix(metadata.split(' ').next()?, 8).ok()
    }

    /// Returns whether Git currently has a stage-zero entry for the exact literal path.
    pub(super) fn is_staged(&self, path: &str) -> bool {
        let output = self.git(&["ls-files", "--error-unmatch", "--", path]);
        output.status.success()
    }
}

impl Drop for TempRepository {
    /// Removes the temporary repository even when a test assertion fails.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Creates one initial commit after staging every file in the isolated repository.
pub(crate) fn commit_all(repository: &TempRepository) {
    repository.git_checked(&["add", "-A", "--"]);
    repository.git_checked(&["commit", "--quiet", "-m", "initial"]);
}

/// Converts a relative test path to a path suitable for a Git worktree command.
pub(super) fn absolute(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Returns a test `Result` value or panics with the full structured failure.
pub(crate) fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("unexpected failure: {error:?}"))
}
