// @author kongweiguang

//! Worker transport backend construction across loopback, ConPTY, helper, and process PTYs.

use super::transport::helper_io_error;
use super::types::TransportSpec;
use crate::ConPty;
use crate::PtyTransport;
use crate::helper::PtyHelperClient;
use std::io;
use std::path::Path;
#[cfg(test)]
use std::time::Duration;

/// Concrete backend owned by the worker thread for the lifetime of one session.
#[derive(Debug)]
pub(super) enum WorkerBackend {
    Loopback,
    Pty(Box<dyn PtyTransport>),
    Helper(PtyHelperClient),
    #[cfg(test)]
    LoopbackDelayed(Duration),
}

/// Builds the transport backend selected by `transport` at `cols` x `rows`.
pub(super) fn create_backend(
    transport: TransportSpec,
    cols: u16,
    rows: u16,
) -> io::Result<WorkerBackend> {
    match transport {
        TransportSpec::Loopback => Ok(WorkerBackend::Loopback),
        #[cfg(test)]
        TransportSpec::LoopbackDelayed(delay) => Ok(WorkerBackend::LoopbackDelayed(delay)),
        TransportSpec::ConPty {
            command,
            working_dir,
            env,
        } => ConPty::spawn_in_with_env(&command, cols, rows, working_dir.as_deref(), &env)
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
