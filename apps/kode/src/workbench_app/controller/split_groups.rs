// @author kongweiguang
#![allow(dead_code, reason = "Split-group API shared with Wave 10 divider drag")]
#![deny(unsafe_code)]
//! Single-ownership 2-pane editor group state, split planning, and bulk tab-close planners.
//!
//! Documents remain single-owned in `DocumentRegistry` (one buffer, revision, undo stack,
//! dirty flag, save serialization, and LSP `didChange`). Each pane owns only its ordered list
//! of `ViewId`s and active `ViewId`; caret, selection, scroll, and folds stay per `ViewId`.

use kode_core::services::{DocumentId, ViewId};

pub(crate) const DEFAULT_SPLIT_RATIO: f32 = 0.5;
pub(crate) const MIN_SPLIT_RATIO: f32 = 0.2;
pub(crate) const MAX_SPLIT_RATIO: f32 = 0.8;

/// Stable identity of one pane in the 2-pane split editor layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum EditorGroupId {
    #[default]
    Primary = 0,
    Secondary = 1,
}

impl EditorGroupId {
    pub(crate) const ALL: [Self; 2] = [Self::Primary, Self::Secondary];
    pub(crate) const fn raw(self) -> u64 {
        self as u64
    }
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Primary),
            1 => Some(Self::Secondary),
            _ => None,
        }
    }
    pub(crate) const fn other(self) -> Self {
        match self {
            Self::Primary => Self::Secondary,
            Self::Secondary => Self::Primary,
        }
    }
}

/// Independent tab order and focused view for one pane (`tab_order` has no duplicates).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditorGroupState {
    pub(crate) id: EditorGroupId,
    pub(crate) tab_order: Vec<ViewId>,
    pub(crate) active_view: Option<ViewId>,
}

impl EditorGroupState {
    pub(crate) const fn new(id: EditorGroupId) -> Self {
        Self {
            id,
            tab_order: Vec::new(),
            active_view: None,
        }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.tab_order.is_empty()
    }
    pub(crate) fn contains(&self, view_id: ViewId) -> bool {
        self.tab_order.contains(&view_id)
    }
    pub(crate) fn index_of(&self, view_id: ViewId) -> Option<usize> {
        self.tab_order.iter().position(|&id| id == view_id)
    }
    /// Inserts `view_id` if absent and focuses it inside this pane.
    pub(crate) fn open_or_focus(&mut self, view_id: ViewId) {
        if !self.contains(view_id) {
            self.tab_order.push(view_id);
        }
        self.active_view = Some(view_id);
    }
    /// Focuses `view_id` when owned by this pane.
    pub(crate) fn focus_view(&mut self, view_id: ViewId) -> bool {
        if !self.contains(view_id) {
            return false;
        }
        self.active_view = Some(view_id);
        true
    }
    /// Removes `view_id` and selects a deterministic neighbor if it was active.
    pub(crate) fn remove_view(&mut self, view_id: ViewId) -> bool {
        let Some(idx) = self.index_of(view_id) else {
            return false;
        };
        self.tab_order.remove(idx);
        if self.active_view == Some(view_id) {
            self.active_view = self
                .tab_order
                .get(idx)
                .or_else(|| self.tab_order.last())
                .copied();
        }
        true
    }
    fn retain_live(&mut self, live_views: &[ViewId]) {
        self.tab_order.retain(|id| live_views.contains(id));
        if self
            .active_view
            .is_none_or(|a| !self.tab_order.contains(&a))
        {
            self.active_view = self.tab_order.last().copied();
        }
    }
}

/// Non-destructive plan so `KodeWorkbench` allocates a distinct Secondary `ViewId`
/// without leaving an empty split pane open if `DocumentRegistry::open_view` fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SplitOpenPlan {
    pub(crate) target_group: EditorGroupId,
    pub(crate) document_id: DocumentId,
    pub(crate) source_view: Option<ViewId>,
    pub(crate) reuse_existing_view: Option<ViewId>,
    pub(crate) needs_new_view: bool,
}

/// Outcome of closing one `ViewId` inside one editor group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseViewDisposition {
    /// Another live view still references the single-owned document.
    KeepDocument {
        document_id: DocumentId,
        remaining_views: usize,
        collapsed_secondary: bool,
    },
    /// Last live view referencing the document; caller checks dirty/close policy.
    CloseDocumentIfCleanOrPrompt {
        document_id: DocumentId,
        collapsed_secondary: bool,
    },
    /// View existed in the group, but `doc_of` no longer mapped it to a document.
    UnknownDocument { collapsed_secondary: bool },
    /// View was not present in the requested group; state is unchanged.
    NotFound,
}

