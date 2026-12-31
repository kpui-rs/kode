// @author kongweiguang
#![deny(unsafe_code)]

//! Central Git subprocess builder and operation-specific repository configuration gates.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::repo::GitCliRepo;
use crate::config_audit::{GitRepoSafety, audit_git_config_dirs};
use crate::git::error::GitError;

static EMPTY_HOOKS_DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Risk surface used to select configuration gates and subprocess arguments.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitOpKind {
    /// Reads repository data without changing refs, the index, or the worktree.
    ReadOnly,
    /// Changes local Git metadata without checking files out or invoking filters.
    LocalWrite,
    /// May check out files, invoke filters, or mutate worktree contents.
    WorktreeMutating,
    /// Contacts a remote repository or credential provider.
    Remote,
}

/// Why a repository configuration policy rejected an operation.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitConfigBlockReason {
    /// The repository configuration could not be parsed or completely traversed.
    UnreadableAudit,
    /// A repository-local SSH command or credential helper was found.
    RepositoryRemoteConfiguration,
    /// A repository-local filter was found before a worktree mutation.
    RepositoryFilterConfiguration,
}

impl std::fmt::Display for GitConfigBlockReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnreadableAudit => {
                formatter.write_str("repository configuration could not be audited")
            }
            Self::RepositoryRemoteConfiguration => {
                formatter.write_str("repository SSH command or credential helper is configured")
            }
            Self::RepositoryFilterConfiguration => formatter.write_str(
                "repository filter configuration could execute during a worktree mutation",
            ),
        }
    }
}

/// A repository identity accepted by the centralized Git command builder.
///
/// The trait is sealed so callers cannot supply paths that bypass repository configuration audit.
pub trait GitCommandRepository: sealed::Sealed {
    /// Returns the working directory for the subprocess.
    fn command_worktree_dir(&self) -> &Path;
    /// Returns the worktree-specific Git metadata directory when resolved.
    fn command_git_dir(&self) -> Option<&Path>;
    /// Returns the shared Git metadata directory when resolved.
    fn command_common_dir(&self) -> Option<&Path>;
}

mod sealed {
    pub trait Sealed {}
}

impl sealed::Sealed for GitCliRepo {}

impl GitCommandRepository for GitCliRepo {
    fn command_worktree_dir(&self) -> &Path {
        self.worktree_dir()
    }

    fn command_git_dir(&self) -> Option<&Path> {
        Some(self.git_dir())
    }

    fn command_common_dir(&self) -> Option<&Path> {
        Some(self.common_dir())
    }
}

/// A discovery-time context used before the complete `GitCliRepo` has been constructed.
pub(crate) struct GitCommandScope {
    worktree_dir: PathBuf,
    git_dir: Option<PathBuf>,
    common_dir: Option<PathBuf>,
}

impl GitCommandScope {
    /// Resolves configuration paths from the directory without spawning Git.
    pub(crate) fn from_directory(directory: &Path) -> Self {
        let resolved = crate::resolve_git_dirs_in_ancestors(directory).ok();
        Self {
            worktree_dir: directory.to_path_buf(),
            git_dir: resolved.as_ref().map(|dirs| dirs.git_dir.clone()),
            common_dir: resolved.map(|dirs| dirs.common_dir),
        }
    }
}

impl sealed::Sealed for GitCommandScope {}

impl GitCommandRepository for GitCommandScope {
    fn command_worktree_dir(&self) -> &Path {
        &self.worktree_dir
    }

    fn command_git_dir(&self) -> Option<&Path> {
        self.git_dir.as_deref()
    }

    fn command_common_dir(&self) -> Option<&Path> {
        self.common_dir.as_deref()
    }
}

/// Central factory for all production Git subprocesses.
#[derive(Clone, Copy, Debug, Default)]
pub struct GitCommandIsolation;

impl GitCommandIsolation {
    /// Builds a command for a resolved repository and applies the requested hook policy.
    pub fn build_command<R, I, S>(
        op_kind: GitOpKind,
        repo: &R,
        allow_repository_hooks: bool,
        arguments: I,
    ) -> Result<Command, GitError>
    where
        R: GitCommandRepository + ?Sized,
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        build_command_from_paths(
            op_kind,
            repo.command_worktree_dir(),
            repo.command_git_dir(),
            repo.command_common_dir(),
            allow_repository_hooks,
            arguments,
        )
    }
}

