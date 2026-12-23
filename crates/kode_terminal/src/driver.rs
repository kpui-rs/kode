// @author kongweiguang

//! KPUI component adapter for terminal sessions and revision-safe immutable deltas.

use crate::session::TerminalSession;
use crate::vt_parser::sanitize_osc_link;
use crate::{GridDelta, TERM_ATTR_WIDE_SPACER, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::kernel::{
    ComponentDriver, ComponentError, MountCtx, PropsChangeOutcome, ReadCtx, SlotWriter, StoreState,
    Tx, UnmountCtx,
};
use kpui::types::NodeKey;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Terminal viewport dimensions passed by the owning panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalProps {
    cols: u16,
    rows: u16,
}

impl TerminalProps {
    /// Constructs positive terminal dimensions.
    #[must_use]
    pub const fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: if cols == 0 { 1 } else { cols },
            rows: if rows == 0 { 1 } else { rows },
        }
    }

    /// Returns the requested terminal width.
    #[must_use]
    pub const fn cols(self) -> u16 {
        self.cols
    }

    /// Returns the requested terminal height.
    #[must_use]
    pub const fn rows(self) -> u16 {
        self.rows
    }
}

/// Driver messages that cross the framework's typed component boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalMsg {
    /// Reads and applies the latest worker publication.
    Poll,
    /// Sends input to the terminal worker.
    WriteBytes(Vec<u8>),
    /// Resizes the terminal viewport.
    Resize { cols: u16, rows: u16 },
    /// Shuts down the terminal worker.
    Shutdown,
}

/// UI-owned state containing only immutable worker publications and a session handle.
#[derive(Debug)]
pub struct TerminalViewState {
    session: TerminalSession,
    revision: TerminalRevision,
    meta: Option<TerminalSnapshotMeta>,
    latest_delta: Option<GridDelta>,
    needs_full_sync: bool,
}

impl TerminalViewState {
    fn new(session: TerminalSession) -> Self {
        Self {
            session,
            revision: TerminalRevision::INITIAL,
            meta: None,
            latest_delta: None,
            needs_full_sync: false,
        }
    }

    /// Returns the last successfully applied terminal revision.
    #[must_use]
    pub const fn revision(&self) -> TerminalRevision {
        self.revision
    }

    /// Returns the latest immutable snapshot metadata, if the worker has published one.
    #[must_use]
    pub const fn meta(&self) -> Option<TerminalSnapshotMeta> {
        self.meta
    }

    /// Reports whether the view is waiting for a full repaint after a revision gap.
    #[must_use]
    pub const fn needs_full_sync(&self) -> bool {
        self.needs_full_sync
    }

    /// Returns the immutable delta currently used by the driver to emit visible rows.
    #[must_use]
    pub fn latest_delta(&self) -> Option<&GridDelta> {
        self.latest_delta.as_ref()
    }

    fn poll(&mut self) {
        let Some(delta) = self.session.take_delta() else {
            return;
        };
        if !delta.is_full_repaint() && delta.base_revision() != self.revision {
            self.needs_full_sync = true;
            let _ = self.session.request_full_sync();
            return;
        }
        self.revision = delta.target_revision();
        self.meta = Some(*delta.meta());
        self.latest_delta = Some(delta);
        self.needs_full_sync = false;
    }
}

/// Rollback checkpoint for terminal view metadata and the shared worker handle.
#[derive(Clone, Debug)]
pub struct TerminalCheckpoint {
    session: TerminalSession,
    revision: TerminalRevision,
    meta: Option<TerminalSnapshotMeta>,
    latest_delta: Option<GridDelta>,
    needs_full_sync: bool,
}

impl StoreState for TerminalViewState {
    type Checkpoint = TerminalCheckpoint;

    fn checkpoint(&self) -> Self::Checkpoint {
        TerminalCheckpoint {
            session: self.session.clone(),
            revision: self.revision,
            meta: self.meta,
            latest_delta: self.latest_delta.clone(),
            needs_full_sync: self.needs_full_sync,
        }
    }

