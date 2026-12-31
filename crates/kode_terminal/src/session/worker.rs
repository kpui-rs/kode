// @author kongweiguang

//! Worker loop, transport lifecycle, parser ownership, and per-chunk acknowledgements.

mod backend;
mod backoff;
mod inbox;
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
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use self::backend::{WorkerBackend, create_backend};
#[allow(
    unused_imports,
    reason = "IDLE_* re-exported so session tests can assert backoff bounds"
)]
pub(super) use self::backoff::{IDLE_MAX, IDLE_MIN, IdleBackoff};
pub(super) use self::types::{
    ForegroundProbe, InboxEvent, PendingWrite, TransportSpec, WorkerCommand, WorkerInbox,
    WorkerSender, WorkerStart, worker_inbox,
};

const FRAME_INTERVAL: Duration = Duration::from_micros(4167);
const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_millis(150);
const NATIVE_READ_CAPACITY: usize = 16 * 1024;

struct WorkerContext {
    inbox: WorkerInbox,
    published: Arc<PublishedState>,
    credit: Arc<CreditLedger>,
    wake: Arc<dyn Fn() + Send + Sync>,
    backend: WorkerBackend,
    event_driven: bool,
    grid: TermGrid,
    decoder: Utf8StreamDecoder,
    parser: VtParser,
    pending: VecDeque<PendingWrite>,
    helper_pending: HashMap<u64, (usize, Arc<WriteReceipt>)>,
    pending_bytes: usize,
    last_revision: TerminalRevision,
    next_frame: Instant,
    sync_since: Option<Instant>,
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
                inbox,
                published,
                credit,
                wake,
                cols,
                rows,
                transport,
                ready,
            } = start;
            let mut backend = match create_backend(transport, cols, rows) {
                Ok(backend) => backend,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    published.running.store(false, Ordering::Release);
                    credit.fail();
                    published.transition(TerminalSessionState::Faulted);
                    published.ready.notify_all();
                    return Ok(());
                }
            };
            let (event_driven, probe) = configure_backend(&mut backend, &inbox);
            let _ = ready.send(Ok(probe));
            let _exit_guard = WorkerExitGuard {
                published: Arc::clone(&published),
                credit: Arc::clone(&credit),
            };
            worker_loop(WorkerContext {
                inbox,
                published,
                credit,
                wake,
                backend,
                event_driven,
                grid: TermGrid::new(cols, rows),
                decoder: Utf8StreamDecoder::new(),
                parser: VtParser::new(),
                pending: VecDeque::new(),
                helper_pending: HashMap::new(),
                pending_bytes: 0,
                last_revision: TerminalRevision::INITIAL,
                next_frame: Instant::now() + FRAME_INTERVAL,
                sync_since: None,
                idle: IdleBackoff::new(),
                // A fresh grid carries an initial full-repaint delta; publish it promptly.
                dirty: true,
                read_buffer: [0_u8; NATIVE_READ_CAPACITY],
            })
        })
}

/// Attaches the worker inbox wake callback when supported and extracts the optional child probe.
fn configure_backend(
    backend: &mut WorkerBackend,
    inbox: &WorkerInbox,
) -> (bool, Option<ForegroundProbe>) {
    match backend {
        WorkerBackend::Loopback => (true, None),
        #[cfg(test)]
        WorkerBackend::LoopbackDelayed(_) => (true, None),
        WorkerBackend::Pty(pty) => {
            let event_driven = pty.register_wake(inbox.wake_handle());
            let probe = pty.foreground_child_probe();
            (event_driven, probe)
        }
        WorkerBackend::Helper(_) => (false, None),
    }
}

impl Drop for WorkerExitGuard {
    /// Converts an unexpected worker unwind into a transport fault and wakes waiters.
    fn drop(&mut self) {
        let faulted = self.published.status.load(Ordering::Acquire)
            == TerminalSessionState::Running as u8;
        if faulted {
            self.credit.fail();
        }
        self.published.running.store(false, Ordering::Release);
        self.published.ready.notify_all();
        if faulted {
            self.published.transition(TerminalSessionState::Faulted);
        }
    }
}

fn worker_loop(context: WorkerContext) -> io::Result<()> {
    context.run()
}