fn build_command_from_paths<I, S>(
    op_kind: GitOpKind,
    worktree_dir: &Path,
    git_dir: Option<&Path>,
    common_dir: Option<&Path>,
    allow_repository_hooks: bool,
    arguments: I,
) -> Result<Command, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let safety = match (common_dir, git_dir) {
        (Some(common), Some(worktree)) => audit_git_config_dirs(common, worktree),
        _ => GitRepoSafety::Unreadable,
    };
    enforce_operation_gate(op_kind, &safety)?;

    let mut command = Command::new("git");
    hide_console_window(&mut command);
    command.current_dir(worktree_dir);
    super::command::clear_inherited_git_env(&mut command);
    command
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-c")
        .arg("core.fsmonitor=false");

    let hooks_allowed =
        allow_repository_hooks && matches!(op_kind, GitOpKind::LocalWrite | GitOpKind::Remote);
    if !hooks_allowed {
        let hooks_dir = empty_hooks_dir()?;
        let mut setting = OsString::from("core.hooksPath=");
        setting.push(hooks_dir.as_os_str());
        command.arg("-c").arg(setting);
    }
    if op_kind == GitOpKind::ReadOnly {
        command
            .arg("-c")
            .arg("diff.external=")
            .arg("-c")
            .arg("core.pager=cat");
    }

    let mut args: Vec<OsString> = arguments
        .into_iter()
        .map(|argument| argument.as_ref().to_os_string())
        .collect();
    if op_kind == GitOpKind::ReadOnly {
        add_readonly_diff_options(&mut args);
    }
    command.args(args);
    Ok(command)
}

fn enforce_operation_gate(op_kind: GitOpKind, safety: &GitRepoSafety) -> Result<(), GitError> {
    let (reason, findings) = match (op_kind, safety) {
        (GitOpKind::Remote | GitOpKind::WorktreeMutating, GitRepoSafety::Unreadable) => {
            (Some(GitConfigBlockReason::UnreadableAudit), Vec::new())
        }
        (GitOpKind::Remote, GitRepoSafety::Restricted(audit))
            if audit.blocks_remote_operations() =>
        {
            (
                Some(GitConfigBlockReason::RepositoryRemoteConfiguration),
                audit.findings().to_vec(),
            )
        }
        (GitOpKind::WorktreeMutating, GitRepoSafety::Restricted(audit))
            if audit.blocks_worktree_mutations() =>
        {
            (
                Some(GitConfigBlockReason::RepositoryFilterConfiguration),
                audit.findings().to_vec(),
            )
        }
        _ => (None, Vec::new()),
    };
    if let Some(reason) = reason {
        return Err(GitError::RepositoryConfigBlocked {
            op_kind,
            reason,
            findings,
        });
    }
    Ok(())
}

fn add_readonly_diff_options(arguments: &mut Vec<OsString>) {
    let Some(index) = subcommand_index(arguments) else {
        return;
    };
    let command = arguments[index].to_str().unwrap_or("");
    let nested_stash_show =
        command == "stash" && arguments.get(index + 1).and_then(|arg| arg.to_str()) == Some("show");
    let option_index = if nested_stash_show {
        index + 2
    } else {
        index + 1
    };
    let diff_command = matches!(command, "diff" | "log" | "show") || nested_stash_show;
    if diff_command {
        arguments.insert(option_index, OsString::from("--no-textconv"));
        arguments.insert(option_index, OsString::from("--no-ext-diff"));
    } else if command == "blame" {
        arguments.insert(option_index, OsString::from("--no-textconv"));
    }
}

fn subcommand_index(arguments: &[OsString]) -> Option<usize> {
    let mut index = 0;
    while index < arguments.len() {
        let current = arguments[index].to_str()?;
        if matches!(current, "-c" | "-C" | "--git-dir" | "--work-tree") {
            index = index.checked_add(2)?;
            continue;
        }
        if current.starts_with('-') {
            index += 1;
            continue;
        }
        return Some(index);
    }
    None
}

fn empty_hooks_dir() -> Result<PathBuf, GitError> {
    EMPTY_HOOKS_DIR
        .get_or_init(create_empty_hooks_dir)
        .clone()
        .map_err(|message| GitError::Io {
            operation: "create controlled empty Git hooks directory",
            path: std::env::temp_dir(),
            message,
        })
}

fn create_empty_hooks_dir() -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);
    let temp = std::env::temp_dir();
    for _ in 0..128 {
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let candidate = temp.join(format!(
            "kode-git-empty-hooks-{}-{sequence}",
            std::process::id()
        ));
        match fs::create_dir(&candidate) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Err(error) =
                        fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700))
                    {
                        let _ = fs::remove_dir(&candidate);
                        return Err(error.to_string());
                    }
                }
                let is_empty = fs::read_dir(&candidate)
                    .map_err(|error| error.to_string())?
                    .next()
                    .is_none();
                if !is_empty {
                    let _ = fs::remove_dir(&candidate);
                    return Err("new hooks directory was unexpectedly populated".to_owned());
                }
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("could not allocate a unique hooks directory".to_owned())
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hide_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

