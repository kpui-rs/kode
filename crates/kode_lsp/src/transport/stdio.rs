// @author kongweiguang
#![deny(unsafe_code)]

//! Child-process stdio transport with bounded queues and crash-safe teardown.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::LspError;
use crate::framing::read_frame;
use crate::protocol::JsonRpcMessage;

use super::{LspTransport, decode_body, encode_frame, lock_recover};

/// Maximum bytes retained from child stderr for bounded failure diagnostics.
pub(crate) const STDERR_TAIL_BYTES: usize = 8 * 1_024;

/// One queued child-to-client event: a decoded message, failure, or wake sentinel.
enum Incoming {
    /// A decoded JSON-RPC message or terminal read failure.
    Message(Result<JsonRpcMessage, LspError>),
    /// Interrupts a blocked `receive` so the session dispatcher can re-check its state.
    Wake,
}

/// A framed stdio transport backed by bounded worker queues.
pub struct StdioTransport {
    outbound: SyncSender<Option<Vec<u8>>>,
    incoming: Mutex<Receiver<Incoming>>,
    wake_tx: SyncSender<Incoming>,
    stderr_tail: Arc<Mutex<Vec<u8>>>,
    child: Mutex<Option<Child>>,
    closed: AtomicBool,
}

impl std::fmt::Debug for StdioTransport {
    /// Hides pipe internals while exposing lifecycle state.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StdioTransport")
            .field("closed", &self.closed.load(Ordering::Acquire))
            .field("stderr_bytes", &lock_recover(&self.stderr_tail).len())
            .finish_non_exhaustive()
    }
}

impl StdioTransport {
    /// Spawns an LSP server with piped stdio and a drained stderr stream.
    pub fn spawn(program: impl AsRef<std::ffi::OsStr>, args: &[String]) -> Result<Self, LspError> {
        Self::spawn_in_dir(program, args, None)
    }

    /// Spawns an LSP server rooted at `current_dir` so workspace indexers resolve manifests.
    ///
    /// On Windows, `.cmd` and `.bat` shims are launched safely via `%ComSpec% /D /V:OFF /S /C`
    /// with strict argument quoting and `CREATE_NO_WINDOW`.
    pub fn spawn_in_dir(
        program: impl AsRef<std::ffi::OsStr>,
        args: &[String],
        current_dir: Option<&std::path::Path>,
    ) -> Result<Self, LspError> {
        let mut command = build_lsp_command(program, args, current_dir)?;
        Self::spawn_command(&mut command)
    }

    /// Spawns a caller-configured child while forcing all three standard streams to pipes.
    pub fn spawn_command(command: &mut Command) -> Result<Self, LspError> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = SpawnChildGuard::new(command.spawn().map_err(LspError::from_io)?);
        let child_ref = child.child_mut()?;
        let stdin = child_ref
            .stdin
            .take()
            .ok_or_else(|| LspError::Protocol("child stdin pipe was not created".into()))?;
        let mut stdout = child_ref
            .stdout
            .take()
            .ok_or_else(|| LspError::Protocol("child stdout pipe was not created".into()))?;
        let mut stderr = child_ref
            .stderr
            .take()
            .ok_or_else(|| LspError::Protocol("child stderr pipe was not created".into()))?;
        let (outbound, writer_rx) = mpsc::sync_channel::<Option<Vec<u8>>>(4);
        let (incoming_tx, incoming) = mpsc::sync_channel::<Incoming>(8);
        let wake_tx = incoming_tx.clone();
        let writer_tx = incoming_tx.clone();
        let stderr_tail = Arc::new(Mutex::new(Vec::new()));
        let stderr_sink = Arc::clone(&stderr_tail);

        thread::Builder::new()
            .name("kode-lsp-stdin".into())
            .spawn(move || writer_loop(stdin, writer_rx, writer_tx))
            .map_err(LspError::from_io)?;
        thread::Builder::new()
            .name("kode-lsp-stdout".into())
            .spawn(move || reader_loop(&mut stdout, incoming_tx))
            .map_err(LspError::from_io)?;
        thread::Builder::new()
            .name("kode-lsp-stderr".into())
            .spawn(move || drain_stderr(&mut stderr, &stderr_sink))
            .map_err(LspError::from_io)?;

