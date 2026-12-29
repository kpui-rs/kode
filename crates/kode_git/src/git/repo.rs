// @author kongweiguang

//! Worktree discovery, object-format detection, status queries, and repository revision tracking.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{HunkId, RepositoryRevision};

use super::command::{
    append_suffix, args, checked, hash_bytes, normalize_repo_path_os, output_path, run, single_line,
};
use super::error::GitError;
use super::identity::{GitObjectId, IndexFingerprint, ObjectFormat};
use super::status::{GitHeadState, GitStatusSnapshot, IgnoredEntries, parse_porcelain_v2_z};

/// Real Git command adapter bound to one worktree and its resolved Git metadata directories.
#[derive(Debug)]
pub struct GitCliRepo {
    pub(super) worktree_dir: PathBuf,
    pub(super) git_dir: PathBuf,
    pub(super) common_dir: PathBuf,
    pub(super) index_path: PathBuf,
    pub(super) object_format: ObjectFormat,
    revisions: Mutex<RevisionTracker>,
}

#[derive(Debug, Default)]
struct RevisionTracker {
    state_fingerprint: Option<GitObjectId>,
    revision: RepositoryRevision,
}

/// One coherent observation of the current commit, index, worktree status, and revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RepoObservation {
    pub(super) revision: RepositoryRevision,
    pub(super) index_fingerprint: IndexFingerprint,
    pub(super) head_oid: Option<GitObjectId>,
    pub(super) state_fingerprint: GitObjectId,
}

impl GitCliRepo {
    /// Opens the Git worktree containing `start_path`, including linked worktree layouts.
    pub fn open(start_path: impl AsRef<Path>) -> Result<Self, GitError> {
        let start_path = start_path.as_ref();
        let root_output = run(
            start_path,
            &args(&["rev-parse", "--show-toplevel"]),
            None,
            None,
            "rev-parse --show-toplevel",
        )?;
        if !root_output.status.success() {
            return Err(GitError::NotRepository);
        }
        let worktree_dir = canonicalize_or_keep(output_path(
            &root_output.stdout,
            "rev-parse --show-toplevel",
            start_path,
        )?);
        let git_dir = resolve_git_path(
            &worktree_dir,
            &["rev-parse", "--path-format=absolute", "--git-dir"],
            "rev-parse --git-dir",
        )?;
        let common_dir = resolve_git_path(
            &worktree_dir,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            "rev-parse --git-common-dir",
        )?;
        let index_path = resolve_git_path(
            &worktree_dir,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
            "rev-parse --git-path index",
        )?;
        let object_format = detect_object_format(&worktree_dir)?;
        Ok(Self {
            worktree_dir,
            git_dir,
            common_dir,
            index_path,
            object_format,
            revisions: Mutex::new(RevisionTracker::default()),
        })
    }

    /// Returns the resolved worktree root, distinct from the common Git directory.
    #[must_use]
    pub fn worktree_dir(&self) -> &Path {
        &self.worktree_dir
    }

    /// Returns the worktree-specific Git directory (`.git` or `.git/worktrees/<name>`).
    #[must_use]
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Returns the shared common Git directory across a main repo and its linked worktrees.
    #[must_use]
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    /// Returns `true` when this repository is a linked `git worktree` rather than the main tree.
    #[must_use]
    pub fn is_linked_worktree(&self) -> bool {
        self.git_dir != self.common_dir
    }

    /// Returns the absolute index path resolved by Git for this worktree.
    #[must_use]
    pub fn index_path(&self) -> &Path {
        &self.index_path
    }

    /// Returns the detected repository object format.
    #[must_use]
    pub const fn object_format(&self) -> ObjectFormat {
        self.object_format
    }

    /// Reads the repository status via `git status --porcelain=v2 -z --branch`.
    pub fn status(&self) -> Result<GitStatusSnapshot, GitError> {
        self.status_with_ignored(IgnoredEntries::Exclude)
    }

