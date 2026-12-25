// @author kongweiguang

//! WP-E4 Git Log extensions: dual placement, 300ms filter debounce, doubling prefetch, and hover state.

use kode_git::{
    CommitHandle, FilterDebouncer, GraphEdgeKey, INITIAL_LOG_BATCH, next_doubling_batch,
    should_prefetch_more,
};

use super::GitLogController;

/// Row height used by the virtualized commit graph table (`TREE_ROW` alignment).
pub(crate) const GRAPH_ROW_HEIGHT_PX: f32 = 24.0;
/// Chrome height deducted from the bottom Git panel height (header + filter + table header).
pub(crate) const GRAPH_CHROME_HEIGHT_PX: f32 = 32.0 + 28.0 + 24.0;
/// Default page step used by `PgUp`/`PgDn` when viewport height is unavailable.
pub(crate) const DEFAULT_GRAPH_PAGE_ROWS: usize = 20;

/// Host container placement for the Git Log workbench (`ToPanel` / `ToEditor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LogPlacement {
    /// Docked full-width bottom `Git` island (`332px` default height).
    #[default]
    BottomPanel,
    /// Migrated into a primary editor tab preserving selection, filter, and scroll offset.
    #[cfg_attr(not(test), allow(dead_code, reason = "Toggled when ToEditor route lands"))]
    EditorTab,
}

impl LogPlacement {
    /// Toggles between `BottomPanel` and `EditorTab`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called when ToEditor route lands"))]
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::BottomPanel => Self::EditorTab,
            Self::EditorTab => Self::BottomPanel,
        }
    }
}

/// Mutable WP-E4 state kept separate from `GitLogController` core pagination fields.
#[derive(Clone, Debug)]
pub(super) struct WpE4State {
    pub(super) placement: LogPlacement,
    pub(super) debouncer: FilterDebouncer,
    pub(super) next_batch_size: usize,
    pub(super) hovered_edge: Option<GraphEdgeKey>,
    pub(super) overflow_ref_popover: Option<(CommitHandle, Vec<String>)>,
}

impl Default for WpE4State {
    fn default() -> Self {
        Self {
            placement: LogPlacement::BottomPanel,
            debouncer: FilterDebouncer::new(),
            next_batch_size: INITIAL_LOG_BATCH,
            hovered_edge: None,
            overflow_ref_popover: None,
        }
    }
}

impl GitLogController {
    /// Computes how many commit rows fit in `available_height_px` without any artificial 8-row cap.
    #[must_use]
    pub(crate) fn visible_graph_rows_for(available_height_px: f32) -> usize {
        let usable = (available_height_px - GRAPH_CHROME_HEIGHT_PX).max(GRAPH_ROW_HEIGHT_PX);
        (usable / GRAPH_ROW_HEIGHT_PX).floor().max(1.0) as usize
    }

    /// Returns the default `PgUp`/`PgDn` row stride when no explicit viewport height is supplied.
    #[must_use]
    pub(crate) const fn default_page_rows() -> usize {
        DEFAULT_GRAPH_PAGE_ROWS
    }

    /// Returns the current host placement (`BottomPanel` or `EditorTab`).
    #[cfg_attr(not(test), allow(dead_code, reason = "Read when ToEditor route lands"))]
    #[must_use]
    pub(crate) const fn placement(&self) -> LogPlacement {
        self.e4.placement
    }

    /// Migrates Git Log between bottom dock and editor tab while keeping state intact.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called when ToEditor route lands"))]
    pub(crate) fn toggle_placement(&mut self) -> LogPlacement {
        self.e4.placement = self.e4.placement.toggled();
        self.e4.placement
    }

    /// Returns the active next doubling batch size (`500 -> 1000 -> ... -> 20_000`).
    #[allow(dead_code, reason = "Read by async doubling-prefetch driver once wired")]
    #[must_use]
    pub(crate) const fn next_batch_size(&self) -> usize {
        self.e4.next_batch_size
    }

    /// Queues a filter text update on the `300ms` debouncer without running a synchronous query.
    pub(crate) fn queue_text_filter(&mut self, query: &str, now_ms: u64) -> u64 {
        let mut filter = self.paginator.filter().clone();
        filter.query = query.trim().to_owned();
        self.e4.debouncer.on_keystroke(filter.query, now_ms)
    }

    /// Executes the debounced text filter once `LOG_FILTER_DEBOUNCE_MS` has elapsed.
    #[cfg_attr(not(test), allow(dead_code, reason = "Polled by async service loop once WP-E1 merges"))]
    pub(crate) fn poll_filter_debounce(&mut self, now_ms: u64) -> Option<Result<(), String>> {
        let (_generation, query) = self.e4.debouncer.poll_due(now_ms)?;
        Some(self.set_text_filter(&query))
    }

    /// Immediately dispatches any pending debounced filter query (for example on `Enter`).
    pub(crate) fn flush_text_filter(&mut self, query: &str) -> Result<(), String> {
        let _ = self.e4.debouncer.flush_now();
        self.set_text_filter(query)
    }

    /// Prefetches the next doubling page when scroll position enters `LOG_PREFETCH_ROWS` of tail.
    pub(crate) fn maybe_prefetch_more(&mut self, visible_rows: usize) -> Result<bool, String> {
        let loaded = self.paginator.commits().len();
        if !should_prefetch_more(
            self.graph_scroll_offset,
            visible_rows,
            loaded,
            self.paginator.has_more(),
        ) {
            return Ok(false);
        }
        self.e4.next_batch_size = next_doubling_batch(self.e4.next_batch_size);
        self.load_more()?;
        Ok(true)
    }

    /// Records the hovered graph edge for `1.0 -> 2.2px` highlighting and `0.35` dim fade.
    #[allow(dead_code, reason = "Called by pointer hover handler once canvas hit-testing lands")]
    pub(crate) fn set_hovered_edge(&mut self, edge: Option<GraphEdgeKey>) {
        self.e4.hovered_edge = edge;
    }

    /// Toggles the `+N` merged-ref overflow popover for a commit row.
    #[allow(dead_code, reason = "Called by +N badge route once wired in messages.rs")]
    pub(crate) fn toggle_overflow_ref_popover(
        &mut self,
        handle: CommitHandle,
        refs: Vec<String>,
    ) {
        if self
            .e4
            .overflow_ref_popover
            .as_ref()
            .is_some_and(|(h, _)| *h == handle)
        {
            self.e4.overflow_ref_popover = None;
        } else {
            self.e4.overflow_ref_popover = Some((handle, refs));
        }
    }

    /// Returns the currently checked-out local branch name if `HEAD` is attached.
    pub(super) fn head_branch_name(&self) -> Option<String> {
        self.refs
            .iter()
            .find(|r| r.kind == kode_git::GitRefKind::Local && r.is_current)
            .map(|r| r.name.clone())
    }
}