        Ok(Self {
            outbound,
            incoming: Mutex::new(incoming),
            wake_tx,
            stderr_tail,
            child: Mutex::new(child.take()),
            closed: AtomicBool::new(false),
        })
    }

    /// Returns a lossy view of the most recent bounded child stderr output.
    #[must_use]
    pub fn stderr_tail(&self) -> String {
        let bytes = lock_recover(&self.stderr_tail);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Returns the owned child process identifier while it is still alive.
    #[must_use]
    pub fn child_pid(&self) -> Option<u32> {
        lock_recover(&self.child).as_ref().map(Child::id)
    }

    /// Waits for a graceful exit up to the requested bound, then kills and reaps the child.
    pub fn shutdown_bounded(&self, grace_period: Duration) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.outbound.try_send(None);
        self.wake();
        if let Some(mut child) = lock_recover(&self.child).take() {
            let started = Instant::now();
            while started.elapsed() < grace_period {
                match child.try_wait() {
                    Ok(Some(_)) => return,
                    Ok(None) => thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
            terminate_child(&mut child);
        }
    }
}

/// RAII guard that kills a child if pipe setup or worker startup fails.
struct SpawnChildGuard(Option<Child>);

impl SpawnChildGuard {
    /// Owns the newly spawned process until all transport workers are installed.
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    /// Returns the process for standard-pipe extraction.
    fn child_mut(&mut self) -> Result<&mut Child, LspError> {
        self.0
            .as_mut()
            .ok_or_else(|| LspError::Protocol("child process guard is empty".into()))
    }

    /// Transfers child ownership into the live transport.
    fn take(&mut self) -> Option<Child> {
        self.0.take()
    }
}

impl Drop for SpawnChildGuard {
    /// Prevents setup failures from leaving a detached server process behind.
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            terminate_child(&mut child);
        }
    }
}

