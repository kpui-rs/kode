// @author kongweiguang

//! WP-E4 Git Log extensions: dual placement, 300ms filter debounce, doubling prefetch, and hover state.

use kode_git::{CommitHandle, FilterDebouncer, GitRefKind, GraphEdgeKey, INITIAL_LOG_BATCH};

use super::GitLogController;
use super::p9w4_helpers::{
    ref_group_bit, ref_group_collapse_payload, ref_group_from_collapse_payload,
};

/// Graph row and chrome heights derived from `chrome::tokens`.
pub(crate) use crate::workbench_app::chrome::tokens::{
    GRAPH_CHROME_HEIGHT_PX, GRAPH_ROW_HEIGHT_PX,
};
/// Default page step used by `PgUp`/`PgDn` when viewport height is unavailable.
pub(crate) const DEFAULT_GRAPH_PAGE_ROWS: usize = 20;

/// Host container placement for the Git Log workbench (`ToPanel` / `ToEditor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LogPlacement {
    /// Docked full-width bottom `Git` island (`332px` default height).
    #[default]
    BottomPanel,
    /// Migrated into a primary editor tab preserving selection, filter, and scroll offset.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Toggled when ToEditor route lands")
    )]
    EditorTab,
}

/// Active view mode inside the Git Log right-hand commit details pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GitDetailsTab {
    /// Scrollable commit metadata followed by the changed-files list.
    #[default]
    Details,
    /// Dedicated changed-files list pinned directly beneath the details header.
    Files,
}

impl GitDetailsTab {
    /// Switches between `Details` and `Files`.
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Details => Self::Files,
            Self::Files => Self::Details,
        }
    }
}

impl LogPlacement {
    /// Toggles between `BottomPanel` and `EditorTab`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called when ToEditor route lands")
    )]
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
    pub(super) standalone_diff_sides: Option<(String, String)>,
    pub(super) diff_owner_repo: Option<std::path::PathBuf>,
    pub(super) collapsed_ref_groups: u8,
    pub(super) details_tab: GitDetailsTab,
    pub(super) group_by_repo: bool,
    pub(super) origin_collapsed: bool,
    pub(super) expanded_log_repos: std::collections::BTreeSet<usize>,
    pub(super) workspace_root: std::path::PathBuf,
    pub(super) initial_retarget_seen: bool,
    pub(super) repo_filter_root: Option<std::path::PathBuf>,
    pub(super) selected_repo_section: Option<(usize, GitRefKind)>,
    pub(super) commit_repos: std::collections::HashMap<CommitHandle, super::async_git::CommitRepoMeta>,
    pub(super) all_repo_names: Vec<String>,
    pub(super) discovered_repos: Vec<(String, std::path::PathBuf)>,
    pub(super) dd14: super::dd14_state::GitDd14State,
}

impl Default for WpE4State {
    fn default() -> Self {
        Self {
            placement: LogPlacement::BottomPanel,
            debouncer: FilterDebouncer::new(),
            next_batch_size: INITIAL_LOG_BATCH,
            hovered_edge: None,
            overflow_ref_popover: None,
            standalone_diff_sides: None,
            diff_owner_repo: None,
            collapsed_ref_groups: 0,
            details_tab: GitDetailsTab::Details,
            group_by_repo: true,
            origin_collapsed: false,
            expanded_log_repos: std::collections::BTreeSet::new(),
            workspace_root: std::path::PathBuf::new(),
            initial_retarget_seen: false,
            repo_filter_root: None,
            selected_repo_section: None,
            commit_repos: std::collections::HashMap::new(),
            all_repo_names: Vec::new(),
            discovered_repos: Vec::new(),
            dd14: super::dd14_state::GitDd14State::default(),
        }
    }
}

impl GitLogController {
    /// Returns the stable collapse bit for one ref group.
    pub(crate) const fn ref_group_bit(kind: GitRefKind) -> u8 {
        ref_group_bit(kind)
    }

    /// Encodes one collapsible ref group as a route payload inside the reserved sentinel range.
    pub(crate) const fn ref_group_collapse_payload(kind: GitRefKind) -> u64 {
        ref_group_collapse_payload(kind)
    }

    /// Sentinel payload toggling grouped vs per-repository branch tree mode.
    pub(crate) const fn ref_toggle_group_by_repo_payload() -> u64 {
        super::p9w4_helpers::REF_TOGGLE_GROUP_BY_REPO_PAYLOAD
    }

    /// Sentinel payload toggling the grouped `origin` remote folder.
    pub(crate) const fn ref_toggle_origin_payload() -> u64 {
        super::p9w4_helpers::REF_TOGGLE_ORIGIN_PAYLOAD
    }

    /// Sentinel payload expanding all branch tree groups.
    pub(crate) const fn ref_expand_all_groups_payload() -> u64 {
        super::p9w4_helpers::REF_EXPAND_ALL_GROUPS_PAYLOAD
    }

