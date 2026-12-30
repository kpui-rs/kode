// @author kongweiguang

//! Stateful paginated Git commit graph, filter engine, ref tree, details, and redacted console log.

mod console;
mod details;
mod filter;
mod merged_refs;
mod multi_repo_log;
mod parse;
mod refs;
mod stream;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ffi::OsString;

use self::parse::{parse_log_records, resolve_pinned_tips};
use crate::git::{GitCliRepo, GitError, GitObjectId};

pub use self::console::{
    DEFAULT_CONSOLE_CAPACITY, GitConsoleEntry, GitConsoleLog, redact_sensitive_text,
};
pub use self::details::{
    CommitChangedFile, CommitDetails, CommitFileTreeNode, DiffstatBlock, build_commit_file_tree,
    compute_diffstat_bars, flatten_commit_files, load_commit_details,
};
pub use self::filter::GitLogFilter;
pub use self::merged_refs::{
    MAX_INLINE_REF_BADGES, MergedRefBadge, MergedRefSummary, RefBadgeKind, merge_commit_refs,
};
pub use self::multi_repo_log::{
    MERGED_LOG_PER_REPO_LIMIT, MERGED_LOG_TOTAL_LIMIT, MergedCommitEntry, load_merged_log,
};
pub use self::parse::RawCommitRecord;
pub use self::refs::{GitRefEntry, GitRefKind, load_refs};
pub use self::stream::{
    FilterDebouncer, INITIAL_LOG_BATCH, LOG_FILTER_DEBOUNCE_MS, LOG_LOAD_OLDER_STEP,
    LOG_PREFETCH_ROWS, MAX_LOG_WINDOW, STREAM_LOG_FORMAT, build_stream_log_args,
    load_file_history, load_selection_history, load_stream_page, next_doubling_batch,
    parse_stream_log_nul, should_prefetch_more,
};

/// Canonical full-length Git commit object ID (supports both SHA-1 and SHA-256).
pub type GitOid = GitObjectId;

/// Stable 64-bit numeric handle mapping compact UI routes back to full `GitOid` values.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitHandle(u64);

impl CommitHandle {
    /// Creates a handle from a non-zero 64-bit identifier.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw 64-bit handle suitable for KPUI `Route<u64>` payloads.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Lossless bidirectional registry between `CommitHandle` values and full `GitOid` objects.
#[derive(Clone, Debug, Default)]
pub struct CommitHandleMap {
    next_id: u64,
    by_handle: HashMap<CommitHandle, GitOid>,
    by_oid: HashMap<GitOid, CommitHandle>,
}

impl CommitHandleMap {
    /// Interns one commit OID and returns its stable handle within this paginator session.
    pub fn intern(&mut self, oid: &GitOid) -> CommitHandle {
        if let Some(existing) = self.by_oid.get(oid).copied() {
            return existing;
        }
        self.next_id = self.next_id.saturating_add(1).max(1);
        let handle = CommitHandle::new(self.next_id);
        self.by_handle.insert(handle, oid.clone());
        self.by_oid.insert(oid.clone(), handle);
        handle
    }

    /// Resolves a numeric route handle back to its full SHA-1 or SHA-256 commit ID.
    #[must_use]
    pub fn resolve(&self, handle: CommitHandle) -> Option<&GitOid> {
        self.by_handle.get(&handle)
    }

    /// Finds the handle already assigned to `oid`, if loaded.
    #[must_use]
    pub fn handle_of(&self, oid: &GitOid) -> Option<CommitHandle> {
        self.by_oid.get(oid).copied()
    }

    /// Returns the number of registered commits.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_handle.len()
    }

    /// Returns `true` when no commits have been interned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_handle.is_empty()
    }
}

/// One lane transition rendered inside a commit graph row cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneEdge {
    /// Source lane index at the top or commit dot.
    pub from_lane: usize,
    /// Destination lane index exiting the bottom of the row.
    pub to_lane: usize,
    /// Stable palette slot for rendering this rail.
    pub color_slot: usize,
    /// True when this edge represents a merge or fork curve.
    pub is_merge: bool,
}

/// One paginated commit entry enriched with continuous cross-page graph lane assignments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLogCommit {
    /// Compact route handle mapped back to `oid`.
    pub handle: CommitHandle,
    /// Full validated SHA-1 or SHA-256 commit identifier.
    pub oid: GitOid,
    /// Abbreviated 7-character commit hash for compact list columns.
    pub short_oid: String,
    /// Full parent OIDs in primary-to-secondary order.
    pub parents: Vec<GitOid>,
    /// Author display name.
    pub author: String,
    /// Author email address.
    pub author_email: String,
    /// ISO-like short date string for list display.
    pub date: String,
    /// Unix commit timestamp seconds.
    pub timestamp: i64,
    /// Commit subject line.
    pub subject: String,
    /// Decorated branch and tag labels attached to this commit.
    pub refs: Vec<String>,
    /// Assigned horizontal graph lane index (continuous across page loads).
    pub lane: usize,
    /// Palette color index associated with `lane`.
    pub color_slot: usize,
    /// Lane indices passing into this row from the row above.
    pub incoming_lanes: Vec<usize>,
    /// Lane indices exiting the bottom of this row toward the row below.
    pub outgoing_lanes: Vec<usize>,
    /// Explicit edges connecting this commit dot to its parents or pass-through lanes.
    pub edges: Vec<LaneEdge>,
}

