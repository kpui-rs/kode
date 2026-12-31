// @author kongweiguang

#![deny(unsafe_code)]

//! Windows native `ConPTY` pseudo-terminal model, exact 16-byte fixed character grid, and frame-paced immutable delta snapshot contract.
//!
//! Concurrency ownership and anti-flood design (Worker-Owned Grid + Frame-Paced Immutable Delta Publication):
//! 1. **Background PTY I/O worker exclusively owns the mutable grid**: partial `UTF-8` decoding, VT escape state machine, and mutable ring scrollback live privately on the worker thread,
//!    with **zero shared mutable grid locks** between the UI thread and worker thread;
//! 2. **Frame-paced immutable `GridDelta` publication**: during `100 MiB/s` log bursts, the worker overwrites dirty rows locally at full speed
//!    and publishes an immutable `GridDelta` plus `TerminalSnapshotMeta` carrying a monotonic `TerminalRevision` to the UI mailbox at most once per display frame (`4.16 ms` / `8.33 ms`);
//! 3. **16-byte aligned `TermCell`**: separate 32-bit `RGBA8` foreground/background colors, 16-bit glyph and wide-char continuation flags, and a 16-bit `OSC-8` hyperlink / grapheme-cluster generation tag,
//!    with zero implicit padding and natural 128-bit SIMD copy alignment.

pub mod conpty_win32;
mod delta_scrollback;
pub mod driver;
pub mod grid;
pub mod helper;
pub mod links;
pub mod manager;
pub mod pty_unix;
pub mod selection;
pub mod session;
pub mod shell;
pub mod utf8_stream;
pub mod vt_parser;

pub use conpty_win32::{ConPty, ConPtyError};
pub use delta_scrollback::MAX_DELTA_SCROLLBACK_ROWS;
pub use driver::{TerminalDriver, TerminalProps, TerminalTransportConfig, TerminalViewState};
pub use grid::{
    CommandBlock, CommandBlockTracker, DEFAULT_CHUNK_ROWS, MAX_SCROLLBACK_LINES,
    MIN_DURATION_BADGE_MS, MIN_FOLDABLE_OUTPUT_LINES, MIN_SCROLLBACK_LINES, ScrollbackBudget,
    ScrollbackPolicy, TermGrid, global_scrollback_budget,
};
pub use helper::{HelperError, HelperMessage, PtyHelperClient, maybe_run_pty_helper_from_args};
pub use links::{MAX_LINK_SCAN_BYTES, MAX_LINKS_PER_LINE, TerminalLink, TerminalLinkKind, detect_terminal_links, terminal_link_at_byte};
pub use manager::*;
#[cfg(unix)]
pub use pty_unix::UnixPty;
pub use pty_unix::UnixPtyError;
pub use selection::{BRACKETED_PASTE_END, BRACKETED_PASTE_START, TerminalPos, TerminalSelection, ViewportScrollState, encode_paste, extract_selection_text, is_terminal_word_delimiter, line_selection_span, word_selection_span};
pub use session::{CancellationToken, TerminalCommand, TerminalSession, TerminalSessionState, WRITE_CREDIT_BYTES, WriteReport};
pub use shell::{detect_available_shells, resolve_working_dir};
pub use utf8_stream::{Utf8Output, Utf8StreamDecoder};
pub use vt_parser::{MAX_OSC_TITLE_CHARS, Osc133Event, VtParser, VtSink, sanitize_osc_link, sanitize_osc_title};

