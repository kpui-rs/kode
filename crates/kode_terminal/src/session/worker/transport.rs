// @author kongweiguang

//! Transport pumping, receipt completion, and worker publication helpers.

use super::super::credit::{CreditLedger, WriteReceipt};
use super::super::{PublishedState, TerminalSessionEvent, TerminalSessionState};
use super::PendingWrite;
use crate::GridDelta;
use crate::PtyTransport;
use crate::grid::TermGrid;
use crate::helper::{HelperMessage, PtyHelperClient};
use crate::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use crate::vt_parser::VtParser;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::Arc;

/// Reads bounded output from the native pseudo-console into the worker-owned parser.
///
/// Returns `(produced, more_pending)` so the worker can keep draining without losing wakes
/// when a burst exceeds the single-turn read budget.
pub(super) fn pump_native_output(
    pty: &mut dyn PtyTransport,
    buffer: &mut [u8],
    decoder: &mut Utf8StreamDecoder,
    parser: &mut VtParser,
    grid: &mut TermGrid,
) -> io::Result<(bool, bool)> {
    let mut produced = false;
    let mut hit_budget = false;
    for _ in 0..64 {
        let count = pty.read_output(buffer)?;
        if count == 0 {
            break;
        }
        produced = true;
        decoder.feed(&buffer[..count], &mut ParserTarget { parser, sink: grid });
        hit_budget = true;
    }
    let more_pending = hit_budget && pty.has_pending_output();
    Ok((produced, more_pending))
}

/// Advances pending native writes and returns credit for each accepted byte range.
pub(super) fn pump_native_pending(
    pty: &mut dyn PtyTransport,
    pending: &mut VecDeque<PendingWrite>,
    pending_bytes: &mut usize,
    credit: &CreditLedger,
) -> io::Result<()> {
    loop {
        let Some(write) = pending.front_mut() else {
            return Ok(());
        };
        match pty.write_input(&write.bytes[write.offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "PTY input closed",
                ));
            }
            Ok(count) => {
                write.offset += count;
                *pending_bytes = pending_bytes.saturating_sub(count);
                credit.acknowledge(count);
                write.receipt.acknowledge(count);
                if write.offset == write.bytes.len() {
                    pending.pop_front();
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

/// Applies helper output and validates each acknowledgement before returning its credit.
///
/// Returns `true` when helper output was decoded so the worker resets its idle backoff.
pub(super) fn pump_helper(
    client: &mut PtyHelperClient,
    decoder: &mut Utf8StreamDecoder,
    parser: &mut VtParser,
    grid: &mut TermGrid,
    pending: &mut HashMap<u64, (usize, Arc<WriteReceipt>)>,
    credit: &CreditLedger,
) -> io::Result<bool> {
    let mut produced = false;
    for _ in 0..64 {
        let Some(event) = client.try_event().map_err(helper_io_error)? else {
            break;
        };
        match event {
            HelperMessage::Output(bytes) => {
                produced = true;
                decoder.feed(&bytes, &mut ParserTarget { parser, sink: grid });
            }
            HelperMessage::CreditAck { sequence, bytes } => {
                let Some((expected, receipt)) = pending.remove(&sequence) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unknown helper acknowledgement",
                    ));
                };
                if usize::try_from(bytes).ok() != Some(expected) {
                    receipt.fail();
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "helper acknowledgement byte count mismatch",
                    ));
                }
                credit.acknowledge(expected);
                receipt.acknowledge(expected);
            }
            HelperMessage::Exited { code } => {
                if code != 0 || !pending.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "PTY helper exited before writes completed",
                    ));
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "PTY helper exited",
                ));
            }
            HelperMessage::Input { .. }
            | HelperMessage::Resize { .. }
            | HelperMessage::Shutdown => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected helper response frame",
                ));
            }
        }
    }
    Ok(produced)
}

/// Faults the session and releases all pending receipts after a transport error.
pub(super) fn mark_faulted(
    published: &PublishedState,
    credit: &CreditLedger,
    pending: &mut VecDeque<PendingWrite>,
    helper_pending: &mut HashMap<u64, (usize, Arc<WriteReceipt>)>,
) {
    for write in pending.drain(..) {
        write.receipt.fail();
    }
    for (_, (_, receipt)) in helper_pending.drain() {
        receipt.fail();
    }
    credit.fail();
    published.transition(TerminalSessionState::Faulted);
}

/// Publishes one immutable delta with a single coalesced rising-edge wake latch.
///
/// When an internal event hook is attached (such as `TerminalSessionManager`), only the hook
/// is invoked so the UI is never woken twice for the same delta.
pub(super) fn publish(
    delta: GridDelta,
    published: &PublishedState,
    wake: &Arc<dyn Fn() + Send + Sync>,
) {
    let mut mailbox = lock_recover(&published.latest);
    *mailbox = Some(delta);
    let notify = !published
        .wake_pending
        .swap(true, std::sync::atomic::Ordering::AcqRel);
    drop(mailbox);
    published.ready.notify_all();
    if notify {
        published
            .notification_count
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if published.has_event_hook() {
            published.emit(TerminalSessionEvent::DeltaPublished);
        } else {
            wake();
        }
    }
}

pub(super) struct ParserTarget<'a> {
    pub(super) parser: &'a mut VtParser,
    pub(super) sink: &'a mut TermGrid,
}

impl Utf8Output for ParserTarget<'_> {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, self.sink);
    }

    fn scalar(&mut self, value: char) {
        self.parser.feed_char(value, self.sink);
    }
}

pub(super) fn helper_io_error(error: crate::helper::HelperError) -> io::Error {
    io::Error::other(error)
}

pub(super) fn lock_recover<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