/// Stateful paginator preserving active graph lanes seamlessly across page boundaries.
#[derive(Clone, Debug)]
pub struct GraphPaginator {
    filter: GitLogFilter,
    page_size: usize,
    next_skip: usize,
    has_more: bool,
    pinned_tips: Option<Vec<GitOid>>,
    handles: CommitHandleMap,
    commits: Vec<GitLogCommit>,
    active_lanes: Vec<Option<GitOid>>,
    lane_colors: Vec<usize>,
    next_color_slot: usize,
    max_lane_count: usize,
}

impl GraphPaginator {
    /// Creates an empty paginator with the requested page size and filter criteria.
    #[must_use]
    pub fn new(filter: GitLogFilter, page_size: usize) -> Self {
        Self {
            filter,
            page_size: page_size.clamp(1, 500),
            next_skip: 0,
            has_more: true,
            pinned_tips: None,
            handles: CommitHandleMap::default(),
            commits: Vec::new(),
            active_lanes: Vec::new(),
            lane_colors: Vec::new(),
            next_color_slot: 0,
            max_lane_count: 1,
        }
    }

    /// Returns the active filter configuration.
    #[must_use]
    pub const fn filter(&self) -> &GitLogFilter {
        &self.filter
    }

    /// Replaces the filter and resets pagination state for a fresh query.
    pub fn reset_with_filter(&mut self, filter: GitLogFilter) {
        self.filter = filter;
        self.next_skip = 0;
        self.has_more = true;
        self.pinned_tips = None;
        self.handles = CommitHandleMap::default();
        self.commits.clear();
        self.active_lanes.clear();
        self.lane_colors.clear();
        self.next_color_slot = 0;
        self.max_lane_count = 1;
    }

    /// Returns every commit loaded so far in newest-first topology order.
    #[must_use]
    pub fn commits(&self) -> &[GitLogCommit] {
        &self.commits
    }

    /// Returns the handle registry for resolving route clicks back to full OIDs.
    #[must_use]
    pub const fn handles(&self) -> &CommitHandleMap {
        &self.handles
    }

    /// Returns whether additional commits may remain beyond the last loaded page.
    #[must_use]
    pub const fn has_more(&self) -> bool {
        self.has_more
    }

    /// Returns the maximum simultaneous lane count observed across loaded pages.
    #[must_use]
    pub const fn max_lane_count(&self) -> usize {
        self.max_lane_count
    }

    /// Returns the open parent OIDs awaiting continuation at the end of the last loaded page.
    #[must_use]
    pub fn active_lanes(&self) -> &[Option<GitOid>] {
        &self.active_lanes
    }

    /// Loads the next page from a real `GitCliRepo`, continuing active lanes without reset.
    pub fn load_next_page(&mut self, repo: &GitCliRepo) -> Result<usize, GitError> {
        if !self.has_more {
            return Ok(0);
        }
        if self.pinned_tips.is_none() {
            let tips = resolve_pinned_tips(repo, &self.filter)?;
            if tips.is_empty() {
                self.pinned_tips = Some(Vec::new());
                self.has_more = false;
                return Ok(0);
            }
            self.pinned_tips = Some(tips);
        }
        let format_spec = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ad%x1f%s%x1f%D%x1e";
        let mut args = vec![
            OsString::from("log"),
            OsString::from("--topo-order"),
            OsString::from("--date=format:%Y-%m-%d %H:%M"),
            OsString::from(format_spec),
            OsString::from(format!("--skip={}", self.next_skip)),
            OsString::from(format!("--max-count={}", self.page_size)),
        ];
        let stdin_tips = self
            .pinned_tips
            .as_deref()
            .filter(|tips| !tips.is_empty())
            .map(|tips| {
                let mut buf = Vec::with_capacity(tips.len().saturating_mul(65));
                for tip in tips {
                    buf.extend_from_slice(tip.as_str().as_bytes());
                    buf.push(b'\n');
                }
                buf
            });
        self.filter
            .append_git_log_args_with_tips(&mut args, stdin_tips.is_some());
        let raw = crate::git::command::checked(
            repo.worktree_dir(),
            &args,
            None,
            stdin_tips.as_deref(),
            "git log",
        )?;
        let text = String::from_utf8_lossy(&raw);
        let parsed = parse_log_records(&text, repo.object_format())?;
        let fetched = parsed.len();
        self.next_skip = self.next_skip.saturating_add(fetched);
        self.has_more = fetched == self.page_size;
        let mut appended = 0_usize;
        for record in parsed {
            if !self.filter.matches_record(&record) || self.handles.handle_of(&record.oid).is_some()
            {
                continue;
            }
            let laid_out = self.layout_commit(record);
            self.commits.push(laid_out);
            appended += 1;
        }
        Ok(appended)
    }