    /// Reads the repository status with explicit control over ignored entry reporting.
    pub fn status_with_ignored(
        &self,
        ignored: IgnoredEntries,
    ) -> Result<GitStatusSnapshot, GitError> {
        let mut command = args(&[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ]);
        if ignored == IgnoredEntries::Matching {
            command.push(OsString::from("--ignored=matching"));
        }
        command.push(OsString::from("--"));
        let output = checked(
            &self.worktree_dir,
            &command,
            None,
            None,
            "status --porcelain=v2",
        )?;
        let mut snapshot = parse_porcelain_v2_z(&output, self.object_format)?;
        if snapshot.branch().head() == Some(&GitHeadState::Detached) {
            self.disambiguate_detached_head(&mut snapshot)?;
        }
        Ok(snapshot)
    }

    /// Distinguishes a real branch literally named `(detached)` from an actual detached `HEAD`.
    fn disambiguate_detached_head(&self, snapshot: &mut GitStatusSnapshot) -> Result<(), GitError> {
        let symbolic = self.git(
            &args(&["symbolic-ref", "--quiet", "HEAD"]),
            None,
            None,
            "symbolic-ref HEAD",
        )?;
        if !symbolic.status.success() {
            if symbolic.status.code() == Some(1) {
                return Ok(());
            }
            return Err(super::command::command_error(
                "symbolic-ref HEAD",
                &symbolic,
            ));
        }
        let Some(ref_bytes) = symbolic.stdout.strip_suffix(b"\n") else {
            return Ok(());
        };
        let branch_bytes = ref_bytes.strip_prefix(b"refs/heads/").unwrap_or(ref_bytes);
        let branch_name = String::from_utf8_lossy(branch_bytes).into_owned();
        snapshot.set_branch_head(
            GitHeadState::Branch(branch_name),
            Some(branch_bytes.to_vec()),
        );
        Ok(())
    }

    /// Stages whole literal worktree paths via `git add --`, preserving attributes and filters.
    pub fn stage_paths<P: AsRef<Path>>(&self, paths: &[P]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut command = args(&["add", "--"]);
        for path in paths {
            command.push(normalize_repo_path_os(path.as_ref())?);
        }
        checked(&self.worktree_dir, &command, None, None, "git add")?;
        Ok(())
    }

    /// Unstages whole literal paths atomically without altering worktree bytes.
    ///
    /// Uses a single path-limited `git reset -q --` invocation so unborn `HEAD`, existing `HEAD`,
    /// and a concurrent first commit are handled identically without risking `git rm --cached -f`
    /// deleting a newly committed path.
    pub fn unstage_paths<P: AsRef<Path>>(&self, paths: &[P]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut command = args(&["reset", "-q", "--"]);
        for path in paths {
            command.push(normalize_repo_path_os(path.as_ref())?);
        }
        checked(&self.worktree_dir, &command, None, None, "git reset")?;
        Ok(())
    }

    /// Runs a read-only Git command with literal pathspecs and returns bounded raw stdout.
    pub(crate) fn run_readonly_checked(
        &self,
        arguments: &[OsString],
        command_name: &'static str,
    ) -> Result<Vec<u8>, GitError> {
        checked(&self.worktree_dir, arguments, None, None, command_name)
    }

    /// Runs a read-only Git command and returns the full output including exit code and stderr.
    pub(crate) fn run_readonly_output(
        &self,
        arguments: &[OsString],
        command_name: &'static str,
    ) -> Result<std::process::Output, GitError> {
        self.git(arguments, None, None, command_name)
    }

    /// Runs Git in this worktree while optionally selecting a temporary index file.
    pub(super) fn git(
        &self,
        arguments: &[OsString],
        index_file: Option<&Path>,
        input: Option<&[u8]>,
        command_name: &'static str,
    ) -> Result<std::process::Output, GitError> {
        run(
            &self.worktree_dir,
            arguments,
            index_file,
            input,
            command_name,
        )
    }

