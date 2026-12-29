// @author kongweiguang
#![deny(unsafe_code)]

//! Cancellable async one-click installer runner for language servers and formatters.
//!
//! Spawns canonical argument vectors directly (never through a shell), streams bounded
//! stdout/stderr output lines over a channel, and terminates the child process tree cleanly
//! on cancellation so UI threads never block or leak background processes.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::discovery::resolve_executable;

/// Maximum log lines retained per installation session to bound memory growth.
pub const MAX_INSTALL_LOG_LINES: usize = 200;
/// Maximum bytes kept for a single streamed log line.
const MAX_LINE_BYTES: usize = 4 * 1024;
/// Default ceiling for a single package-manager installation run.
pub const DEFAULT_INSTALL_TIMEOUT: Duration = Duration::from_secs(300);

/// Shell-free installation request issued by Settings -> Language Servers or Formatting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallRequest {
    /// Logical target identifier (server name or formatter ID).
    pub target: String,
    /// Primary language ID associated with the target.
    pub language_id: String,
    /// Direct executable and argument vector (never shell-interpolated).
    pub argv: Vec<String>,
    /// Upper time bound before the process tree is cancelled.
    pub timeout: Duration,
}

impl InstallRequest {
    /// Builds a validated installation request with the default timeout.
    #[must_use]
    pub fn new(
        target: impl Into<String>,
        language_id: impl Into<String>,
        argv: Vec<String>,
    ) -> Self {
        Self {
            target: target.into(),
            language_id: language_id.into(),
            argv,
            timeout: DEFAULT_INSTALL_TIMEOUT,
        }
    }

    /// Overrides the maximum duration allowed for this installation.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Rejects empty commands and embedded NUL bytes before spawning.
    pub fn validate(&self) -> Result<(), String> {
        let Some(program) = self.argv.first() else {
            return Err(format!("no installer command configured for {}", self.target));
        };
        if program.trim().is_empty() {
            return Err(format!("empty installer program for {}", self.target));
        }
        if self.argv.iter().any(|part| part.contains('\0')) {
            return Err(format!(
                "installer arguments for {} contain NUL byte",
                self.target
            ));
        }
        Ok(())
    }
}

/// Incremental status and output events streamed from the installer worker thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallEvent {
    /// Process launched successfully.
    Started { target: String, command: String },
    /// One bounded line read from stdout or stderr.
    Output { target: String, line: String },
    /// Process exited normally or failed to launch.
    Finished {
        target: String,
        success: bool,
        exit_code: Option<i32>,
        error: Option<String>,
    },
    /// Installation was cancelled by the caller or exceeded its timeout.
    Cancelled { target: String },
}

/// Handle owning cancellation and non-blocking event polling for one running installation.
#[derive(Debug)]
pub struct InstallHandle {
    target: String,
    cancel: Arc<AtomicBool>,
    receiver: Receiver<InstallEvent>,
    finished: bool,
    log: VecDeque<String>,
}

impl InstallHandle {
    /// Returns the logical server or formatter name being installed.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Returns whether the background installation has emitted a terminal event.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Returns the bounded ring of recent output lines.
    #[must_use]
    pub fn log_lines(&self) -> &VecDeque<String> {
        &self.log
    }

    /// Signals the worker thread to terminate the installer process tree cleanly.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Drains all currently available events without blocking the UI thread.
    pub fn poll(&mut self) -> Vec<InstallEvent> {
        let mut events = Vec::new();
        loop {
            match self.receiver.try_recv() {
                Ok(event) => {
                    match &event {
                        InstallEvent::Output { line, .. } => {
                            if self.log.len() >= MAX_INSTALL_LOG_LINES {
                                self.log.pop_front();
                            }
                            self.log.push_back(line.clone());
                        }
                        InstallEvent::Finished { .. } | InstallEvent::Cancelled { .. } => {
                            self.finished = true;
                        }
                        InstallEvent::Started { .. } => {}
                    }
                    events.push(event);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.finished {
                        self.finished = true;
                        events.push(InstallEvent::Finished {
                            target: self.target.clone(),
                            success: false,
                            exit_code: None,
                            error: Some("installer worker disconnected".to_owned()),
                        });
                    }
                    break;
                }
            }
        }
        events
    }
}

impl Drop for InstallHandle {
    /// Cancels any still-running installation so dropping the handle never orphans processes.
    fn drop(&mut self) {
        if !self.finished {
            self.cancel.store(true, Ordering::Release);
        }
    }
}

/// Starts one non-blocking background installation process and returns its polling handle.
pub fn start_install(request: InstallRequest) -> Result<InstallHandle, String> {
    request.validate()?;
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let target = request.target.clone();
    thread::Builder::new()
        .name("kode-lsp-install".to_owned())
        .spawn(move || run_install_worker(request, worker_cancel, sender))
        .map_err(|err| format!("failed to spawn installer thread: {err}"))?;
    Ok(InstallHandle {
        target,
        cancel,
        receiver,
        finished: false,
        log: VecDeque::new(),
    })
}