    fn rollback(&mut self, checkpoint: Self::Checkpoint) {
        self.session = checkpoint.session;
        self.revision = checkpoint.revision;
        self.meta = checkpoint.meta;
        self.latest_delta = checkpoint.latest_delta;
        self.needs_full_sync = checkpoint.needs_full_sync;
    }

    fn reconstruct(checkpoint: &Self::Checkpoint) -> Self {
        Self {
            session: checkpoint.session.clone(),
            revision: checkpoint.revision,
            meta: checkpoint.meta,
            latest_delta: checkpoint.latest_delta.clone(),
            needs_full_sync: checkpoint.needs_full_sync,
        }
    }
}

/// Typed terminal panel driver with clean worker teardown.
#[derive(Debug)]
pub struct TerminalDriver;

impl ComponentDriver for TerminalDriver {
    type Props = TerminalProps;
    type State = TerminalViewState;
    type Msg = TerminalMsg;

    fn mount(props: &Self::Props, _cx: &mut MountCtx) -> Result<Self::State, ComponentError> {
        let session = TerminalSession::new(props.cols, props.rows, Arc::new(|| {}));
        Ok(TerminalViewState::new(session))
    }

    fn on_props_changed(
        state: &mut Self::State,
        _old_props: &Self::Props,
        new_props: &Self::Props,
        _tx: &mut Tx,
    ) -> Result<PropsChangeOutcome, ComponentError> {
        let _ = state.session.resize(new_props.cols, new_props.rows);
        Ok(PropsChangeOutcome::KeepCurrentChunk)
    }

    fn update(
        state: &mut Self::State,
        _props: &Self::Props,
        msg: Self::Msg,
        _tx: &mut Tx,
    ) -> Result<(), ComponentError> {
        match msg {
            TerminalMsg::Poll => state.poll(),
            TerminalMsg::WriteBytes(bytes) => {
                let _ = state.session.feed_bytes(&bytes);
            }
            TerminalMsg::Resize { cols, rows } => {
                let _ = state.session.resize(cols, rows);
            }
            TerminalMsg::Shutdown => {
                let _ = state.session.shutdown();
            }
        }
        Ok(())
    }

    fn emit(state: &Self::State, _props: &Self::Props, _cx: &ReadCtx, ui: &mut SlotWriter) {
        let summary = state.meta.map_or_else(
            || "Terminal starting".to_owned(),
            |meta| {
                format!(
                    "Terminal {}×{} · revision {}",
                    meta.cols(),
                    meta.rows(),
                    meta.revision().raw()
                )
            },
        );
        ui.text(NodeKey::from_str("terminal/summary"), &summary);
        if let Some(delta) = &state.latest_delta {
            for (slot, row) in delta.dirty_rows().iter().copied().enumerate() {
                let Some(cells) = delta.dirty_row_cells(slot) else {
                    continue;
                };
                let text = row_text(cells);
                ui.text(
                    NodeKey::from_str("terminal/row").child(u64::from(row)),
                    &text,
                );
            }
        }
    }

    fn unmount(state: Self::State, _cx: &mut UnmountCtx) {
        let _ = state.session.shutdown();
    }
}

/// Returns a sanitized link target suitable for an application-owned opener.
#[must_use]
pub fn open_link(target: &str) -> Option<String> {
    sanitize_osc_link(target)
}

fn row_text(cells: &[TermCell]) -> String {
    let mut text = String::with_capacity(cells.len());
    for cell in cells {
        if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
            continue;
        }
        if cell.scalar_or_cluster_id & 0x8000_0000 != 0 {
            text.push('\u{fffd}');
        } else {
            text.push(char::from_u32(cell.scalar_or_cluster_id).unwrap_or('\u{fffd}'));
        }
    }
    text
}