    /// Sentinel payload collapsing all branch tree groups.
    pub(crate) const fn ref_collapse_all_groups_payload() -> u64 {
        super::p9w4_helpers::REF_COLLAPSE_ALL_GROUPS_PAYLOAD
    }

    /// Sentinel payload toggling the Favorites-only filter inside the left branch tree.
    pub(crate) const fn ref_toggle_favorites_only_payload() -> u64 {
        super::p9w4_helpers::REF_TOGGLE_FAVORITES_ONLY_PAYLOAD
    }

    /// Sentinel payload toggling commit graph sort order.
    pub(crate) const fn ref_toggle_sort_order_payload() -> u64 {
        super::p9w4_helpers::REF_TOGGLE_SORT_ORDER_PAYLOAD
    }

    /// Sentinel payload deleting the currently selected branch or tag.
    pub(crate) const fn ref_delete_selected_payload() -> u64 {
        super::p9w4_helpers::REF_DELETE_SELECTED_PAYLOAD
    }

    /// Sentinel payload closing the Branch/Tag context menu.
    pub(crate) const fn ref_close_branch_menu_payload() -> u64 {
        super::p9w4_helpers::REF_CLOSE_BRANCH_MENU_PAYLOAD
    }

    /// Sentinel payload confirming branch/tag deletion.
    pub(crate) const fn ref_confirm_branch_delete_payload() -> u64 {
        super::p9w4_helpers::REF_CONFIRM_BRANCH_DELETE_PAYLOAD
    }

    /// Sentinel payload cancelling branch/tag deletion.
    pub(crate) const fn ref_cancel_branch_delete_payload() -> u64 {
        super::p9w4_helpers::REF_CANCEL_BRANCH_DELETE_PAYLOAD
    }

    /// Sentinel payload confirming inline tag creation.
    pub(crate) const fn ref_confirm_tag_prompt_payload() -> u64 {
        super::p9w4_helpers::REF_CONFIRM_TAG_PROMPT_PAYLOAD
    }

    /// Sentinel payload cancelling inline tag creation.
    pub(crate) const fn ref_cancel_tag_prompt_payload() -> u64 {
        super::p9w4_helpers::REF_CANCEL_TAG_PROMPT_PAYLOAD
    }

    /// Sentinel payload hiding the Git Console header tab.
    pub(crate) const fn ref_hide_console_tab_payload() -> u64 {
        super::p9w4_helpers::REF_HIDE_CONSOLE_TAB_PAYLOAD
    }

    /// Sentinel payload reopening the Git Console header tab.
    pub(crate) const fn ref_show_console_tab_payload() -> u64 {
        super::p9w4_helpers::REF_SHOW_CONSOLE_TAB_PAYLOAD
    }

    /// Sentinel payload focusing the left Branch/Tag tree search input.
    pub(crate) const fn ref_focus_refs_filter_payload() -> u64 {
        super::p9w4_helpers::REF_FOCUS_REFS_FILTER_PAYLOAD
    }

    /// Encodes opening the Branch/Tag right-click menu for `ref_index`.
    pub(crate) const fn ref_open_branch_menu_payload(ref_index: usize) -> u64 {
        super::p9w4_helpers::ref_open_branch_menu_payload(ref_index)
    }

    /// Encodes executing one Branch/Tag right-click menu action.
    pub(crate) const fn ref_branch_menu_action_payload(action_raw: u64) -> u64 {
        super::p9w4_helpers::ref_branch_menu_action_payload(action_raw)
    }

    /// Encodes a per-repo branch expand/collapse toggle payload.
    pub(crate) const fn ref_repo_expand_payload(repo_index: usize) -> u64 {
        super::p9w4_helpers::ref_repo_expand_payload(repo_index)
    }

    /// Encodes a per-repo selection payload tagged with its section (`Local` or `Remote`).
    pub(crate) const fn ref_repo_select_payload(repo_index: usize, section: GitRefKind) -> u64 {
        super::p9w4_helpers::ref_repo_select_payload(repo_index, section)
    }