    /// Rejects an existing index lock without opening, truncating, or deleting it.
    pub(super) fn ensure_index_unlocked(&self) -> Result<(), GitError> {
        let lock_path = append_suffix(&self.index_path, ".lock");
        match std::fs::symlink_metadata(&lock_path) {
            Ok(_) => Err(GitError::ActiveIndexLock { path: lock_path }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(GitError::Io {
                operation: "inspect index lock",
                path: lock_path,
                message: error.to_string(),
            }),
        }
    }

    /// Resolves `HEAD`, returning `Ok(None)` only for a genuinely unborn symbolic branch.
    ///
    /// Damaged loose refs, dangling symlinks, refs pointing at missing/non-commit objects, and
    /// corrupt packed refs propagate as errors instead of being misclassified as unborn.
    pub(crate) fn head_oid(&self) -> Result<Option<GitObjectId>, GitError> {
        let output = self.git(
            &args(&["rev-parse", "--verify", "HEAD^{commit}"]),
            None,
            None,
            "rev-parse HEAD",
        )?;
        if output.status.success() {
            let value = single_line(&output.stdout, "rev-parse HEAD")?;
            return GitObjectId::parse(value, self.object_format).map(Some);
        }
        let symbolic = self.git(
            &args(&["symbolic-ref", "--quiet", "HEAD"]),
            None,
            None,
            "symbolic-ref HEAD",
        )?;
        if !symbolic.status.success() {
            return Err(super::command::command_error("rev-parse HEAD", &output));
        }
        let Some(raw_ref) = symbolic.stdout.strip_suffix(b"\n") else {
            return Err(super::command::command_error("rev-parse HEAD", &output));
        };
        if !raw_ref.starts_with(b"refs/") {
            return Err(super::command::command_error("rev-parse HEAD", &output));
        }
        let ref_rel = ref_relative_path(raw_ref)
            .ok_or_else(|| super::command::command_error("rev-parse HEAD", &output))?;
        for base in [&self.git_dir, &self.common_dir] {
            let loose = base.join(&ref_rel);
            match std::fs::symlink_metadata(&loose) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Ok(_) | Err(_) => {
                    return Err(super::command::command_error("rev-parse HEAD", &output));
                }
            }
        }
        let mut show_ref_args = args(&["show-ref", "--verify", "--quiet"]);
        show_ref_args.push(ref_rel.into_os_string());
        let ref_check = self.git(&show_ref_args, None, None, "show-ref HEAD")?;
        if ref_check.status.success() {
            // The ref exists (e.g. packed-refs or reftable) yet HEAD^{commit} failed.
            return Err(super::command::command_error("rev-parse HEAD", &output));
        }
        if ref_check.status.code() != Some(1) {
            return Err(super::command::command_error("show-ref HEAD", &ref_check));
        }
        Ok(None)
    }

    /// Hashes raw index bytes with Git while retaining missing-index state explicitly.
    pub fn index_fingerprint(&self) -> Result<IndexFingerprint, GitError> {
        let bytes = super::command::read_optional(&self.index_path)?;
        let object_id = bytes
            .as_deref()
            .map(|bytes| hash_bytes(&self.worktree_dir, bytes, self.object_format))
            .transpose()?;
        Ok(IndexFingerprint(object_id))
    }