impl WorkerContext {
    /// Runs an event-driven loop that blocks indefinitely while an event-driven PTY is idle.
    fn run(mut self) -> io::Result<()> {
        loop {
            if !self.published.running.load(Ordering::Acquire) {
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
            if self.update_sync_and_maybe_publish() {
                self.idle.reset();
            }
            if self.transport_eof() {
                if self.dirty {
                    self.publish_frame();
                }
                break;
            }
            let timeout = self.next_wait_timeout();
            match self.inbox.wait(timeout) {
                InboxEvent::Command(command) => {
                    self.published
                        .worker_wake_count
                        .fetch_add(1, Ordering::AcqRel);
                    if self.process_received_command(command) {
                        break;
                    }
                    self.idle.reset();
                }
                InboxEvent::TransportWake => {
                    self.published
                        .worker_wake_count
                        .fetch_add(1, Ordering::AcqRel);
                    self.idle.reset();
                }
                InboxEvent::Timeout => {
                    self.published
                        .worker_wake_count
                        .fetch_add(1, Ordering::AcqRel);
                    if !self.dirty {
                        self.idle.grow();
                    }
                }
                InboxEvent::Disconnected => break,
            }
            if self.drain_commands() {
                break;
            }
            self.update_sync_and_maybe_publish();
        }
        self.finish()
    }

    /// Computes the next wait deadline: `None` means zero-CPU infinite blocking while idle.
    fn next_wait_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        if self.dirty {
            if let Some(since) = self.sync_since {
                let deadline = since + SYNC_OUTPUT_TIMEOUT;
                return Some(deadline.saturating_duration_since(now));
            }
            return Some(self.next_frame.saturating_duration_since(now));
        }
        if self.event_driven {
            None
        } else {
            Some(self.idle.interval())
        }
    }

    /// Tracks DEC mode 2026 grace periods and publishes ready frames on deadline.
    fn update_sync_and_maybe_publish(&mut self) -> bool {
        if !self.published.running.load(Ordering::Acquire) || !self.dirty {
            if !self.grid.is_sync_output() {
                self.sync_since = None;
            }
            return false;
        }
        let now = Instant::now();
        if self.grid.is_sync_output() {
            let since = *self.sync_since.get_or_insert(now);
            if now >= since + SYNC_OUTPUT_TIMEOUT {
                self.sync_since = None;
                self.publish_frame();
                return true;
            }
            return false;
        }
        self.sync_since = None;
        if now >= self.next_frame {
            self.publish_frame();
            return true;
        }
        false
    }

    fn transport_eof(&self) -> bool {
        self.event_driven
            && matches!(&self.backend, WorkerBackend::Pty(pty) if pty.is_eof())
    }

    /// Pumps native output and pending input; re-arms the wake bit if a burst hit the budget.
    fn pump_transport(&mut self) -> io::Result<bool> {
        match &mut self.backend {
            WorkerBackend::Loopback => Ok(false),
            #[cfg(test)]
            WorkerBackend::LoopbackDelayed(_) => Ok(false),
            WorkerBackend::Pty(pty) => {
                let (produced, more_pending) = pump_native_output(
                    pty.as_mut(),
                    &mut self.read_buffer,
                    &mut self.decoder,
                    &mut self.parser,
                    &mut self.grid,
                )?;
                if more_pending {
                    self.inbox.mark_transport_pending();
                }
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

    fn process_received_command(&mut self, command: WorkerCommand) -> bool {
        if !self.process_command(command) {
            return false;
        }
        if self.published.running.load(Ordering::Acquire) && self.credit.terminal_faulted() {
            self.mark_faulted();
        }
        true
    }

    fn drain_commands(&mut self) -> bool {
        while let Some(command) = self.inbox.try_recv_command() {
            if self.process_received_command(command) {
                return true;
            }
        }
        false
    }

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
                self.grid.request_full_repaint_with_scrollback();
                self.dirty = true;
            }
            WorkerCommand::Shutdown => return true,
        }
        false
    }

    fn publish_frame(&mut self) {
        if lock_recover(&self.published.latest).is_some() {
            self.grid.request_full_repaint_with_scrollback();
        }
        if let Some(delta) = self.grid.take_delta(self.last_revision) {
            self.last_revision = delta.target_revision();
            publish(delta, &self.published, &self.wake);
        }
        self.next_frame = Instant::now() + FRAME_INTERVAL;
        self.dirty = false;
    }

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
        let status = if self.published.status.load(Ordering::Acquire)
            == TerminalSessionState::Faulted as u8
        {
            TerminalSessionState::Faulted
        } else {
            TerminalSessionState::Exited
        };
        self.published.running.store(false, Ordering::Release);
        self.published.ready.notify_all();
        self.published.transition(status);
        shutdown_result
    }

    fn mark_faulted(&mut self) {
        mark_faulted(
            &self.published,
            &self.credit,
            &mut self.pending,
            &mut self.helper_pending,
        );
    }
}