    /// Decodes a sentinel route payload back into its ref group.
    pub(crate) const fn ref_group_from_collapse_payload(raw: u64) -> Option<GitRefKind> {
        ref_group_from_collapse_payload(raw)
    }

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
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called when ToEditor route lands")
    )]
    pub(crate) fn toggle_placement(&mut self) -> LogPlacement {
        self.e4.placement = self.e4.placement.toggled();
        self.e4.placement
    }

    /// Returns the active next doubling batch size (`500 -> 1000 -> ... -> 20_000`).
    #[allow(
        dead_code,
        reason = "Read by async doubling-prefetch driver once wired"
    )]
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
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Polled by async service loop once WP-E1 merges")
    )]
    pub(crate) fn poll_filter_debounce(&mut self, now_ms: u64) -> Option<Result<(), String>> {
        let (_generation, query) = self.e4.debouncer.poll_due(now_ms)?;
        Some(self.set_text_filter(&query))
    }

    /// Immediately dispatches any pending debounced filter query (for example on `Enter`).
    pub(crate) fn flush_text_filter(&mut self, query: &str) -> Result<(), String> {
        let _ = self.e4.debouncer.flush_now();
        self.set_text_filter(query)
    }

    /// Scrolls the commit graph viewport and triggers non-blocking tail prefetch.
    pub(crate) fn scroll_graph(&mut self, delta: isize) {
        let max_offset = self.paginator.commits().len().saturating_sub(1);
        let next = self.graph_scroll_offset.saturating_add_signed(delta);
        self.graph_scroll_offset = next.min(max_offset);
        if delta > 0 {
            let _ = self.maybe_prefetch_more(Self::default_page_rows());
        }
    }

    /// Triggers background prefetch when scrolling enters `LOG_PREFETCH_ROWS` of tail.
    pub(crate) fn maybe_prefetch_more(&mut self, visible_rows: usize) -> bool {
        self.maybe_prefetch_more_async(visible_rows)
    }

    /// Toggles collapse state for one left refs group bit.
    pub(crate) fn toggle_ref_group(&mut self, kind: GitRefKind) {
        let bit = Self::ref_group_bit(kind);
        self.e4.collapsed_ref_groups ^= bit;
    }

    /// Returns the bitmask of collapsed ref groups.
    pub(crate) const fn collapsed_ref_groups(&self) -> u8 {
        self.e4.collapsed_ref_groups
    }

    /// Toggles grouped branch mode (`true`: `main (repo1, repo2)`) vs per-repo tree mode (`false`).
    pub(crate) fn toggle_group_by_repo(&mut self) {
        self.e4.group_by_repo = !self.e4.group_by_repo;
    }

    /// Returns whether the branch filter tree merges identical branch names across repos.
    #[allow(dead_code, reason = "Used by Wave 21 branch-tree mode toggle tests")]
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_group_by_repo(&self) -> bool {
        self.e4.group_by_repo
    }

    /// Toggles collapse state for the `origin` folder inside grouped remote refs.
    pub(crate) fn toggle_origin_collapsed(&mut self) {
        self.e4.origin_collapsed = !self.e4.origin_collapsed;
    }

    /// Toggles expanded state for one repository row inside per-repo branch tree mode.
    pub(crate) fn toggle_log_repo_expanded(&mut self, repo_index: usize) {
        if !self.e4.expanded_log_repos.remove(&repo_index) {
            self.e4.expanded_log_repos.insert(repo_index);
        }
    }

    /// Expands all branch tree groups and the `origin` remote folder.
    pub(crate) fn expand_all_ref_groups(&mut self) {
        self.e4.collapsed_ref_groups = 0;
        self.e4.origin_collapsed = false;
    }

    /// Collapses all branch tree groups (`Local`, `Remote`, `Tags`) and per-repo expansions.
    pub(crate) fn collapse_all_ref_groups(&mut self) {
        self.e4.collapsed_ref_groups = ref_group_bit(GitRefKind::Local)
            | ref_group_bit(GitRefKind::Remote)
            | ref_group_bit(GitRefKind::Tag);
        self.e4.expanded_log_repos.clear();
    }

    /// Returns the active right-pane commit details tab (`Details` or `Files`).
    #[allow(dead_code, reason = "Retained compatibility accessor for details tab state")]
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn details_tab(&self) -> GitDetailsTab {
        self.e4.details_tab
    }

    /// Sets the active right-pane commit details tab and resets its scroll offset.
    pub(crate) fn set_details_tab(&mut self, tab: GitDetailsTab) {
        if self.e4.details_tab != tab {
            self.e4.details_tab = tab;
            self.details_scroll_offset = 0;
        }
    }

    /// Toggles the right-pane commit details tab between `Details` and `Files`.
    pub(crate) fn toggle_details_tab(&mut self) -> GitDetailsTab {
        let next = self.e4.details_tab.toggled();
        self.set_details_tab(next);
        next
    }

    /// Records the hovered graph edge for `1.0 -> 2.2px` highlighting and `0.35` dim fade.
    #[allow(
        dead_code,
        reason = "Called by pointer hover handler once canvas hit-testing lands"
    )]
    pub(crate) fn set_hovered_edge(&mut self, edge: Option<GraphEdgeKey>) {
        self.e4.hovered_edge = edge;
    }

    /// Toggles the `+N` merged-ref overflow popover for a commit row.
    #[allow(
        dead_code,
        reason = "Called by +N badge route once wired in messages.rs"
    )]
    pub(crate) fn toggle_overflow_ref_popover(&mut self, handle: CommitHandle, refs: Vec<String>) {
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
            .find(|r| r.kind == GitRefKind::Local && r.is_current)
            .map(|r| r.name.clone())
    }
}
