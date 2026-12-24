// @author kongweiguang

//! Explicit terminal session slot backed by the typed terminal component driver.

use std::sync::Arc;

use kode_terminal::driver::{TerminalDriver, TerminalProps, TerminalTransport, TerminalViewState};

/// Holds the driver identity and optional owned session state for one persistent terminal panel.
#[derive(Debug)]
pub(crate) struct TerminalSlot {
    _driver: TerminalDriver,
    pub(crate) state: Option<TerminalViewState>,
}

impl TerminalSlot {
    /// Starts with the panel present and its process-backed session closed until requested.
    pub(crate) const fn new() -> Self {
        Self {
            _driver: TerminalDriver,
            state: None,
        }
    }

    /// Creates a helper-backed session and keeps its state in the stable panel slot.
    pub(crate) fn open(&mut self, transport: TerminalTransport) -> Result<(), String> {
        if self.state.is_some() {
            return Ok(());
        }
        let props = TerminalProps::new(80, 24);
        let state = TerminalDriver::mount_with_transport(&props, transport, Arc::new(|| {}))
            .map_err(|error| format!("terminal helper session failed to start: {error}"))?;
        self.state = Some(state);
        Ok(())
    }

    /// Drops the slot's owner so the terminal session performs its normal worker teardown.
    pub(crate) fn close(&mut self) {
        self.state = None;
    }

    /// Reports whether a live driver state is mounted for the panel.
    pub(crate) const fn is_open(&self) -> bool {
        self.state.is_some()
    }
}