/// Two-pane Left/Right split layout referencing single-owned `DocumentRegistry` views.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SplitLayoutState {
    pub(crate) split_active: bool,
    pub(crate) active_group: EditorGroupId,
    pub(crate) primary: EditorGroupState,
    pub(crate) secondary: EditorGroupState,
    ratio: f32,
}

impl Default for SplitLayoutState {
    fn default() -> Self {
        Self::new()
    }
}

impl SplitLayoutState {
    pub(crate) const fn new() -> Self {
        Self {
            split_active: false,
            active_group: EditorGroupId::Primary,
            primary: EditorGroupState::new(EditorGroupId::Primary),
            secondary: EditorGroupState::new(EditorGroupId::Secondary),
            ratio: DEFAULT_SPLIT_RATIO,
        }
    }
    pub(crate) const fn ratio(&self) -> f32 {
        self.ratio
    }
    pub(crate) const fn active_view(&self) -> Option<ViewId> {
        self.group(self.active_group).active_view
    }
    pub(crate) const fn active_view_in(&self, group: EditorGroupId) -> Option<ViewId> {
        self.group(group).active_view
    }
    pub(crate) const fn group(&self, id: EditorGroupId) -> &EditorGroupState {
        match id {
            EditorGroupId::Primary => &self.primary,
            EditorGroupId::Secondary => &self.secondary,
        }
    }
    const fn group_mut(&mut self, id: EditorGroupId) -> &mut EditorGroupState {
        match id {
            EditorGroupId::Primary => &mut self.primary,
            EditorGroupId::Secondary => &mut self.secondary,
        }
    }
    /// Clamps finite ratios to `0.2..=0.8`; preserves previous value on `NaN` or infinity.
    pub(crate) fn set_ratio(&mut self, ratio: f32) -> f32 {
        if ratio.is_finite() {
            self.ratio = ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        }
        self.ratio
    }
    /// Locates which pane owns `view_id` (each `ViewId` belongs to at most one pane).
    pub(crate) fn group_for_view(&self, view_id: ViewId) -> Option<EditorGroupId> {
        EditorGroupId::ALL
            .into_iter()
            .find(|&id| self.group(id).contains(view_id))
    }
    /// Returns every `(group, view_id)` referencing `doc_id`.
    pub(crate) fn views_for_document(
        &self,
        doc_id: DocumentId,
        doc_of: impl Fn(ViewId) -> Option<DocumentId>,
    ) -> Vec<(EditorGroupId, ViewId)> {
        EditorGroupId::ALL
            .into_iter()
            .flat_map(|g| self.group(g).tab_order.iter().copied().map(move |v| (g, v)))
            .filter(|&(_, v)| doc_of(v) == Some(doc_id))
            .collect()
    }
    pub(crate) fn document_view_count(
        &self,
        doc_id: DocumentId,
        doc_of: impl Fn(ViewId) -> Option<DocumentId>,
    ) -> usize {
        self.views_for_document(doc_id, doc_of).len()
    }
    /// Moves focus to `group`, refusing to focus a collapsed or empty Secondary pane.
    pub(crate) fn focus_group(&mut self, group: EditorGroupId) -> bool {
        if group == EditorGroupId::Secondary && (!self.split_active || self.secondary.is_empty()) {
            return false;
        }
        self.active_group = group;
        true
    }
    pub(crate) fn focus_view_in_group(&mut self, group: EditorGroupId, view_id: ViewId) -> bool {
        if (group == EditorGroupId::Secondary && !self.split_active)
            || !self.group_mut(group).focus_view(view_id)
        {
            return false;
        }
        self.active_group = group;
        true
    }
    pub(crate) fn focus_view(&mut self, view_id: ViewId) -> Option<EditorGroupId> {
        let group = self.group_for_view(view_id)?;
        self.focus_view_in_group(group, view_id).then_some(group)
    }
    /// Registers `view_id` exclusively in `group`, detaching it from the opposite pane first.
    pub(crate) fn open_view_in_group(&mut self, group: EditorGroupId, view_id: ViewId) {
        self.group_mut(group.other()).remove_view(view_id);
        self.group_mut(group).open_or_focus(view_id);
        if group == EditorGroupId::Secondary {
            self.split_active = true;
        } else if self.secondary.is_empty() {
            self.split_active = false;
        }
        self.active_group = group;
    }
    /// Plans opening `doc_id` in Secondary without mutating layout before `open_view` succeeds.
    pub(crate) fn open_in_secondary_split(
        &self,
        doc_id: DocumentId,
        source_view: Option<ViewId>,
        doc_of: impl Fn(ViewId) -> Option<DocumentId>,
    ) -> SplitOpenPlan {
        let find_in = |g: &EditorGroupState| {
            g.tab_order
                .iter()
                .copied()
                .find(|&v| doc_of(v) == Some(doc_id))
        };
        let seed = source_view
            .filter(|&v| doc_of(v) == Some(doc_id))
            .or_else(|| find_in(&self.primary));
        let existing = find_in(&self.secondary);
        SplitOpenPlan {
            target_group: EditorGroupId::Secondary,
            document_id: doc_id,
            source_view: seed,
            reuse_existing_view: existing,
            needs_new_view: existing.is_none(),
        }
    }
    /// Commits a newly allocated or reused Secondary `ViewId` and activates the split pane.
    pub(crate) fn commit_secondary_split_view(&mut self, view_id: ViewId) {
        self.open_view_in_group(EditorGroupId::Secondary, view_id);
    }
    /// Closes `view_id` in `group`, keeping the document alive while any other view references it.
    pub(crate) fn close_view_in_group(
        &mut self,
        group: EditorGroupId,
        view_id: ViewId,
        doc_of: impl Fn(ViewId) -> Option<DocumentId>,
    ) -> CloseViewDisposition {
        if !self.group(group).contains(view_id) {
            return CloseViewDisposition::NotFound;
        }
        let doc_id = doc_of(view_id);
        self.group_mut(group).remove_view(view_id);
        let collapsed = self.reconcile_after_removal(group);
        let Some(document_id) = doc_id else {
            return CloseViewDisposition::UnknownDocument {
                collapsed_secondary: collapsed,
            };
        };
        let remaining = self.document_view_count(document_id, doc_of);
        if remaining > 0 {
            CloseViewDisposition::KeepDocument {
                document_id,
                remaining_views: remaining,
                collapsed_secondary: collapsed,
            }
        } else {
            CloseViewDisposition::CloseDocumentIfCleanOrPrompt {
                document_id,
                collapsed_secondary: collapsed,
            }
        }
    }
    /// Collapses Secondary into Primary while preserving view order and valid focus.
    pub(crate) fn collapse_secondary_into_primary(&mut self) {
        let sec_active = self.secondary.active_view.take();
        for view_id in self.secondary.tab_order.drain(..) {
            if !self.primary.contains(view_id) {
                self.primary.tab_order.push(view_id);
            }
        }
        let preferred = if self.active_group == EditorGroupId::Secondary {
            sec_active.filter(|id| self.primary.contains(*id))
        } else {
            None
        };
        self.primary.active_view = preferred
            .or(self.primary.active_view)
            .or_else(|| self.primary.tab_order.first().copied());
        self.split_active = false;
        self.active_group = EditorGroupId::Primary;
    }
    /// Bulk planner: every tab in `group` except `view_id` (empty if `view_id` is absent).
    pub(crate) fn tabs_other_than(&self, group: EditorGroupId, view_id: ViewId) -> Vec<ViewId> {
        let tabs = &self.group(group).tab_order;
        if !tabs.contains(&view_id) {
            return Vec::new();
        }
        tabs.iter().copied().filter(|&id| id != view_id).collect()
    }
    /// Bulk planner: every tab strictly to the right of `view_id` in `group`.
    pub(crate) fn tabs_to_right_of(&self, group: EditorGroupId, view_id: ViewId) -> Vec<ViewId> {
        let g = self.group(group);
        g.index_of(view_id)
            .map_or_else(Vec::new, |i| g.tab_order[i + 1..].to_vec())
    }
    /// Bulk planner: every non-dirty tab in `group`.
    pub(crate) fn saved_tabs(
        &self,
        group: EditorGroupId,
        is_dirty: impl Fn(ViewId) -> bool,
    ) -> Vec<ViewId> {
        self.group(group)
            .tab_order
            .iter()
            .copied()
            .filter(|&id| !is_dirty(id))
            .collect()
    }
    /// Bulk planner: every tab in `group` in tab order.
    pub(crate) fn all_tabs(&self, group: EditorGroupId) -> Vec<ViewId> {
        self.group(group).tab_order.clone()
    }
    /// Reconciles group membership against the authoritative `DocumentRegistry` view list.
    pub(crate) fn sync_with_registry(
        &mut self,
        live_views: &[ViewId],
        active_view: Option<ViewId>,
    ) {
        self.primary.retain_live(live_views);
        self.secondary.retain_live(live_views);
        for &view_id in live_views {
            if self.group_for_view(view_id).is_none() {
                self.group_mut(self.active_group).tab_order.push(view_id);
            }
        }
        if self.secondary.is_empty() {
            self.split_active = false;
            self.active_group = EditorGroupId::Primary;
        }
        if let Some(active) = active_view {
            let _ = self.focus_view(active);
        }
    }
    fn reconcile_after_removal(&mut self, removed_from: EditorGroupId) -> bool {
        if removed_from == EditorGroupId::Secondary && self.secondary.is_empty() {
            self.split_active = false;
            self.active_group = EditorGroupId::Primary;
            return true;
        }
        if removed_from == EditorGroupId::Primary
            && self.primary.is_empty()
            && self.split_active
            && !self.secondary.is_empty()
        {
            self.active_group = EditorGroupId::Secondary;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const P: EditorGroupId = EditorGroupId::Primary;
    const S: EditorGroupId = EditorGroupId::Secondary;
    const fn v(id: u64) -> ViewId {
        ViewId::new(id)
    }
    const fn d(id: u64) -> DocumentId {
        DocumentId::new(id)
    }

    fn map_docs(entries: &[(u64, u64)]) -> BTreeMap<ViewId, DocumentId> {
        entries.iter().map(|&(vi, di)| (v(vi), d(di))).collect()
    }

    #[test]
    fn independent_tab_lists_and_active_view_across_panes() {
        let mut layout = SplitLayoutState::new();
        assert!(!layout.focus_group(S));
        layout.open_view_in_group(P, v(1));
        layout.open_view_in_group(P, v(2));
        layout.open_view_in_group(S, v(3));
        assert!(layout.split_active);
        assert_eq!(layout.active_group, S);
        assert_eq!(layout.active_view_in(P), Some(v(2)));
        assert_eq!(layout.active_view_in(S), Some(v(3)));
        assert!(layout.focus_view_in_group(P, v(1)));
        assert_eq!(layout.active_view(), Some(v(1)));
        assert_eq!(layout.active_view_in(S), Some(v(3)));
        // Single-group ownership: moving a view detaches it from its old pane.
        layout.open_view_in_group(S, v(1));
        assert_eq!(layout.primary.tab_order, vec![v(2)]);
        assert_eq!(layout.secondary.tab_order, vec![v(3), v(1)]);
    }

    #[test]
    fn shared_document_keeps_alive_until_last_view_closes_and_collapses_secondary() {
        let docs = map_docs(&[(1, 10), (2, 20), (3, 10)]);
        let doc_of = |vid| docs.get(&vid).copied();
        let mut layout = SplitLayoutState::new();
        layout.open_view_in_group(P, v(1));
        layout.open_view_in_group(P, v(2));
        let plan = layout.open_in_secondary_split(d(10), Some(v(1)), doc_of);
        assert!(plan.needs_new_view && plan.source_view == Some(v(1)) && !layout.split_active);
        layout.commit_secondary_split_view(v(3));
        assert!(layout.split_active);
        assert_eq!(layout.document_view_count(d(10), doc_of), 2);
        let reuse = layout.open_in_secondary_split(d(10), Some(v(1)), doc_of);
        assert!(!reuse.needs_new_view && reuse.reuse_existing_view == Some(v(3)));
        assert_eq!(
            layout.close_view_in_group(S, v(3), doc_of),
            CloseViewDisposition::KeepDocument {
                document_id: d(10),
                remaining_views: 1,
                collapsed_secondary: true,
            }
        );
        assert!(!layout.split_active && layout.active_group == P);
        assert_eq!(
            layout.close_view_in_group(P, v(1), doc_of),
            CloseViewDisposition::CloseDocumentIfCleanOrPrompt {
                document_id: d(10),
                collapsed_secondary: false,
            }
        );
        assert_eq!(
            layout.close_view_in_group(P, v(99), doc_of),
            CloseViewDisposition::NotFound
        );
    }

    #[test]
    fn bulk_tab_close_planners_and_ratio_clamping() {
        let mut layout = SplitLayoutState::new();
        for id in 1..=4 {
            layout.open_view_in_group(P, v(id));
        }
        assert_eq!(layout.tabs_other_than(P, v(2)), vec![v(1), v(3), v(4)]);
        assert!(layout.tabs_other_than(P, v(9)).is_empty());
        assert_eq!(layout.tabs_to_right_of(P, v(2)), vec![v(3), v(4)]);
        assert!(layout.tabs_to_right_of(P, v(4)).is_empty());
        assert_eq!(
            layout.saved_tabs(P, |vid| vid.raw() % 2 == 0),
            vec![v(1), v(3)]
        );
        assert_eq!(layout.all_tabs(P), vec![v(1), v(2), v(3), v(4)]);
        assert_eq!(layout.set_ratio(0.05), MIN_SPLIT_RATIO);
        assert_eq!(layout.set_ratio(0.95), MAX_SPLIT_RATIO);
        assert_eq!(layout.set_ratio(f32::NAN), MAX_SPLIT_RATIO);
        assert_eq!(layout.set_ratio(0.45), 0.45);
        assert_eq!(EditorGroupId::from_raw(0), Some(P));
        assert_eq!(EditorGroupId::from_raw(1), Some(S));
        assert_eq!(EditorGroupId::from_raw(2), None);
    }
}