impl LspTransport for StdioTransport {
    /// Serializes within the body cap and enqueues bytes without blocking the caller.
    fn send(&self, message: &JsonRpcMessage) -> Result<(), LspError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(LspError::Disconnected);
        }
        let frame = encode_frame(message)?;
        match self.outbound.try_send(Some(frame)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(LspError::TransportBusy),
            Err(TrySendError::Disconnected(_)) => Err(LspError::Disconnected),
        }
    }

    /// Waits only on the bounded message queue, never on the child process itself.
    fn receive(&self, timeout: Duration) -> Result<Option<JsonRpcMessage>, LspError> {
        let receiver = lock_recover(&self.incoming);
        match receiver.recv_timeout(timeout) {
            Ok(Incoming::Message(result)) => result.map(Some),
            Ok(Incoming::Wake) => Ok(None),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Pushes a wake sentinel so a blocked session dispatcher can re-check its state.
    fn wake(&self) {
        let _ = self.wake_tx.try_send(Incoming::Wake);
    }

    /// Requests immediate child termination through the bounded shutdown path.
    fn shutdown(&self) {
        self.shutdown_bounded(Duration::ZERO);
    }
}

/// Builds a safe child command, wrapping Windows `.cmd`/`.bat` shims via `%ComSpec% /D /V:OFF /S /C`.
///
/// Direct executables bypass any shell entirely. Batch shims reject control characters that could
/// inject commands (`\0`, `\r`, `\n`) and double-quote every token with MSVC backslash escaping.
pub fn build_lsp_command(
    program: impl AsRef<std::ffi::OsStr>,
    args: &[String],
    current_dir: Option<&std::path::Path>,
) -> Result<Command, LspError> {
    let program_ref = program.as_ref();
    let program_path = std::path::Path::new(program_ref);
    let mut command = if cfg!(windows) && crate::discovery::is_windows_batch_file(program_path) {
        build_windows_batch_command(program_path, args)?
    } else {
        let mut direct = Command::new(program_ref);
        direct.args(args);
        direct
    };
    if let Some(dir) = current_dir {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

/// Constructs a `%ComSpec% /D /V:OFF /S /C "<quoted>"` command line for a Windows batch shim.
///
/// `/D` disables `AutoRun`, `/V:OFF` disables `!VAR!` delayed expansion, and `/S` strips only the
/// outer quote pair so inner tokens pass verbatim to the batch interpreter.
pub fn build_windows_cmd_line(program: &std::path::Path, args: &[String]) -> Result<String, LspError> {
    let program_str = program.to_str().ok_or_else(|| {
        LspError::Protocol("batch server path must be valid UTF-8".into())
    })?;
    // Strip Windows verbatim prefix because cmd.exe fails to resolve extended-length batch paths.
    let normalized = program_str.strip_prefix(r"\\?\").unwrap_or(program_str);
    if normalized
        .bytes()
        .any(|b| matches!(b, b'\0' | b'\r' | b'\n' | 0x22 | b'%'))
    {
        return Err(LspError::Protocol(
            "batch server path contains disallowed cmd.exe characters".into(),
        ));
    }
    let mut inner = String::new();
    inner.push('"');
    inner.push_str(normalized);
    inner.push('"');
    for arg in args {
        inner.push(' ');
        inner.push_str(&quote_windows_cmd_arg(arg)?);
    }
    Ok(format!("\"{inner}\""))
}

/// Quotes one argument safely for `cmd.exe /D /V:OFF /S /C` without allowing command injection.
///
/// Rejects NUL/CR/LF and `%` variable expansion tokens, and applies MSVC backslash doubling
/// before quotes and trailing backslashes so downstream node/java CLIs decode exact values.
fn quote_windows_cmd_arg(arg: &str) -> Result<String, LspError> {
    if arg
        .bytes()
        .any(|b| matches!(b, b'\0' | b'\r' | b'\n' | b'%'))
    {
        return Err(LspError::Protocol(
            "batch server argument contains disallowed cmd.exe characters".into(),
        ));
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0_usize;
    for ch in arg.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
            }
            '\x22' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            other => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(other);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    Ok(out)
}

#[cfg(windows)]
fn build_windows_batch_command(program: &std::path::Path, args: &[String]) -> Result<Command, LspError> {
    use std::os::windows::process::CommandExt;
    let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| std::ffi::OsString::from("cmd.exe"));
    let cmd_line = build_windows_cmd_line(program, args)?;
    let mut command = Command::new(comspec);
    command.arg("/D").arg("/V:OFF").arg("/S").arg("/C").raw_arg(cmd_line);
    Ok(command)
}

#[cfg(not(windows))]
fn build_windows_batch_command(program: &std::path::Path, args: &[String]) -> Result<Command, LspError> {
    let mut direct = Command::new(program);
    direct.args(args);
    Ok(direct)
}

/// Kills and reaps a child without waiting for an unresponsive process to exit naturally.
fn terminate_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Kill only the process tree rooted at this owned child; fall back to a direct kill.
        // True Win32 Job Objects require unsafe FFI outside kode_lsp's deny(unsafe_code) boundary.
        let pid = child.id().to_string();
        let killed = Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if killed {
            let _ = child.wait();
            return;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for StdioTransport {
    /// Kills and reaps the child so dropping a transport cannot leave a server process behind.
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Writes queued frames and publishes pipe failures to the receive side.
fn writer_loop<W: Write>(
    mut writer: W,
    receiver: Receiver<Option<Vec<u8>>>,
    errors: SyncSender<Incoming>,
) {
    while let Ok(Some(frame)) = receiver.recv() {
        if let Err(error) = writer.write_all(&frame) {
            let _ = errors.send(Incoming::Message(Err(LspError::from_io(error))));
            break;
        }
    }
}

/// Reads complete frames until EOF and reports one terminal failure.
fn reader_loop<R: Read>(reader: &mut R, output: SyncSender<Incoming>) {
    loop {
        let frame = match read_frame(reader) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                let _ = output.send(Incoming::Message(Err(LspError::Disconnected)));
                break;
            }
            Err(error) => {
                let _ = output.send(Incoming::Message(Err(error.into())));
                break;
            }
        };
        let message = decode_body(&frame);
        let failed = message.is_err();
        if output.send(Incoming::Message(message)).is_err() || failed {
            break;
        }
    }
}

/// Retains the newest bounded child stderr bytes so failed launches can explain why.
fn drain_stderr<R: Read>(reader: &mut R, sink: &Mutex<Vec<u8>>) {
    let mut scratch = [0_u8; 1_024];
    loop {
        match reader.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut tail = lock_recover(sink);
                tail.extend_from_slice(&scratch[..read]);
                let overflow = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                if overflow > 0 {
                    tail.drain(..overflow);
                }
            }
        }
    }
}