/// Minimal blocking-free operations required by the terminal worker.
pub trait PtyTransport: core::fmt::Debug + Send {
    /// Reads currently available output without waiting for more bytes.
    fn read_output(&mut self, buffer: &mut [u8]) -> std::io::Result<usize>;
    /// Writes a bounded input prefix and reports the number of accepted bytes.
    fn write_input(&mut self, bytes: &[u8]) -> std::io::Result<usize>;
    /// Resizes the terminal grid to the requested dimensions.
    fn resize(&mut self, cols: u16, rows: u16) -> std::io::Result<()>;
    /// Closes native handles and reaps the child process when one exists.
    fn shutdown(&mut self) -> std::io::Result<()>;
    /// Installs an event-driven wake hook; returning `true` enables zero-timer idle blocking.
    fn register_wake(&mut self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> bool {
        false
    }
    /// Reports whether unread output remains after a bounded read pass.
    fn has_pending_output(&self) -> bool {
        false
    }
    /// Reports whether the transport hit EOF or child exit with no queued output left.
    fn is_eof(&self) -> bool {
        false
    }
    /// Returns an on-demand foreground child-process probe when supported.
    fn foreground_child_probe(&self) -> Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>> {
        None
    }
}

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod tests_scrollback;
#[cfg(test)]
#[path = "tests/fuzz_vt.rs"]
mod fuzz_vt_tests;

/// Terminal cell visual/wide-character attribute flag: bold.
pub const TERM_ATTR_BOLD: u16 = 1 << 0;
/// Terminal cell visual/wide-character attribute flag: italic.
pub const TERM_ATTR_ITALIC: u16 = 1 << 1;
/// Terminal cell visual/wide-character attribute flag: underline.
pub const TERM_ATTR_UNDERLINE: u16 = 1 << 2;
/// Terminal cell visual/wide-character attribute flag: inverse foreground/background colors.
pub const TERM_ATTR_INVERSE: u16 = 1 << 3;
/// Terminal cell wide-character flag: leading left cell of a double-width character (e.g., CJK / Emoji).
pub const TERM_ATTR_WIDE_LEAD: u16 = 1 << 4;
/// Terminal cell wide-character flag: trailing right spacer cell of a double-width character.
pub const TERM_ATTR_WIDE_SPACER: u16 = 1 << 5;

/// Single terminal character grid slot (exact 16 bytes, zero implicit padding).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermCell {
    /// Unicode scalar value, or high-bit-tagged interned combining grapheme-cluster table ID.
    pub scalar_or_cluster_id: u32,
    /// Resolved foreground `RGBA8` color (unpremultiplied packed `sRGB`).
    pub fg_rgba: u32,
    /// Resolved background `RGBA8` color (dedicated 32-bit field prevents 24-bit `TrueColor` backgrounds from contending with attribute bits).
    pub bg_rgba: u32,
    /// Glyph style and wide-character lead/spacer bitmask (see `TERM_ATTR_*` constants).
    pub attr_flags: u16,
    /// `OSC-8` hyperlink slot index or grapheme-cluster generation tag (`0` means no external table reference).
    pub hyperlink_or_cluster_tag: u16,
}

const _: () = assert!(size_of::<TermCell>() == 16);

impl Default for TermCell {
    fn default() -> Self {
        Self::BLANK
    }
}

impl TermCell {
    /// Default blank space cell constant (transparent background, off-white foreground, no attributes).
    pub const BLANK: Self = Self {
        scalar_or_cluster_id: b' ' as u32,
        fg_rgba: 0xE6EA_F2FF,
        bg_rgba: 0x0000_0000,
        attr_flags: 0,
        hyperlink_or_cluster_tag: 0,
    };

    /// Constructs a regular single-column terminal cell from a Unicode character and foreground/background `RGBA8` colors.
    #[must_use]
    pub const fn from_char(ch: char, fg_rgba: u32, bg_rgba: u32, attr_flags: u16) -> Self {
        Self {
            scalar_or_cluster_id: ch as u32,
            fg_rgba,
            bg_rgba,
            attr_flags,
            hyperlink_or_cluster_tag: 0,
        }
    }
}

/// Monotonically increasing 64-bit terminal grid snapshot revision (advanced solely by the PTY worker so the UI can detect skipped frames).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerminalRevision(u64);

impl TerminalRevision {
    /// Initial revision when a terminal session starts.
    pub const INITIAL: Self = Self(0);

