// @author kongweiguang

//! Worker loop, transport lifecycle, parser ownership, and per-chunk acknowledgements.

mod transport;

use super::credit::{CreditLedger, WriteReceipt};
use super::{PublishedState, TerminalSessionState};
use crate::ConPty;
use crate::PtyTransport;
use crate::TerminalRevision;
use crate::grid::TermGrid;
use crate::helper::PtyHelperClient;
use crate::session::worker::transport::{
    ParserTarget, helper_io_error, lock_recover, mark_faulted, publish, pump_helper,
    pump_native_output, pump_native_pending,
};
use crate::utf8_stream::Utf8StreamDecoder;
use crate::vt_parser::VtParser;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const FRAME_INTERVAL: Duration = Duration::from_micros(4167);
const IDLE_POLL: Duration = Duration::from_millis(2);
const NATIVE_READ_CAPACITY: usize = 16 * 1024;

#[derive(Debug)]
pub(super) enum TransportSpec {
    Loopback,
    Pty {
        command: String,
        working_dir: Option<PathBuf>,
    },
    ConPty {
        command: String,
        working_dir: Option<PathBuf>,
    },
    Helper {
        command: String,
        working_dir: Option<PathBuf>,
    },
    #[cfg(test)]
    LoopbackDelayed(Duration),
    #[cfg(test)]
    InjectedHelper(PtyHelperClient),
    InjectedPty(Box<dyn PtyTransport>),
}

#[derive(Debug)]
pub(super) enum WorkerCommand {
    Write {
        sequence: u64,
        bytes: Vec<u8>,
        receipt: Arc<WriteReceipt>,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    RequestFullSync,
    Shutdown,
}

struct PendingWrite {
    bytes: Vec<u8>,
    offset: usize,
    receipt: Arc<WriteReceipt>,
}

pub(super) struct WorkerStart {
    pub(super) receiver: Receiver<WorkerCommand>,
    pub(super) published: Arc<PublishedState>,
    pub(super) credit: Arc<CreditLedger>,
    pub(super) wake: Arc<dyn Fn() + Send + Sync>,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) transport: TransportSpec,
    pub(super) ready: SyncSender<io::Result<()>>,
}

struct WorkerContext {
    receiver: Receiver<WorkerCommand>,
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
    wake: Arc<dyn Fn() + Send + Sync>,
    backend: WorkerBackend,
    grid: TermGrid,
    decoder: Utf8StreamDecoder,
    parser: VtParser,
    pending: VecDeque<PendingWrite>,
    helper_pending: HashMap<u64, (usize, Arc<WriteReceipt>)>,
    pending_bytes: usize,
    last_revision: TerminalRevision,
    next_frame: Instant,
    read_buffer: [u8; NATIVE_READ_CAPACITY],
}

struct WorkerExitGuard {
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
}

#[derive(Debug)]
enum WorkerBackend {
    Loopback,
    Pty(Box<dyn PtyTransport>),
    Helper(PtyHelperClient),
    #[cfg(test)]
    LoopbackDelayed(Duration),
}

/// Starts one worker whose join result carries transport cleanup failure after startup.
pub(super) fn spawn_worker(start: WorkerStart) -> io::Result<JoinHandle<io::Result<()>>> {
    thread::Builder::new()
        .name("kode-terminal-pty".to_owned())
        .spawn(move || {
            let WorkerStart {
                receiver,
                published,
                credit,
                wake,
                cols,
                rows,
                transport,
                ready,
            } = start;
            let backend = match create_backend(transport, cols, rows) {
                Ok(backend) => {
                    let _ = ready.send(Ok(()));
                    backend
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                    published
                        .running
                        .store(false, std::sync::atomic::Ordering::Release);
                    credit.fail();
                    published.transition(TerminalSessionState::Faulted);
                    published.ready.notify_all();
                    // Startup errors use `ready`; established sessions return shutdown errors.
                    return Ok(());
                }
            };
            let _exit_guard = WorkerExitGuard {
                published: Arc::clone(&published),
                credit: Arc::clone(&credit),
            };
            worker_loop(WorkerContext {
                receiver,
                published,
                credit,
                wake,
                backend,
                grid: TermGrid::new(cols, rows),
                decoder: Utf8StreamDecoder::new(),
                parser: VtParser::new(),
                pending: VecDeque::new(),
                helper_pending: HashMap::new(),
                pending_bytes: 0,
                last_revision: TerminalRevision::INITIAL,
                next_frame: Instant::now() + FRAME_INTERVAL,
                read_buffer: [0_u8; NATIVE_READ_CAPACITY],
            })
        })
}

