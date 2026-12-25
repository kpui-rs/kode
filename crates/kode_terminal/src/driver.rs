// @author kongweiguang

//! Retained terminal screen driver with immutable worker publications and selectable PTY transport.

use crate::session::TerminalSession;
use crate::vt_parser::sanitize_osc_link;
use crate::{GridDelta, TERM_ATTR_WIDE_SPACER, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::kernel::{
    ComponentDriver, ComponentError, MountCtx, PropsChangeOutcome, ReadCtx, SlotWriter, StoreState,
    Tx, UnmountCtx,
};
use kpui::types::NodeKey;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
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

/// Transport selected when constructing a terminal view outside the framework mount hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalTransport {
    /// Deterministic in-memory parser transport for unit tests.
    LoopbackForTests,
    /// Direct native PTY transport.
    ConPty { command: String },
    /// Single-binary helper transport with process-level crash isolation.
    Helper { command: String },
}

impl TerminalTransport {
    /// Pairs this transport specification with an optional initial working directory.
    #[must_use]
    pub fn with_working_dir(self, working_dir: Option<PathBuf>) -> TerminalTransportConfig {
        TerminalTransportConfig {
            transport: self,
            working_dir,
        }
    }
}

/// Transport selection paired with an optional initial working directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalTransportConfig {
    /// Underlying transport variant.
    pub transport: TerminalTransport,
    /// Optional initial working directory for the spawned shell process.
    pub working_dir: Option<PathBuf>,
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

/// UI-owned state containing a complete retained screen and immutable worker metadata.
#[derive(Debug)]
pub struct TerminalViewState {
    session: TerminalSession,
    revision: TerminalRevision,
    meta: Option<TerminalSnapshotMeta>,
    latest_delta: Option<GridDelta>,
    retained_screen: Vec<TermCell>,
    grapheme_text: HashMap<(u32, u16), String>,
    needs_full_sync: bool,
}

impl TerminalViewState {
    fn new(session: TerminalSession) -> Self {
        Self {
            session,
            revision: TerminalRevision::INITIAL,
            meta: None,
            latest_delta: None,
            retained_screen: Vec::new(),
            grapheme_text: HashMap::new(),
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

    /// Returns the immutable delta currently used for revision diagnostics.
    #[must_use]
    pub fn latest_delta(&self) -> Option<&GridDelta> {
        self.latest_delta.as_ref()
    }

    /// Returns the complete retained cell slice for one visible row.
    #[must_use]
    pub fn screen_row(&self, row: u16) -> Option<&[TermCell]> {
        let meta = self.meta?;
        if row >= meta.rows() {
            return None;
        }
        let cols = usize::from(meta.cols());
        let start = usize::from(row).checked_mul(cols)?;
        self.retained_screen.get(start..start + cols)
    }

    /// Returns a retained cell without requiring the worker to republish its row.
    #[must_use]
    pub fn screen_cell(&self, row: u16, col: u16) -> Option<&TermCell> {
        let meta = self.meta?;
        if row >= meta.rows() || col >= meta.cols() {
            return None;
        }
        self.retained_screen
            .get(usize::from(row) * usize::from(meta.cols()) + usize::from(col))
    }

    /// Renders one retained row with complete grapheme sidecar text.
    #[must_use]
    pub fn rendered_row(&self, row: u16) -> Option<String> {
        self.screen_row(row)
            .map(|cells| row_text(cells, &self.grapheme_text))
    }

    fn poll(&mut self) {
        let Some(delta) = self.session.take_delta() else {
            return;
        };
        let dimensions_changed = self.meta.is_some_and(|meta| {
            meta.cols() != delta.meta().cols() || meta.rows() != delta.meta().rows()
        });
        if !delta.is_full_repaint()
            && (delta.base_revision() != self.revision || dimensions_changed)
        {
            self.needs_full_sync = true;
            let _ = self.session.request_full_sync();
            return;
        }
        let cols = usize::from(delta.meta().cols());
        let rows = usize::from(delta.meta().rows());
        if delta.is_full_repaint() {
            self.retained_screen = vec![TermCell::BLANK; cols.saturating_mul(rows)];
            self.grapheme_text.clear();
        }
        for cluster in delta.graphemes() {
            self.grapheme_text.insert(
                (cluster.scalar_or_cluster_id, cluster.generation),
                cluster.text.clone(),
            );
        }
        for (slot, row) in delta.dirty_rows().iter().copied().enumerate() {
            let Some(cells) = delta.dirty_row_cells(slot) else {
                continue;
            };
            let start = usize::from(row).saturating_mul(cols);
            if let Some(destination) = self.retained_screen.get_mut(start..start + cols) {
                destination.copy_from_slice(cells);
            }
        }
        let live_clusters: HashSet<(u32, u16)> = self
            .retained_screen
            .iter()
            .filter(|cell| cell.scalar_or_cluster_id & 0x8000_0000 != 0)
            .map(|cell| (cell.scalar_or_cluster_id, cell.hyperlink_or_cluster_tag))
            .collect();
        self.grapheme_text
            .retain(|identity, _| live_clusters.contains(identity));
        self.revision = delta.target_revision();
        self.meta = Some(*delta.meta());
        self.latest_delta = Some(delta);
        self.needs_full_sync = false;
    }
}

/// Rollback checkpoint for screen content, grapheme sidecars, and the shared worker handle.
#[derive(Clone, Debug)]
pub struct TerminalCheckpoint {
    session: TerminalSession,
    revision: TerminalRevision,
    meta: Option<TerminalSnapshotMeta>,
    latest_delta: Option<GridDelta>,
    retained_screen: Vec<TermCell>,
    grapheme_text: HashMap<(u32, u16), String>,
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
            retained_screen: self.retained_screen.clone(),
            grapheme_text: self.grapheme_text.clone(),
            needs_full_sync: self.needs_full_sync,
        }
    }