    /// Constructs a terminal revision from a raw 64-bit sequence number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit revision number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Advances monotonically to the next frame revision; returns `None` at `u64::MAX` to prevent wrap-around.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next_rev) => Some(Self(next_rev)),
            None => None,
        }
    }
}

/// Immutable metadata snapshot for terminal viewport geometry, cursor coordinates, and screen mode (Seam Snapshot pattern: private fields + by-value builders).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSnapshotMeta {
    revision: TerminalRevision,
    cols: u16,
    rows: u16,
    cursor_col: u16,
    cursor_row: u16,
    scrollback_lines: u32,
    alternate_screen: bool,
    bracketed_paste: bool,
}

impl TerminalSnapshotMeta {
    /// Constructs a terminal metadata snapshot for the given revision and grid dimensions (clamps `cols` and `rows` to at least `1`).
    #[must_use]
    pub const fn new(revision: TerminalRevision, cols: u16, rows: u16) -> Self {
        let safe_cols = if cols == 0 { 1 } else { cols };
        let safe_rows = if rows == 0 { 1 } else { rows };
        Self {
            revision,
            cols: safe_cols,
            rows: safe_rows,
            cursor_col: 0,
            cursor_row: 0,
            scrollback_lines: 0,
            alternate_screen: false,
            bracketed_paste: false,
        }
    }

    /// Sets the visible-grid cursor `(col, row)` coordinates by value (clamped to valid dimensions).
    #[must_use]
    pub const fn with_cursor(mut self, col: u16, row: u16) -> Self {
        let max_col = self.cols - 1;
        let max_row = self.rows - 1;
        self.cursor_col = if col > max_col { max_col } else { col };
        self.cursor_row = if row > max_row { max_row } else { row };
        self
    }

    /// Records the number of lines accumulated in the ring scrollback buffer by value.
    #[must_use]
    pub const fn with_scrollback_lines(mut self, lines: u32) -> Self {
        self.scrollback_lines = lines;
        self
    }

    /// Marks by value whether the alternate screen buffer (used by fullscreen TUI apps) is active.
    #[must_use]
    pub const fn with_alternate_screen(mut self, active: bool) -> Self {
        self.alternate_screen = active;
        self
    }

    /// Marks by value whether `DEC ?2004h` bracketed-paste framing is active.
    #[must_use]
    pub const fn with_bracketed_paste(mut self, active: bool) -> Self {
        self.bracketed_paste = active;
        self
    }

    /// Returns the `TerminalRevision` for this snapshot.
    #[must_use]
    pub const fn revision(&self) -> TerminalRevision {
        self.revision
    }

    /// Returns the visible terminal grid column count.
    #[must_use]
    pub const fn cols(&self) -> u16 {
        self.cols
    }

    /// Returns the visible terminal grid row count.
    #[must_use]
    pub const fn rows(&self) -> u16 {
        self.rows
    }

    /// Returns the cursor column index (`0..cols`).
    #[must_use]
    pub const fn cursor_col(&self) -> u16 {
        self.cursor_col
    }

    /// Returns the cursor row index (`0..rows`).
    #[must_use]
    pub const fn cursor_row(&self) -> u16 {
        self.cursor_row
    }

    /// Returns the total scrollback history line count.
    #[must_use]
    pub const fn scrollback_lines(&self) -> u32 {
        self.scrollback_lines
    }

    /// Returns `true` if alternate screen mode is active.
    #[must_use]
    pub const fn is_alternate_screen(&self) -> bool {
        self.alternate_screen
    }

    /// Returns `true` if `DEC ?2004h` bracketed-paste mode is active on the terminal grid.
    #[must_use]
    pub const fn is_bracketed_paste(&self) -> bool {
        self.bracketed_paste
    }
}

/// Immutable sidecar text for a grapheme cluster referenced by `TermCell`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphemeClusterSnapshot {
    /// High-bit-tagged interned cluster identifier stored in the cell.
    pub scalar_or_cluster_id: u32,
    /// Generation tag preventing stale cell references from resolving to recycled text.
    pub generation: u16,
    /// Complete Unicode grapheme cluster rendered for the cell.
    pub text: String,
}

