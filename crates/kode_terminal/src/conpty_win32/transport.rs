// @author kongweiguang
#![deny(unsafe_code)]

//! Safe `PtyTransport` adapter forwarding trait calls to the platform `ConPty` implementation.

use super::ConPty;
use std::io;
use std::sync::Arc;

impl crate::PtyTransport for ConPty {
    /// Adapts the non-blocking drained read to the worker transport contract.
    fn read_output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.try_read(buffer)
    }

    /// Adapts background-queued writes to the worker transport contract.
    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write_bytes(bytes)
    }

    /// Resizes the existing ConPTY handle.
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        Self::resize(self, cols, rows)
    }

    /// Shuts down the ConPTY handle and terminates its job object off the caller thread.
    fn shutdown(&mut self) -> io::Result<()> {
        Self::shutdown(self)
    }

    /// Hooks the blocking reader, writer, and exit threads into the worker inbox.
    fn register_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> bool {
        Self::register_wake(self, wake)
    }

    /// Reports whether unread bytes remain in the background output queue.
    fn has_pending_output(&self) -> bool {
        Self::has_pending_output(self)
    }

    /// Reports whether the pipe hit EOF or the child exited with no unread output remaining.
    fn is_eof(&self) -> bool {
        Self::is_eof(self)
    }

    /// Returns the on-demand Job Object child-process probe.
    fn foreground_child_probe(&self) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
        Self::foreground_child_probe(self)
    }
}