pub(crate) fn classify_git_operation(arguments: &[OsString]) -> GitOpKind {
    let Some(index) = subcommand_index(arguments) else {
        return GitOpKind::WorktreeMutating;
    };
    let Some(command) = arguments[index].to_str() else {
        return GitOpKind::WorktreeMutating;
    };
    let second = arguments
        .get(index + 1)
        .and_then(|arg| arg.to_str())
        .unwrap_or("");
    match command {
        "fetch" | "pull" | "push" | "ls-remote" | "clone" => GitOpKind::Remote,
        "submodule" => GitOpKind::WorktreeMutating,
        "checkout" | "switch" | "restore" | "add" | "rm" | "mv" | "clean" | "merge"
        | "cherry-pick" | "revert" | "rebase" | "am" => GitOpKind::WorktreeMutating,
        "worktree" if second == "list" => GitOpKind::ReadOnly,
        "worktree" => GitOpKind::WorktreeMutating,
        "stash" if matches!(second, "apply" | "pop" | "push" | "branch") => {
            GitOpKind::WorktreeMutating
        }
        "stash" if matches!(second, "drop" | "clear") => GitOpKind::LocalWrite,
        "apply" if arguments.iter().any(|arg| arg == "--cached") => GitOpKind::LocalWrite,
        "apply" => GitOpKind::WorktreeMutating,
        "reset"
            if arguments
                .iter()
                .any(|arg| matches!(arg.to_str(), Some("--hard" | "--merge" | "--keep"))) =>
        {
            GitOpKind::WorktreeMutating
        }
        "remote" if matches!(second, "add" | "remove" | "rename" | "set-url" | "set-head") => {
            GitOpKind::LocalWrite
        }
        "remote" if second == "update" => GitOpKind::Remote,
        "reset" | "commit" | "tag" | "branch" | "update-ref" | "config" => GitOpKind::LocalWrite,
        "status" | "diff" | "log" | "blame" | "show" | "rev-parse" | "symbolic-ref"
        | "for-each-ref" | "ls-files" | "cat-file" | "merge-base" | "diff-tree" | "remote"
        | "stash" => GitOpKind::ReadOnly,
        _ => GitOpKind::WorktreeMutating,
    }
}

/// Execution flags controlling prompt suppression, pathspecs, and error formatting.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GitRunOptions {
    pub(crate) disable_prompt: bool,
    pub(crate) remove_literal_pathspecs: bool,
    pub(crate) spawn_as_unavailable: bool,
    pub(crate) trim_stderr: bool,
}

/// Executes an isolated Git command and returns UTF-8 stdout, redacting stderr on failure.
pub(crate) fn run_isolated_git(
    repo: &GitCliRepo,
    args: &[&str],
    label: &'static str,
    opts: GitRunOptions,
) -> Result<String, GitError> {
    let arguments: Vec<OsString> = args.iter().copied().map(OsString::from).collect();
    let op_kind = classify_git_operation(&arguments);
    let mut cmd = GitCommandIsolation::build_command(op_kind, repo, false, &arguments)?;
    if opts.disable_prompt {
        cmd.env("GIT_TERMINAL_PROMPT", "0");
    }
    if opts.remove_literal_pathspecs {
        // Git's internal `stash push -u` cleanup relies on non-literal pathspecs, so
        // keeping GIT_LITERAL_PATHSPECS=1 silently leaves untracked files behind.
        cmd.env_remove("GIT_LITERAL_PATHSPECS");
    }
    let output = cmd.output().map_err(|err| {
        if opts.spawn_as_unavailable {
            GitError::GitUnavailable {
                message: err.to_string(),
            }
        } else {
            GitError::CommandFailed {
                command: label,
                status: None,
                stderr: crate::redact_sensitive_text(&err.to_string()),
            }
        }
    })?;
    if !output.status.success() {
        let raw = String::from_utf8_lossy(&output.stderr);
        let stderr = if opts.trim_stderr { raw.trim() } else { raw.as_ref() };
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: crate::redact_sensitive_text(stderr),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{GitOpKind, add_readonly_diff_options, classify_git_operation};
    use std::ffi::OsString;

    #[test]
    fn classifies_remote_and_filter_sensitive_operations() {
        assert_eq!(
            classify_git_operation(&[OsString::from("push")]),
            GitOpKind::Remote
        );
        assert_eq!(
            classify_git_operation(&[OsString::from("checkout")]),
            GitOpKind::WorktreeMutating
        );
        assert_eq!(
            classify_git_operation(&[OsString::from("status")]),
            GitOpKind::ReadOnly
        );
    }

    #[test]
    fn adds_diff_suppression_after_supported_readonly_commands() {
        let mut args = ["diff", "--cached"].map(OsString::from).to_vec();
        add_readonly_diff_options(&mut args);
        assert_eq!(args[0], "diff");
        assert_eq!(args[1], "--no-ext-diff");
        assert_eq!(args[2], "--no-textconv");
        assert_eq!(args[3], "--cached");
    }
}