/// One `OSC 133` shell-integration event captured on a worker grid with screen row and monotonic timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Osc133Record {
    /// Parsed `OSC 133` event (`A`/`B`/`C`/`D[;exit]`).
    pub event: Osc133Event,
    /// Zero-based visible viewport row where the cursor sat when the marker arrived.
    pub screen_row: u16,
    /// Monotonic elapsed milliseconds when the marker was observed.
    pub timestamp_ms: u64,
}

/// Immutable grid delta published per frame from the PTY worker to the UI thread (packs dirty rows contiguously with zero per-row `Vec` allocations).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridDelta {
    base_revision: TerminalRevision,
    meta: TerminalSnapshotMeta,
    dirty_rows: Vec<u16>,
    packed_cells: Vec<TermCell>,
    graphemes: Vec<GraphemeClusterSnapshot>,
    osc_133_events: Vec<Osc133Record>,
    scrollback_start: u32,
    scrollback_snapshot: bool,
    scrollback_cells: Vec<TermCell>,
    full_repaint: bool,
}

impl GridDelta {
    /// Creates a frame-level grid delta advancing from `base_revision` to `meta.revision()`.
    #[must_use]
    pub const fn new(base_revision: TerminalRevision, meta: TerminalSnapshotMeta) -> Self {
        Self {
            base_revision,
            meta,
            dirty_rows: Vec::new(),
            packed_cells: Vec::new(),
            graphemes: Vec::new(),
            osc_133_events: Vec::new(),
            scrollback_start: 0,
            scrollback_snapshot: false,
            scrollback_cells: Vec::new(),
            full_repaint: false,
        }
    }

    /// Marks whether this delta requires a full viewport repaint due to resize, alternate-screen switch, or full-screen scroll.
    #[must_use]
    pub const fn with_full_repaint(mut self, full_repaint: bool) -> Self {
        self.full_repaint = full_repaint;
        self
    }

    /// Appends one immutable dirty row snapshot; returns `false` if `row_index >= meta.rows()` or `row_cells.len() != meta.cols()`.
    pub fn push_dirty_row(&mut self, row_index: u16, row_cells: &[TermCell]) -> bool {
        let expected_cols = usize::from(self.meta.cols());
        if row_index >= self.meta.rows() || row_cells.len() != expected_cols {
            return false;
        }
        self.dirty_rows.push(row_index);
        self.packed_cells.extend_from_slice(row_cells);
        true
    }

    /// Adds sidecar text for a cluster unless this cell identity is already present.
    pub fn push_grapheme(&mut self, snapshot: GraphemeClusterSnapshot) {
        if !self.graphemes.iter().any(|current| {
            current.scalar_or_cluster_id == snapshot.scalar_or_cluster_id
                && current.generation == snapshot.generation
        }) {
            self.graphemes.push(snapshot);
        }
    }

    /// Resolves a high-bit-tagged grapheme cell from this immutable delta.
    #[must_use]
    pub fn grapheme_text(&self, cell: &TermCell) -> Option<&str> {
        if cell.scalar_or_cluster_id & 0x8000_0000 == 0 {
            return None;
        }
        self.graphemes
            .iter()
            .find(|snapshot| {
                snapshot.scalar_or_cluster_id == cell.scalar_or_cluster_id
                    && snapshot.generation == cell.hyperlink_or_cluster_tag
            })
            .map(|snapshot| snapshot.text.as_str())
    }

    /// Returns the predecessor revision this delta builds upon (UI can request a full resync if its local revision diverges and `is_full_repaint` is `false`).
    #[must_use]
    pub const fn base_revision(&self) -> TerminalRevision {
        self.base_revision
    }

    /// Returns the target revision after applying this delta.
    #[must_use]
    pub const fn target_revision(&self) -> TerminalRevision {
        self.meta.revision()
    }