    fn rollback(&mut self, checkpoint: Self::Checkpoint) {
        self.session = checkpoint.session;
        self.revision = checkpoint.revision;
        self.meta = checkpoint.meta;
        self.latest_delta = checkpoint.latest_delta;
        self.retained_screen = checkpoint.retained_screen;
        self.grapheme_text = checkpoint.grapheme_text;
        self.needs_full_sync = checkpoint.needs_full_sync;
    }

    fn reconstruct(checkpoint: &Self::Checkpoint) -> Self {
        Self {
            session: checkpoint.session.clone(),
            revision: checkpoint.revision,
            meta: checkpoint.meta,
            latest_delta: checkpoint.latest_delta.clone(),
            retained_screen: checkpoint.retained_screen.clone(),
            grapheme_text: checkpoint.grapheme_text.clone(),
            needs_full_sync: checkpoint.needs_full_sync,
        }
    }
}

/// Typed terminal panel driver with clean worker teardown.
#[derive(Debug)]
pub struct TerminalDriver;

impl TerminalDriver {
    /// Builds a view state with an explicit production or test transport.
    pub fn mount_with_transport(
        props: &TerminalProps,
        transport: TerminalTransport,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<TerminalViewState> {
        Self::mount_with_transport_in(props, transport, None, wake)
    }

    /// Builds a view state from a transport paired with an optional working directory.
    pub fn mount_with_config(
        props: &TerminalProps,
        config: TerminalTransportConfig,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<TerminalViewState> {
        Self::mount_with_transport_in(props, config.transport, config.working_dir, wake)
    }

    /// Builds a view state with an explicit transport and optional initial working directory.
    pub fn mount_with_transport_in(
        props: &TerminalProps,
        transport: TerminalTransport,
        working_dir: Option<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<TerminalViewState> {
        let session = match transport {
            TerminalTransport::LoopbackForTests => {
                TerminalSession::loopback_for_tests(props.cols, props.rows, wake)
            }
            TerminalTransport::ConPty { command } => {
                TerminalSession::spawn_pty_in(command, props.cols, props.rows, working_dir, wake)?
            }
            TerminalTransport::Helper { command } => TerminalSession::spawn_helper_session_in(
                command,
                props.cols,
                props.rows,
                working_dir,
                wake,
            )?,
        };
        Ok(TerminalViewState::new(session))
    }
}

impl ComponentDriver for TerminalDriver {
    type Props = TerminalProps;
    type State = TerminalViewState;
    type Msg = TerminalMsg;

    fn mount(props: &Self::Props, _cx: &mut MountCtx) -> Result<Self::State, ComponentError> {
        #[cfg(test)]
        let session = TerminalSession::loopback_for_tests(props.cols, props.rows, Arc::new(|| {}));
        #[cfg(not(test))]
        let session = TerminalSession::spawn_helper_session(
            "cmd.exe",
            props.cols,
            props.rows,
            Arc::new(|| {}),
        )
        .map_err(|_| ComponentError::MountFailed("PTY helper failed to start"))?;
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
        if let Some(meta) = state.meta {
            for row in 0..meta.rows() {
                if let Some(text) = state.rendered_row(row) {
                    ui.text(
                        NodeKey::from_str("terminal/row").child(u64::from(row)),
                        &text,
                    );
                }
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

fn row_text(cells: &[TermCell], graphemes: &HashMap<(u32, u16), String>) -> String {
    let mut text = String::with_capacity(cells.len());
    for cell in cells {
        if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
            continue;
        }
        if cell.scalar_or_cluster_id & 0x8000_0000 != 0 {
            if let Some(cluster) =
                graphemes.get(&(cell.scalar_or_cluster_id, cell.hyperlink_or_cluster_tag))
            {
                text.push_str(cluster);
            }
        } else if let Some(value) = char::from_u32(cell.scalar_or_cluster_id) {
            text.push(value);
        }
    }
    text
}
