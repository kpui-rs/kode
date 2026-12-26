// @author kongweiguang

//! Git subprocess execution with literal pathspecs, concurrent pipe draining, and bounded output.

mod paths;
mod timeout;

pub use timeout::{
    GIT_COMMIT_TIMEOUT, GIT_OPERATION_TIMEOUT, GIT_SHOW_TIMEOUT, GIT_STATUS_TIMEOUT,
    timeout_for_command,
};

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Output, Stdio};

use super::error::GitError;
use super::identity::{GitObjectId, ObjectFormat};

pub(super) use paths::{
    append_suffix, clear_inherited_git_env, git_compatible_path, normalize_repo_path,
    normalize_repo_path_os, output_path, read_optional,
};

/// Default safety ceiling for captured subprocess stdout (`64 MiB`).
pub(super) const DEFAULT_MAX_STDOUT_BYTES: usize = 64 * 1024 * 1024;
/// Default safety ceiling for captured subprocess stderr (`4 MiB`).
pub(super) const DEFAULT_MAX_STDERR_BYTES: usize = 4 * 1024 * 1024;
/// Chunk size used while concurrently draining child stdout and stderr pipes.
const PIPE_CHUNK_BYTES: usize = 16 * 1024;

/// Per-stream capture limits enforced while draining child stdout and stderr pipes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OutputLimits {
    pub(super) stdout: usize,
    pub(super) stderr: usize,
}

impl OutputLimits {
    /// Returns the default generous limits for machine-readable Git commands.
    pub(super) const fn default_git() -> Self {
        Self {
            stdout: DEFAULT_MAX_STDOUT_BYTES,
            stderr: DEFAULT_MAX_STDERR_BYTES,
        }
    }
}

/// Runs Git with repository-local discovery, literal pathspecs, and concurrent pipe draining.
pub(crate) fn run(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    command_name: &'static str,
) -> Result<Output, GitError> {
    run_bounded(
        directory,
        arguments,
        index_file,
        input,
        OutputLimits::default_git(),
        command_name,
    )
}

/// Runs Git with explicit per-stream output bounds while draining pipes concurrently.
pub(super) fn run_bounded(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    limits: OutputLimits,
    command_name: &'static str,
) -> Result<Output, GitError> {
    run_bounded_with_hooks(
        directory,
        arguments,
        index_file,
        input,
        limits,
        command_name,
        false,
    )
}

/// Runs Git with an explicit repository-hook opt-in while preserving bounded pipe handling.
fn run_bounded_with_hooks(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    limits: OutputLimits,
    command_name: &'static str,
    allow_repository_hooks: bool,
) -> Result<Output, GitError> {
    let cli_dir = git_compatible_path(directory)?;
    let op_kind = super::isolation::classify_git_operation(arguments);
    let scope = super::isolation::GitCommandScope::from_directory(directory);
    let mut command = super::isolation::GitCommandIsolation::build_command(
        op_kind,
        &scope,
        allow_repository_hooks,
        arguments,
    )?;
    command.current_dir(cli_dir);
    if let Some(index_file) = index_file {
        command.env("GIT_INDEX_FILE", git_compatible_path(index_file)?);
    }
    run_process_bounded(&mut command, directory, input, limits, command_name)
}

/// Executes a configured command while concurrently feeding stdin and draining stdout/stderr.
pub(super) fn run_process_bounded(
    command: &mut Command,
    directory: &Path,
    input: Option<&[u8]>,
    limits: OutputLimits,
    command_name: &'static str,
) -> Result<Output, GitError> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| GitError::GitUnavailable {
        message: error.to_string(),
    })?;
    drain_child_process(&mut child, directory, input, limits, command_name)
}