    /// Returns the terminal geometry and cursor metadata published with this frame.
    #[must_use]
    pub const fn meta(&self) -> &TerminalSnapshotMeta {
        &self.meta
    }

    /// Returns the screen row indices included in this delta.
    #[must_use]
    pub fn dirty_rows(&self) -> &[u16] {
        &self.dirty_rows
    }

    /// Returns the contiguous slice of `meta.cols()` `TermCell` values for the given slot index in `dirty_rows()`.
    #[must_use]
    pub fn dirty_row_cells(&self, dirty_slot: usize) -> Option<&[TermCell]> {
        if dirty_slot >= self.dirty_rows.len() {
            return None;
        }
        let stride = usize::from(self.meta.cols());
        let start = dirty_slot.checked_mul(stride)?;
        let end = start.checked_add(stride)?;
        self.packed_cells.get(start..end)
    }

    /// Returns the immutable grapheme text sidecar for this frame.
    #[must_use]
    pub fn graphemes(&self) -> &[GraphemeClusterSnapshot] {
        &self.graphemes
    }

    /// Appends one bounded `OSC 133` marker captured during this frame.
    pub fn push_osc_133(&mut self, record: Osc133Record) {
        self.osc_133_events.push(record);
    }

    /// Returns `OSC 133` shell-integration markers captured during this frame.
    #[must_use]
    pub fn osc_133_events(&self) -> &[Osc133Record] {
        &self.osc_133_events
    }

    /// Returns `true` if a full-screen replacement repaint is required.
    #[must_use]
    pub const fn is_full_repaint(&self) -> bool {
        self.full_repaint
    }

    /// Returns `true` if this delta carries no dirty rows, no `OSC 133` events, and no full repaint.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dirty_rows.is_empty() && self.osc_133_events.is_empty() && !self.full_repaint
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_cell_abi_is_exact_16_bytes() {
        assert_eq!(size_of::<TermCell>(), 16);
        let cell = TermCell::from_char('K', 0xFFAA_00FF, 0x1115_20FF, TERM_ATTR_BOLD);
        assert_eq!(cell.scalar_or_cluster_id, u32::from(b'K'));
        assert_eq!(cell.attr_flags, TERM_ATTR_BOLD);
    }

    #[test]
    fn grid_delta_packs_frame_paced_dirty_rows_and_rejects_mismatched_strides() {
        let r0 = TerminalRevision::INITIAL;
        let r1 = r0.next().unwrap();
        let meta = TerminalSnapshotMeta::new(r1, 4, 3)
            .with_cursor(2, 1)
            .with_scrollback_lines(128)
            .with_alternate_screen(false);

        assert_eq!(meta.cols(), 4);
        assert_eq!(meta.rows(), 3);
        assert_eq!(meta.cursor_col(), 2);
        assert_eq!(meta.cursor_row(), 1);
        assert_eq!(meta.scrollback_lines(), 128);
        assert!(!meta.is_alternate_screen());

        let mut delta = GridDelta::new(r0, meta);
        assert!(delta.is_empty());

        // Reject wrong column count and out-of-range row index without panicking.
        assert!(!delta.push_dirty_row(0, &[TermCell::BLANK; 3]));
        assert!(!delta.push_dirty_row(3, &[TermCell::BLANK; 4]));

        let row1 = [
            TermCell::from_char('>', 0xFFFF_FFFF, 0, TERM_ATTR_BOLD),
            TermCell::BLANK,
            TermCell::from_char('o', 0xFFFF_FFFF, 0, 0),
            TermCell::from_char('k', 0xFFFF_FFFF, 0, 0),
        ];
        assert!(delta.push_dirty_row(1, &row1));
        assert!(!delta.is_empty());
        assert_eq!(delta.base_revision(), r0);
        assert_eq!(delta.target_revision(), r1);
        assert_eq!(delta.dirty_rows(), &[1]);
        assert_eq!(delta.dirty_row_cells(0), Some(row1.as_slice()));
        assert_eq!(delta.dirty_row_cells(1), None);
    }
}
