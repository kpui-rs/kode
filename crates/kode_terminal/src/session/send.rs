// @author kongweiguang
#![deny(unsafe_code)]

//! Command queuing, write credit accounting, and chunked paste acknowledgement paths.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TrySendError;

use super::credit::{WriteReceipt, lock_recover};
use super::worker::WorkerCommand;
use super::{CancellationToken, TerminalCommand, TerminalSession, WriteReport};

const COMMAND_BYTE_LIMIT: usize = 64 * 1024;

impl TerminalSession {
    /// Tries to queue one command without waiting for worker capacity.
    pub fn send(&self, command: TerminalCommand) -> io::Result<()> {
        match command {
            TerminalCommand::WriteBytes(bytes) => self.feed_bytes(&bytes),
            TerminalCommand::Resize { cols, rows } => self.resize(cols, rows),
            TerminalCommand::RequestFullSync => self.request_full_sync(),
            TerminalCommand::Shutdown => self.shutdown(),
        }
    }

    /// Queues one input chunk without waiting for transport or command-queue capacity.
    pub fn feed_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > COMMAND_BYTE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal write exceeds 64 KiB; use write_paste_chunked",
            ));
        }
        if bytes.is_empty() {
            return Ok(());
        }
        self.inner.credit.reserve(bytes.len(), false, None)?;
        let receipt = Arc::new(WriteReceipt::default());
        let command = WorkerCommand::Write {
            sequence: self.next_sequence(),
            bytes: bytes.to_vec(),
            receipt,
        };
        match self.inner.sender.try_send(command) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.inner.credit.rollback_reservation(bytes.len());
                Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "terminal command queue is full",
                ))
            }
            Err(TrySendError::Disconnected(_)) => {
                self.inner.credit.rollback_reservation(bytes.len());
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "terminal worker exited",
                ))
            }
        }
    }

    /// Sends a paste in bounded chunks and waits for explicit transport acknowledgements.
    pub fn write_paste_chunked(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> WriteReport {
        self.write_paste_observed(bytes, cancellation, |_| {})
    }

    /// Feeds one paste while reporting optimistic queue progress and awaiting every chunk ack.
    pub(super) fn write_paste_observed(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
        mut on_queued: impl FnMut(usize),
    ) -> WriteReport {
        let _paste = lock_recover(&self.inner.paste_lock);
        let mut receipts = Vec::<(Arc<WriteReceipt>, usize)>::new();
        let mut queued = 0;
        let mut queue_failed = false;
        while queued < bytes.len() && !cancellation.is_cancelled() {
            let count = (bytes.len() - queued).min(COMMAND_BYTE_LIMIT);
            if self
                .inner
                .credit
                .reserve(count, true, Some(cancellation))
                .is_err()
            {
                break;
            }
            let receipt = Arc::new(WriteReceipt::default());
            let command = WorkerCommand::Write {
                sequence: self.next_sequence(),
                bytes: bytes[queued..queued + count].to_vec(),
                receipt: Arc::clone(&receipt),
            };
            let mut command = command;
            loop {
                match self.inner.sender.try_send(command) {
                    Ok(()) => {
                        receipts.push((receipt, count));
                        queued += count;
                        on_queued(queued);
                        break;
                    }
                    Err(TrySendError::Full(returned)) if !cancellation.is_cancelled() => {
                        command = returned;
                        self.inner.credit.wait_for_credit(cancellation);
                    }
                    Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                        self.inner.credit.rollback_reservation(count);
                        queue_failed = true;
                        break;
                    }
                }
            }
            if queue_failed || self.inner.credit.terminal_faulted() {
                break;
            }
        }
        let mut acked = 0;
        for (receipt, count) in receipts {
            let (chunk_acked, _) = receipt.wait_complete(count, &self.inner.credit);
            acked += chunk_acked;
        }
        WriteReport {
            queued_bytes: queued,
            acked_bytes: acked,
            cancelled_bytes: bytes.len().saturating_sub(queued),
            failed_bytes: queued.saturating_sub(acked),
        }
    }

    /// Queues a debounced terminal resize.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.send_control(WorkerCommand::Resize { cols, rows })
    }

    /// Requests a complete screen repaint at the next frame boundary.
    pub fn request_full_sync(&self) -> io::Result<()> {
        self.send_control(WorkerCommand::RequestFullSync)
    }

    /// Allocates the next monotonic write sequence number for queued chunks.
    fn next_sequence(&self) -> u64 {
        self.inner.next_sequence.fetch_add(1, Ordering::AcqRel)
    }

    /// Queues one control command while mapping queue and worker failures to I/O errors.
    fn send_control(&self, command: WorkerCommand) -> io::Result<()> {
        if self.inner.stopped.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal session is stopped",
            ));
        }
        self.inner
            .sender
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "terminal command queue is full")
                }
                TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "terminal worker exited")
                }
            })
    }
}