/// Runs concurrent named threads to feed stdin and drain stdout/stderr before waiting for exit.
fn drain_child_process(
    child: &mut Child,
    directory: &Path,
    input: Option<&[u8]>,
    limits: OutputLimits,
    command_name: &'static str,
) -> Result<Output, GitError> {
    let Some(stdout) = child.stdout.take() else {
        return Err(abort_child_missing_pipe(child, command_name));
    };
    let Some(stderr) = child.stderr.take() else {
        return Err(abort_child_missing_pipe(child, command_name));
    };
    let stdin = match input {
        Some(_) => Some(
            child
                .stdin
                .take()
                .ok_or_else(|| abort_child_missing_pipe(child, command_name))?,
        ),
        None => None,
    };

    let (stdin_res, stdout_res, stderr_res) = std::thread::scope(|scope| {
        let stdout_handle = std::thread::Builder::new()
            .name("kode-git-stdout".to_owned())
            .spawn_scoped(scope, move || read_pipe_bounded(stdout, limits.stdout));
        let stderr_handle = std::thread::Builder::new()
            .name("kode-git-stderr".to_owned())
            .spawn_scoped(scope, move || read_pipe_bounded(stderr, limits.stderr));
        let stdin_handle = match (stdin, input) {
            (Some(stdin), Some(bytes)) => Some(
                std::thread::Builder::new()
                    .name("kode-git-stdin".to_owned())
                    .spawn_scoped(scope, move || write_child_stdin(stdin, bytes)),
            ),
            _ => None,
        };

        let stdin_res = match stdin_handle {
            Some(Ok(handle)) => handle
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("Git stdin worker thread panicked"))),
            Some(Err(error)) => Err(error),
            None => Ok(()),
        };
        let stdout_res = match stdout_handle {
            Ok(handle) => handle.join().unwrap_or_else(|_| {
                Err(std::io::Error::other("Git stdout worker thread panicked"))
            }),
            Err(error) => Err(error),
        };
        let stderr_res = match stderr_handle {
            Ok(handle) => handle.join().unwrap_or_else(|_| {
                Err(std::io::Error::other("Git stderr worker thread panicked"))
            }),
            Err(error) => Err(error),
        };
        (stdin_res, stdout_res, stderr_res)
    });

    let status = timeout::wait_with_timeout(
        child,
        directory,
        timeout_for_command(command_name),
        command_name,
    )?;
    finalize_child_output(
        status,
        stdin_res,
        stdout_res,
        stderr_res,
        directory,
        limits,
        command_name,
    )
}

/// Validates pipe results, enforces byte limits, and preserves exit status and bounded stderr.
fn finalize_child_output(
    status: std::process::ExitStatus,
    stdin_res: std::io::Result<()>,
    stdout_res: std::io::Result<(Vec<u8>, bool)>,
    stderr_res: std::io::Result<(Vec<u8>, bool)>,
    directory: &Path,
    limits: OutputLimits,
    command_name: &'static str,
) -> Result<Output, GitError> {
    let (stdout_bytes, stdout_overflow) = stdout_res.map_err(|error| GitError::Io {
        operation: "read Git stdout",
        path: directory.to_path_buf(),
        message: error.to_string(),
    })?;
    let (stderr_bytes, stderr_overflow) = stderr_res.map_err(|error| GitError::Io {
        operation: "read Git stderr",
        path: directory.to_path_buf(),
        message: error.to_string(),
    })?;
    if stdout_overflow {
        return Err(GitError::OutputTooLarge {
            command: command_name,
            stream: "stdout",
            limit: limits.stdout as u64,
            status: status.code(),
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        });
    }
    if stderr_overflow {
        return Err(GitError::OutputTooLarge {
            command: command_name,
            stream: "stderr",
            limit: limits.stderr as u64,
            status: status.code(),
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        });
    }
    if let Err(error) = stdin_res {
        if !status.success() {
            let output = Output {
                status,
                stdout: stdout_bytes,
                stderr: stderr_bytes,
            };
            return Err(command_error(command_name, &output));
        }
        return Err(GitError::Io {
            operation: "write Git stdin",
            path: directory.to_path_buf(),
            message: error.to_string(),
        });
    }
    Ok(Output {
        status,
        stdout: stdout_bytes,
        stderr: stderr_bytes,
    })
}