/// Selects the best available Python tool installer (`uv`, `pipx`, or `pip`) on `PATH`.
#[must_use]
pub fn resolve_python_installer(
    package: &str,
    path_var: Option<&OsStr>,
    pathext_var: Option<&OsStr>,
) -> Vec<String> {
    if resolve_executable("uv", path_var, pathext_var).is_some() {
        return vec!["uv".to_owned(), "tool".to_owned(), "install".to_owned(), package.to_owned()];
    }
    if resolve_executable("pipx", path_var, pathext_var).is_some() {
        return vec!["pipx".to_owned(), "install".to_owned(), package.to_owned()];
    }
    vec![
        "python".to_owned(),
        "-m".to_owned(),
        "pip".to_owned(),
        "install".to_owned(),
        "--user".to_owned(),
        package.to_owned(),
    ]
}

fn run_install_worker(
    request: InstallRequest,
    cancel: Arc<AtomicBool>,
    sender: Sender<InstallEvent>,
) {
    let target = request.target;
    let Some((program, args)) = request.argv.split_first() else {
        let _ = sender.send(InstallEvent::Finished {
            target,
            success: false,
            exit_code: None,
            error: Some("missing installer executable".to_owned()),
        });
        return;
    };
    let display_cmd = request.argv.join(" ");
    let resolved = resolve_executable(
        program,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("PATHEXT").as_deref(),
    );
    let mut cmd = if let Some(ref resolved_path) = resolved {
        match crate::transport::build_lsp_command(resolved_path, args, None) {
            Ok(built) => built,
            Err(err) => {
                let _ = sender.send(InstallEvent::Finished {
                    target,
                    success: false,
                    exit_code: None,
                    error: Some(format!("failed to prepare '{program}': {err:?}")),
                });
                return;
            }
        }
    } else {
        let mut direct = Command::new(program);
        direct.args(args);
        direct
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            let _ = sender.send(InstallEvent::Finished {
                target,
                success: false,
                exit_code: None,
                error: Some(format!("failed to start '{program}': {err}")),
            });
            return;
        }
    };
    let _ = sender.send(InstallEvent::Started {
        target: target.clone(),
        command: display_cmd,
    });
    let pid = child.id();
    let stdout_handle = child
        .stdout
        .take()
        .and_then(|pipe| spawn_line_reader(pipe, &target, &sender, "kode-inst-out"));
    let stderr_handle = child
        .stderr
        .take()
        .and_then(|pipe| spawn_line_reader(pipe, &target, &sender, "kode-inst-err"));

    let deadline = Instant::now() + request.timeout;
    let outcome = wait_child_cancellable(&mut child, pid, &cancel, deadline);
    if let Some(handle) = stdout_handle {
        let _ = handle.join();
    }
    if let Some(handle) = stderr_handle {
        let _ = handle.join();
    }
    emit_wait_outcome(outcome, target, &sender);
}

fn emit_wait_outcome(outcome: WaitOutcome, target: String, sender: &Sender<InstallEvent>) {
    match outcome {
        WaitOutcome::Exited(code) => {
            let success = code == Some(0);
            let error = (!success).then(|| {
                format!(
                    "installer exited with status {}",
                    code.map_or_else(|| "unknown".to_owned(), |c| c.to_string())
                )
            });
            let _ = sender.send(InstallEvent::Finished {
                target,
                success,
                exit_code: code,
                error,
            });
        }
        WaitOutcome::Cancelled => {
            let _ = sender.send(InstallEvent::Cancelled { target });
        }
        WaitOutcome::Error(err) => {
            let _ = sender.send(InstallEvent::Finished {
                target,
                success: false,
                exit_code: None,
                error: Some(err),
            });
        }
    }
}

enum WaitOutcome {
    Exited(Option<i32>),
    Cancelled,
    Error(String),
}

fn wait_child_cancellable(
    child: &mut Child,
    pid: u32,
    cancel: &AtomicBool,
    deadline: Instant,
) -> WaitOutcome {
    loop {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            kill_process_tree(pid, child);
            return WaitOutcome::Cancelled;
        }
        match child.try_wait() {
            Ok(Some(status)) => return WaitOutcome::Exited(status.code()),
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(err) => {
                kill_process_tree(pid, child);
                return WaitOutcome::Error(format!("wait failed: {err}"));
            }
        }
    }
}

fn spawn_line_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    target: &str,
    sender: &Sender<InstallEvent>,
    thread_name: &str,
) -> Option<thread::JoinHandle<()>> {
    let target = target.to_owned();
    let sender = sender.clone();
    thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || {
            let buffered = BufReader::new(reader);
            for line in buffered.lines() {
                let Ok(mut line) = line else {
                    break;
                };
                if line.len() > MAX_LINE_BYTES {
                    let mut cut = MAX_LINE_BYTES;
                    while cut > 0 && !line.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    line.truncate(cut);
                }
                if sender
                    .send(InstallEvent::Output {
                        target: target.clone(),
                        line,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .ok()
}

fn kill_process_tree(pid: u32, child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
    let _ = child.kill();
    let _ = child.wait();
}