    /// Ingests an explicit in-memory page of raw commits (used by unit tests and custom providers).
    pub fn push_raw_page(&mut self, records: Vec<RawCommitRecord>, has_more: bool) -> usize {
        self.has_more = has_more;
        let mut appended = 0_usize;
        for record in records {
            if !self.filter.matches_record(&record) {
                continue;
            }
            let laid_out = self.layout_commit(record);
            self.commits.push(laid_out);
            appended += 1;
        }
        appended
    }

    /// Assigns one commit to its reserved or newly allocated lane and propagates parent expectations.
    fn layout_commit(&mut self, record: RawCommitRecord) -> GitLogCommit {
        let incoming_lanes = self.occupied_lanes();
        let matched_slots: Vec<usize> = self
            .active_lanes
            .iter()
            .enumerate()
            .filter_map(|(lane, slot)| (slot.as_ref() == Some(&record.oid)).then_some(lane))
            .collect();

        let (lane, color_slot) = if let Some(&first_lane) = matched_slots.first() {
            let color = self.lane_colors.get(first_lane).copied().unwrap_or(0);
            for &dup_lane in matched_slots.iter().skip(1) {
                self.active_lanes[dup_lane] = None;
            }
            (first_lane, color)
        } else {
            let free = self.alloc_lane();
            (free, self.lane_colors[free])
        };

        let mut edges: Vec<LaneEdge> = matched_slots
            .iter()
            .skip(1)
            .map(|&dup_lane| LaneEdge {
                from_lane: dup_lane,
                to_lane: lane,
                color_slot: self.lane_colors.get(dup_lane).copied().unwrap_or(0),
                is_merge: true,
            })
            .collect();
        self.propagate_parent_lanes(lane, color_slot, &record.parents, &mut edges);

        while matches!(self.active_lanes.last(), Some(None)) {
            self.active_lanes.pop();
            self.lane_colors.pop();
        }
        let outgoing_lanes = self.occupied_lanes();
        self.max_lane_count = self
            .max_lane_count
            .max(lane.saturating_add(1))
            .max(self.active_lanes.len());

        let handle = self.handles.intern(&record.oid);
        let short_oid = record.oid.as_str().chars().take(7).collect();
        GitLogCommit {
            handle,
            oid: record.oid,
            short_oid,
            parents: record.parents,
            author: record.author,
            author_email: record.author_email,
            date: record.date,
            timestamp: record.timestamp,
            subject: record.subject,
            refs: record.refs,
            lane,
            color_slot,
            incoming_lanes,
            outgoing_lanes,
            edges,
        }
    }

    fn propagate_parent_lanes(
        &mut self,
        lane: usize,
        color_slot: usize,
        parents: &[GitOid],
        edges: &mut Vec<LaneEdge>,
    ) {
        if let Some(first_parent) = parents.first() {
            if let Some(existing_lane) = self.find_active_lane(first_parent) {
                self.active_lanes[lane] = None;
                edges.push(LaneEdge {
                    from_lane: lane,
                    to_lane: existing_lane,
                    color_slot,
                    is_merge: existing_lane != lane,
                });
            } else {
                self.active_lanes[lane] = Some(first_parent.clone());
                edges.push(LaneEdge {
                    from_lane: lane,
                    to_lane: lane,
                    color_slot,
                    is_merge: false,
                });
            }
        } else {
            self.active_lanes[lane] = None;
        }
        for secondary in parents.iter().skip(1) {
            let target_lane = self.find_active_lane(secondary).unwrap_or_else(|| {
                let new_lane = self.alloc_lane();
                self.active_lanes[new_lane] = Some(secondary.clone());
                new_lane
            });
            edges.push(LaneEdge {
                from_lane: lane,
                to_lane: target_lane,
                color_slot: self.lane_colors.get(target_lane).copied().unwrap_or(0),
                is_merge: true,
            });
        }
    }

    fn occupied_lanes(&self) -> Vec<usize> {
        self.active_lanes
            .iter()
            .enumerate()
            .filter_map(|(lane, slot)| slot.as_ref().map(|_| lane))
            .collect()
    }

    fn find_active_lane(&self, oid: &GitOid) -> Option<usize> {
        self.active_lanes
            .iter()
            .position(|slot| slot.as_ref() == Some(oid))
    }

    fn alloc_lane(&mut self) -> usize {
        if let Some(free) = self.active_lanes.iter().position(Option::is_none) {
            let color = self.next_color_slot % 6;
            self.next_color_slot = self.next_color_slot.saturating_add(1);
            self.lane_colors[free] = color;
            return free;
        }
        let lane = self.active_lanes.len();
        let color = self.next_color_slot % 6;
        self.next_color_slot = self.next_color_slot.saturating_add(1);
        self.active_lanes.push(None);
        self.lane_colors.push(color);
        lane
    }
}