/// Kills and reaps a spawned child if expected piped stdio handles are unavailable.
fn abort_child_missing_pipe(child: &mut Child, command_name: &'static str) -> GitError {
    let _ = child.kill();
    let _ = child.wait();
    GitError::InvalidGitOutput {
        command: command_name,
    }
}

/// Writes stdin bytes and treats `BrokenPipe` as normal early child exit so stderr is preserved.
fn write_child_stdin(mut stdin: ChildStdin, input: &[u8]) -> std::io::Result<()> {
    let result = stdin.write_all(input);
    drop(stdin);
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error),
    }
}

/// Reads a pipe to EOF while capping retained bytes and draining overflow to prevent deadlocks.
fn read_pipe_bounded(mut pipe: impl Read, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut captured = Vec::new();
    let mut buffer = [0_u8; PIPE_CHUNK_BYTES];
    let mut overflow = false;
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok((captured, overflow)),
            Ok(count) => {
                if !overflow {
                    let remaining = limit.saturating_sub(captured.len());
                    if count <= remaining {
                        captured.extend_from_slice(&buffer[..count]);
                    } else {
                        captured.extend_from_slice(&buffer[..remaining]);
                        overflow = true;
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Runs a Git command and converts a nonzero exit into a structured error.
pub(crate) fn checked(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    command_name: &'static str,
) -> Result<Vec<u8>, GitError> {
    checked_bounded(
        directory,
        arguments,
        index_file,
        input,
        OutputLimits::default_git(),
        command_name,
    )
}

/// Runs a Git command with an explicit repository-hook policy and rejects nonzero status.
pub(crate) fn checked_with_hooks(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    command_name: &'static str,
    allow_repository_hooks: bool,
) -> Result<Vec<u8>, GitError> {
    let output = run_bounded_with_hooks(
        directory,
        arguments,
        index_file,
        input,
        OutputLimits::default_git(),
        command_name,
        allow_repository_hooks,
    )?;
    if !output.status.success() {
        return Err(command_error(command_name, &output));
    }
    Ok(output.stdout)
}

/// Runs a Git command with explicit output bounds and converts nonzero exit to `CommandFailed`.
pub(super) fn checked_bounded(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    limits: OutputLimits,
    command_name: &'static str,
) -> Result<Vec<u8>, GitError> {
    let output = run_bounded(
        directory,
        arguments,
        index_file,
        input,
        limits,
        command_name,
    )?;
    if !output.status.success() {
        return Err(command_error(command_name, &output));
    }
    Ok(output.stdout)
}

/// Converts failed Git process output into a structured error without parsing human text.
pub(crate) fn command_error(command: &'static str, output: &Output) -> GitError {
    GitError::CommandFailed {
        command,
        status: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Builds a checked command argument vector from static strings.
pub(crate) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

/// Parses a single Git line while removing exactly its protocol newline, not path whitespace.
pub(crate) fn single_line(output: &[u8], command_name: &'static str) -> Result<String, GitError> {
    let Some(value) = output.strip_suffix(b"\n") else {
        return Err(GitError::InvalidGitOutput {
            command: command_name,
        });
    };
    String::from_utf8(value.to_vec()).map_err(|_| GitError::InvalidGitOutput {
        command: command_name,
    })
}

/// Hashes arbitrary bytes using Git's active object format without interpreting their contents.
pub(super) fn hash_bytes(
    directory: &Path,
    bytes: &[u8],
    format: ObjectFormat,
) -> Result<GitObjectId, GitError> {
    let output = checked(
        directory,
        &args(&["hash-object", "--stdin", "--no-filters"]),
        None,
        Some(bytes),
        "hash-object",
    )?;
    GitObjectId::parse(single_line(&output, "hash-object")?, format)
}
