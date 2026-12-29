// @author kongweiguang

//! Unsupported-host stub for the Windows ConPTY transport.

use std::io;
use std::path::Path;

/// Placeholder handle returned on hosts without native Windows ConPTY support.
#[derive(Debug)]
pub struct ConPty;

impl ConPty {
    /// Reports that native ConPTY is only available on Windows.
    pub fn spawn(_command: &str, _cols: u16, _rows: u16) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Reports that native ConPTY is only available on Windows.
    pub fn spawn_in(
        command: &str,
        cols: u16,
        rows: u16,
        _working_dir: Option<&Path>,
    ) -> io::Result<Self> {
        Self::spawn(command, cols, rows)
    }

    /// Reports that native ConPTY is only available on Windows.
    pub fn spawn_in_with_env(
        command: &str,
        cols: u16,
        rows: u16,
        working_dir: Option<&Path>,
        _env: &[(String, String)],
    ) -> io::Result<Self> {
        Self::spawn_in(command, cols, rows, working_dir)
    }

    /// Returns no output on unsupported hosts.
    pub fn try_read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    /// Reports that native input is unsupported on this host.
    pub fn write_bytes(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Reports that native resize is unsupported on this host.
    pub fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Completes an empty shutdown on unsupported hosts.
    pub fn shutdown(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Reports that event-driven wake hooks are unavailable on unsupported hosts.
    pub fn register_wake(&mut self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> bool {
        false
    }

    /// Reports no buffered output on unsupported hosts.
    pub fn has_pending_output(&self) -> bool {
        false
    }

    /// Reports EOF on unsupported hosts.
    pub fn is_eof(&self) -> bool {
        true
    }

    /// Reports no foreground child process on unsupported hosts.
    pub fn has_foreground_child(&self) -> bool {
        false
    }

    /// Returns no foreground-child probe on unsupported hosts.
    pub fn foreground_child_probe(&self) -> Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>> {
        None
    }
}