impl Drop for WorkerExitGuard {
    /// Converts an unexpected worker unwind into a transport fault and wakes waiters.
    fn drop(&mut self) {
        let faulted = self
            .published
            .status
            .load(std::sync::atomic::Ordering::Acquire)
            == TerminalSessionState::Running as u8;
        if faulted {
            self.credit.fail();
        }
        self.published
            .running
            .store(false, std::sync::atomic::Ordering::Release);
        self.published.ready.notify_all();
        if faulted {
            self.published.transition(TerminalSessionState::Faulted);
        }
    }
}

fn create_backend(transport: TransportSpec, cols: u16, rows: u16) -> io::Result<WorkerBackend> {
    match transport {
        TransportSpec::Loopback => Ok(WorkerBackend::Loopback),
        #[cfg(test)]
        TransportSpec::LoopbackDelayed(delay) => Ok(WorkerBackend::LoopbackDelayed(delay)),
        TransportSpec::ConPty {
            command,
            working_dir,
        } => ConPty::spawn_in(&command, cols, rows, working_dir.as_deref())
            .map(|pty| WorkerBackend::Pty(Box::new(pty))),
        TransportSpec::Pty {
            command,
            working_dir,
        } => {
            spawn_platform_pty(&command, cols, rows, working_dir.as_deref()).map(WorkerBackend::Pty)
        }
        TransportSpec::Helper {
            command,
            working_dir,
        } => PtyHelperClient::spawn_in(&command, cols, rows, working_dir.as_deref())
            .map(WorkerBackend::Helper)
            .map_err(helper_io_error),
        #[cfg(test)]
        TransportSpec::InjectedHelper(client) => Ok(WorkerBackend::Helper(client)),
        TransportSpec::InjectedPty(pty) => Ok(WorkerBackend::Pty(pty)),
    }
}

/// Starts the native PTY implementation selected by the host operating system.
#[cfg(windows)]
fn spawn_platform_pty(
    command: &str,
    cols: u16,
    rows: u16,
    working_dir: Option<&Path>,
) -> io::Result<Box<dyn PtyTransport>> {
    ConPty::spawn_in(command, cols, rows, working_dir)
        .map(|pty| Box::new(pty) as Box<dyn PtyTransport>)
}

/// Starts the POSIX PTY implementation selected by the host operating system.
#[cfg(unix)]
fn spawn_platform_pty(
    command: &str,
    cols: u16,
    rows: u16,
    working_dir: Option<&Path>,
) -> io::Result<Box<dyn PtyTransport>> {
    crate::UnixPty::spawn_in(command, cols, rows, working_dir)
        .map(|pty| Box::new(pty) as Box<dyn PtyTransport>)
}

/// Reports that this target has no native PTY implementation.
#[cfg(not(any(windows, unix)))]
fn spawn_platform_pty(
    _command: &str,
    _cols: u16,
    _rows: u16,
    _working_dir: Option<&Path>,
) -> io::Result<Box<dyn PtyTransport>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "native PTY transport is unavailable on this target",
    ))
}

/// Runs the worker context while keeping the thread entry point argument bundle narrow.
fn worker_loop(context: WorkerContext) -> io::Result<()> {
    context.run()
}