    /// Reads raw `.git/HEAD` and its loose target ref bytes (if symbolic) for fast change detection.
    pub(super) fn head_raw_snapshot(&self) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let head_bytes = super::command::read_optional(&self.git_dir.join("HEAD")).ok()??;
        let target_bytes = if let Some(rest) = head_bytes.strip_prefix(b"ref: ") {
            let trimmed = rest.strip_suffix(b"\n").unwrap_or(rest);
            let rel = ref_relative_path(trimmed)?;
            let loose_git = super::command::read_optional(&self.git_dir.join(&rel)).ok()?;
            let loose = match loose_git {
                Some(bytes) => Some(bytes),
                None => super::command::read_optional(&self.common_dir.join(&rel)).ok()?,
            };
            // Only skip `rev-parse` when the loose ref file itself exists (never for packed refs).
            Some(loose?)
        } else {
            None
        };
        Some((head_bytes, target_bytes))
    }

    /// Captures a stable repository state and advances its monotonic in-process revision.
    pub(super) fn observe(&self, allow_existing_lock: bool) -> Result<RepoObservation, GitError> {
        if !allow_existing_lock {
            self.ensure_index_unlocked()?;
        }
        let index_bytes_before = super::command::read_optional(&self.index_path)?;
        let head_raw_before = self.head_raw_snapshot();
        let head_before = self.head_oid()?;
        let status = checked(
            &self.worktree_dir,
            &args(&[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--",
            ]),
            None,
            None,
            "status --porcelain=v2",
        )?;
        let index_bytes_after = super::command::read_optional(&self.index_path)?;
        if index_bytes_before != index_bytes_after {
            return Err(GitError::Conflict {
                hunk: HunkId::default(),
            });
        }
        let head_raw_after = self.head_raw_snapshot();
        let head_unchanged_fast =
            head_raw_before.is_some() && head_raw_before == head_raw_after;
        if !head_unchanged_fast {
            let head_after = self.head_oid()?;
            if head_before != head_after {
                return Err(GitError::Conflict {
                    hunk: HunkId::default(),
                });
            }
        }
        if !allow_existing_lock {
            self.ensure_index_unlocked()?;
        }
        let index_before = IndexFingerprint(
            index_bytes_before
                .as_deref()
                .map(|bytes| hash_bytes(&self.worktree_dir, bytes, self.object_format))
                .transpose()?,
        );
        let mut state_bytes = Vec::with_capacity(status.len().saturating_add(160));
        if let Some(head) = &head_before {
            state_bytes.extend_from_slice(head.as_str().as_bytes());
        }
        state_bytes.push(0);
        if let Some(index) = index_before.object_id() {
            state_bytes.extend_from_slice(index.as_str().as_bytes());
        }
        state_bytes.push(0);
        state_bytes.extend_from_slice(&status);
        let state_fingerprint = hash_bytes(&self.worktree_dir, &state_bytes, self.object_format)?;
        let mut tracker = self.revisions.lock().map_err(|_| GitError::Io {
            operation: "lock repository revision tracker",
            path: self.worktree_dir.clone(),
            message: "revision tracker was poisoned".to_owned(),
        })?;
        match &tracker.state_fingerprint {
            None => tracker.state_fingerprint = Some(state_fingerprint.clone()),
            Some(previous) if previous != &state_fingerprint => {
                tracker.revision = tracker.revision.next().ok_or(GitError::RevisionExhausted)?;
                tracker.state_fingerprint = Some(state_fingerprint.clone());
            }
            Some(_) => {}
        }
        Ok(RepoObservation {
            revision: tracker.revision,
            index_fingerprint: index_before,
            head_oid: head_before,
            state_fingerprint,
        })
    }
}

/// Resolves and canonicalizes a Git-reported absolute path (supporting linked worktrees).
fn resolve_git_path(
    worktree_dir: &Path,
    rev_parse_args: &[&str],
    command_name: &'static str,
) -> Result<PathBuf, GitError> {
    let output = checked(
        worktree_dir,
        &args(rev_parse_args),
        None,
        None,
        command_name,
    )?;
    Ok(canonicalize_or_keep(output_path(
        &output,
        command_name,
        worktree_dir,
    )?))
}

/// Queries the repository's configured object hash format (`sha1` or `sha256`).
fn detect_object_format(worktree_dir: &Path) -> Result<ObjectFormat, GitError> {
    let format_output = checked(
        worktree_dir,
        &args(&["rev-parse", "--show-object-format"]),
        None,
        None,
        "rev-parse --show-object-format",
    )?;
    let format_name = single_line(&format_output, "rev-parse --show-object-format")?;
    match format_name.as_str() {
        "sha1" => Ok(ObjectFormat::Sha1),
        "sha256" => Ok(ObjectFormat::Sha256),
        _ => Err(GitError::UnsupportedObjectFormat {
            format: format_name,
        }),
    }
}

/// Canonicalizes an existing path while retaining its native platform representation.
///
/// Any Windows `\\?\` verbatim stripping is deferred to the Git subprocess boundary.
pub(super) fn canonicalize_or_keep(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Converts a Git `refs/...` byte slice into a safe relative filesystem path.
fn ref_relative_path(raw_ref: &[u8]) -> Option<PathBuf> {
    use std::path::Component;

    #[cfg(unix)]
    let path = {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(raw_ref))
    };
    #[cfg(not(unix))]
    let path = PathBuf::from(std::str::from_utf8(raw_ref).ok()?);
    if path.is_absolute()
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}
