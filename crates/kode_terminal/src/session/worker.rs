// @author kongweiguang

//! Worker loop, transport lifecycle, parser ownership, and per-chunk acknowledgements.

mod backend;
mod backoff;
mod transport;
mod types;

use super::credit::{CreditLedger, WriteReceipt};
use super::{PublishedState, TerminalSessionState};
use crate::TerminalRevision;
use crate::grid::TermGrid;
use crate::session::worker::transport::{
    ParserTarget, helper_io_error, lock_recover, mark_faulted, publish, pump_helper,
    pump_native_output, pump_native_pending,
};
use crate::utf8_stream::Utf8StreamDecoder;
use crate::vt_parser::VtParser;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use self::backend::{WorkerBackend, create_backend};
#[allow(
    unused_imports,
    reason = "IDLE_* re-exported so session tests can assert backoff bounds"
)]
pub(super) use self::backoff::{IDLE_MAX, IDLE_MIN, IdleBackoff};
pub(super) use self::types::{PendingWrite, TransportSpec, WorkerCommand, WorkerStart};

const FRAME_INTERVAL: Duration = Duration::from_micros(4167);
const NATIVE_READ_CAPACITY: usize = 16 * 1024;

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
    idle: IdleBackoff,
    dirty: bool,
    read_buffer: [u8; NATIVE_READ_CAPACITY],
}

struct WorkerExitGuard {
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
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
                idle: IdleBackoff::new(),
                // A fresh grid carries an initial full-repaint delta; publish it promptly.
                dirty: true,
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
            match self.pump_transport() {
                Ok(true) => {
                    self.dirty = true;
                    self.idle.reset();
                }
                Ok(false) => {}
                Err(_) => {
                    self.mark_faulted();
                    break;
                }
            }
            // Only chase the frame boundary while output is waiting to publish; otherwise
            // block for the (growing) idle interval so a silent PTY never busy-spins.
            let timeout = if self.dirty {
                self.next_frame.saturating_duration_since(Instant::now())
            } else {
                self.idle.interval()
            };
            match self.receiver.recv_timeout(timeout) {
                Ok(command) => {
                    if self.process_received_command(command) {
                        break;
                    }
                    // Fresh input must stay responsive even after a long idle backoff.
                    self.idle.reset();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !self.dirty {
                        self.idle.grow();
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if self.drain_commands() {
                break;
            }
            if self
                .published
                .running
                .load(std::sync::atomic::Ordering::Acquire)
                && self.dirty
                && Instant::now() >= self.next_frame
            {
                self.publish_frame();
            }
        }
        self.finish()
    }

    /// Pumps native output and pending input without holding the command receiver.
    ///
    /// Returns whether the transport produced decodable output this cycle.
    fn pump_transport(&mut self) -> io::Result<bool> {
        match &mut self.backend {
            WorkerBackend::Loopback => Ok(false),
            #[cfg(test)]
            WorkerBackend::LoopbackDelayed(_) => Ok(false),
            WorkerBackend::Pty(pty) => {
                let produced = pump_native_output(
                    pty.as_mut(),
                    &mut self.read_buffer,
                    &mut self.decoder,
                    &mut self.parser,
                    &mut self.grid,
                )?;
                pump_native_pending(
                    pty.as_mut(),
                    &mut self.pending,
                    &mut self.pending_bytes,
                    &self.credit,
                )?;
                Ok(produced)
            }
            WorkerBackend::Helper(client) => pump_helper(
                client,
                &mut self.decoder,
                &mut self.parser,
                &mut self.grid,
                &mut self.helper_pending,
                &self.credit,
            ),
        }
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
                    self.dirty = true;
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
                    self.dirty = true;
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
                self.dirty = true;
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
            WorkerCommand::RequestFullSync => {
                self.grid.request_full_repaint();
                self.dirty = true;
            }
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
        self.dirty = false;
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