impl WorkerContext {
    /// Runs transport polling and returns the final transport cleanup result.
    fn run(mut self) -> io::Result<()> {
        loop {
            if !self
                .published
                .running
                .load(std::sync::atomic::Ordering::Acquire)
            {
                break;
            }
            if self.pump_transport() {
                self.mark_faulted();
                break;
            }
            let timeout = self
                .next_frame
                .saturating_duration_since(Instant::now())
                .min(IDLE_POLL);
            match self.receiver.recv_timeout(timeout) {
                Ok(command) => {
                    if self.process_received_command(command) {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if self.drain_commands() {
                break;
            }
            if self
                .published
                .running
                .load(std::sync::atomic::Ordering::Acquire)
                && Instant::now() >= self.next_frame
            {
                self.publish_frame();
            }
        }
        self.finish()
    }

    /// Pumps native output and pending input without holding the command receiver.
    fn pump_transport(&mut self) -> bool {
        let result = match &mut self.backend {
            WorkerBackend::Loopback => Ok(()),
            #[cfg(test)]
            WorkerBackend::LoopbackDelayed(_) => Ok(()),
            WorkerBackend::Pty(pty) => pump_native_output(
                pty.as_mut(),
                &mut self.read_buffer,
                &mut self.decoder,
                &mut self.parser,
                &mut self.grid,
            )
            .and_then(|()| {
                pump_native_pending(
                    pty.as_mut(),
                    &mut self.pending,
                    &mut self.pending_bytes,
                    &self.credit,
                )
            }),
            WorkerBackend::Helper(client) => pump_helper(
                client,
                &mut self.decoder,
                &mut self.parser,
                &mut self.grid,
                &mut self.helper_pending,
                &self.credit,
            ),
        };
        result.is_err()
    }

    /// Handles a received command and marks transport failures before leaving the loop.
    fn process_received_command(&mut self, command: WorkerCommand) -> bool {
        if !self.process_command(command) {
            return false;
        }
        if self
            .published
            .running
            .load(std::sync::atomic::Ordering::Acquire)
            && self.credit.terminal_faulted()
        {
            self.mark_faulted();
        }
        true
    }

    /// Drains commands already queued so write acknowledgements can release credit promptly.
    fn drain_commands(&mut self) -> bool {
        while let Ok(command) = self.receiver.try_recv() {
            if self.process_received_command(command) {
                return true;
            }
        }
        false
    }

    /// Applies one input or control command to the worker-owned backend and terminal grid.
    fn process_command(&mut self, command: WorkerCommand) -> bool {
        match command {
            WorkerCommand::Write {
                sequence,
                bytes,
                receipt,
            } => match &mut self.backend {
                WorkerBackend::Loopback => {
                    self.decoder.feed(
                        &bytes,
                        &mut ParserTarget {
                            parser: &mut self.parser,
                            sink: &mut self.grid,
                        },
                    );
                    self.credit.acknowledge(bytes.len());
                    receipt.acknowledge(bytes.len());
                }
                #[cfg(test)]
                WorkerBackend::LoopbackDelayed(delay) => {
                    thread::sleep(*delay);
                    self.decoder.feed(
                        &bytes,
                        &mut ParserTarget {
                            parser: &mut self.parser,
                            sink: &mut self.grid,
                        },
                    );
                    self.credit.acknowledge(bytes.len());
                    receipt.acknowledge(bytes.len());
                }
                WorkerBackend::Pty(_) => {
                    self.pending_bytes = self.pending_bytes.saturating_add(bytes.len());
                    self.pending.push_back(PendingWrite {
                        bytes,
                        offset: 0,
                        receipt,
                    });
                }
                WorkerBackend::Helper(client) => match client.send_input(sequence, &bytes) {
                    Ok(()) => {
                        self.helper_pending.insert(sequence, (bytes.len(), receipt));
                    }
                    Err(_) => {
                        receipt.fail();
                        self.credit.fail();
                        return true;
                    }
                },
            },
            WorkerCommand::Resize { cols, rows } => {
                self.grid.resize(cols, rows);
                let result = match &mut self.backend {
                    WorkerBackend::Pty(pty) => pty.resize(cols, rows),
                    WorkerBackend::Helper(client) => {
                        client.resize(cols, rows).map_err(helper_io_error)
                    }
                    WorkerBackend::Loopback => Ok(()),
                    #[cfg(test)]
                    WorkerBackend::LoopbackDelayed(_) => Ok(()),
                };
                if result.is_err() {
                    self.credit.fail();
                    return true;
                }
            }
            WorkerCommand::RequestFullSync => self.grid.request_full_repaint(),
            WorkerCommand::Shutdown => return true,
        }
        false
    }

    /// Publishes the current dirty rows at the frame boundary and advances its revision.
    fn publish_frame(&mut self) {
        if lock_recover(&self.published.latest).is_some() {
            self.grid.request_full_repaint();
        }
        if let Some(delta) = self.grid.take_delta(self.last_revision) {
            self.last_revision = delta.target_revision();
            publish(delta, &self.published, &self.wake);
        }
        self.next_frame = Instant::now() + FRAME_INTERVAL;
    }

    /// Flushes decoder state, closes the transport, and returns any cleanup failure.
    fn finish(&mut self) -> io::Result<()> {
        self.decoder.finish(&mut ParserTarget {
            parser: &mut self.parser,
            sink: &mut self.grid,
        });
        let shutdown_result = match &mut self.backend {
            WorkerBackend::Pty(pty) => pty.shutdown(),
            WorkerBackend::Helper(client) => client.shutdown().map_err(helper_io_error),
            WorkerBackend::Loopback => Ok(()),
            #[cfg(test)]
            WorkerBackend::LoopbackDelayed(_) => Ok(()),
        };
        if shutdown_result.is_err() {
            self.mark_faulted();
        }
        let status = if self
            .published
            .status
            .load(std::sync::atomic::Ordering::Acquire)
            == TerminalSessionState::Faulted as u8
        {
            TerminalSessionState::Faulted
        } else {
            TerminalSessionState::Exited
        };
        self.published
            .running
            .store(false, std::sync::atomic::Ordering::Release);
        self.published.ready.notify_all();
        self.published.transition(status);
        shutdown_result
    }

    /// Fails queued receipts and write credit after an explicit transport error.
    fn mark_faulted(&mut self) {
        mark_faulted(
            &self.published,
            &self.credit,
            &mut self.pending,
            &mut self.helper_pending,
        );
    }
}
