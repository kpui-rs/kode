// @author kongweiguang
#![deny(unsafe_code)]

//! Child-process stdio transport with bounded queues and crash-safe teardown.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::LspError;
use crate::framing::read_frame;
use crate::protocol::JsonRpcMessage;

use super::{LspTransport, decode_body, encode_frame, lock_recover};
/// A framed stdio transport backed by bounded worker queues.
pub struct StdioTransport {
    outbound: SyncSender<Option<Vec<u8>>>,
    incoming: Mutex<Receiver<Result<JsonRpcMessage, LspError>>>,
    child: Mutex<Option<Child>>,
    closed: AtomicBool,
}

impl std::fmt::Debug for StdioTransport {
    /// Hides pipe internals while exposing lifecycle state.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StdioTransport")
            .field("closed", &self.closed.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl StdioTransport {
    /// Spawns an LSP server with piped stdio and a drained stderr stream.
    pub fn spawn(program: impl AsRef<std::ffi::OsStr>, args: &[String]) -> Result<Self, LspError> {
        Self::spawn_in_dir(program, args, None)
    }

    /// Spawns an LSP server rooted at `current_dir` so workspace indexers resolve manifests.
    pub fn spawn_in_dir(
        program: impl AsRef<std::ffi::OsStr>,
        args: &[String],
        current_dir: Option<&std::path::Path>,
    ) -> Result<Self, LspError> {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(dir) = current_dir {
            command.current_dir(dir);
        }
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
        let (incoming_tx, incoming) = mpsc::sync_channel(8);
        let writer_tx = incoming_tx.clone();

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
            .spawn(move || drain_stderr(&mut stderr))
            .map_err(LspError::from_io)?;

        Ok(Self {
            outbound,
            incoming: Mutex::new(incoming),
            child: Mutex::new(child.take()),
            closed: AtomicBool::new(false),
        })
    }

    /// Waits for a graceful exit up to the requested bound, then kills and reaps the child.
    pub fn shutdown_bounded(&self, grace_period: Duration) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.outbound.try_send(None);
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
            Ok(result) => result.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Requests immediate child termination through the bounded shutdown path.
    fn shutdown(&self) {
        self.shutdown_bounded(Duration::ZERO);
    }
}

/// Kills and reaps a child without waiting for an unresponsive process to exit naturally.
fn terminate_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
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
    errors: SyncSender<Result<JsonRpcMessage, LspError>>,
) {
    while let Ok(Some(frame)) = receiver.recv() {
        if let Err(error) = writer.write_all(&frame) {
            let _ = errors.send(Err(LspError::from_io(error)));
            break;
        }
    }
}

/// Reads complete frames until EOF and reports one terminal failure.
fn reader_loop<R: Read>(reader: &mut R, output: SyncSender<Result<JsonRpcMessage, LspError>>) {
    loop {
        let frame = match read_frame(reader) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                let _ = output.send(Err(LspError::Disconnected));
                break;
            }
            Err(error) => {
                let _ = output.send(Err(error.into()));
                break;
            }
        };
        let message = decode_body(&frame);
        let failed = message.is_err();
        if output.send(message).is_err() || failed {
            break;
        }
    }
}

/// Drains child stderr in fixed-size chunks so diagnostics cannot block stdout progress.
fn drain_stderr<R: Read>(reader: &mut R) {
    let mut scratch = [0_u8; 1_024];
    loop {
        match reader.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}
