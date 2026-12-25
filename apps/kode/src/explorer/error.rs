// @author kongweiguang

//! Error type for asynchronous Explorer controller operations.

use std::io;

use kode_core::workspace::{QuickOpenError, WorkspaceError};

/// Explorer lifecycle or asynchronous expansion failure.
#[derive(Debug)]
pub enum ExplorerError {
    /// An operation was requested after unmount.
    Unmounted,
    /// The directory worker could not be started.
    ThreadSpawn(io::Error),
    /// Workspace preparation or projection update failed.
    Workspace(WorkspaceError),
    /// Quick-open index rebuild exceeded its compact offset domain.
    QuickOpen(QuickOpenError),
    /// A directory worker panicked before returning its prepared result.
    WorkerPanicked,
}

impl std::fmt::Display for ExplorerError {
    /// Formats an explorer controller failure.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unmounted => f.write_str("explorer controller is unmounted"),
            Self::ThreadSpawn(error) => write!(f, "directory worker could not start: {error}"),
            Self::Workspace(error) => write!(f, "workspace projection failed: {error}"),
            Self::QuickOpen(error) => write!(f, "quick-open index rebuild failed: {error}"),
            Self::WorkerPanicked => f.write_str("directory worker panicked"),
        }
    }
}

impl std::error::Error for ExplorerError {}

impl From<WorkspaceError> for ExplorerError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

impl From<QuickOpenError> for ExplorerError {
    fn from(error: QuickOpenError) -> Self {
        Self::QuickOpen(error)
    }
}
