// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-allocation session persistence triggers shared across reducer and direct input paths.
//!
//! Comparing a compact integer fingerprint before and after every `reduce_workbench` dispatch
//! ensures indirect tab opens (such as Explorer clicks via `ExplorerDrag`, Quick Open accepts,
//! and tab context menu actions) always persist synchronously without writing JSON on unrelated
//! typing or hover events.

use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

/// Compact allocation-free signature of persisted tabs, active view, pins, splits, and docks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SessionPersistKey {
    tab_count: usize,
    tab_hash: u64,
    active_view: u64,
    pinned_hash: u64,
    split_active: bool,
    split_axis_vertical: bool,
    split_ratio_bits: u32,
    secondary_view: u64,
    left_open: bool,
    right_open: bool,
    bottom_open: bool,
    bottom_active: u64,
    left_width_bits: u32,
    right_width_bits: u32,
    bottom_height_bits: u32,
}

impl SessionPersistKey {
    /// Captures the live session signature, returning `None` if the controller is borrowed.
    #[must_use]
    pub(crate) fn capture(state: &WorkbenchState) -> Option<Self> {
        let controller = state.controller.try_borrow().ok()?;
        let mut tab_hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut pinned_hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut tab_count: usize = 0;
        for doc in controller.registry.documents() {
            if matches!(
                doc.resource_key(),
                kode_core::services::ResourceKey::Welcome
            ) {
                continue;
            }
            tab_count += 1;
            tab_hash = mix_u64(tab_hash, doc.document_id().raw());
            if let Some(vid) = controller
                .registry
                .first_view_for_document(doc.document_id())
                && state.shell.w6.tabs_ui.is_pinned(vid.raw())
            {
                pinned_hash = mix_u64(pinned_hash, vid.raw());
            }
        }
        let active_view = controller.active_view_id().map_or(0, |v| v.raw());
        let split = controller.split_layout();
        let secondary_view = split.secondary.active_view.map_or(0, |v| v.raw());
        Some(Self {
            tab_count,
            tab_hash,
            active_view,
            pinned_hash,
            split_active: split.split_active,
            split_axis_vertical: split.axis()
                == crate::workbench_app::controller::split_groups::SplitAxisKind::Horizontal,
            split_ratio_bits: split.ratio().to_bits(),
            secondary_view,
            left_open: state.shell.left.open,
            right_open: state.shell.right.open,
            bottom_open: state.shell.bottom.open,
            bottom_active: state.shell.bottom.active.raw(),
            left_width_bits: state.w10.layout_prefs.left_dock_width_px.to_bits(),
            right_width_bits: state.w10.layout_prefs.right_dock_width_px.to_bits(),
            bottom_height_bits: state.w10.layout_prefs.bottom_drawer_height_px.to_bits(),
        })
    }
}

/// Mixes one integer into a running FNV-1a digest without allocating.
#[inline]
const fn mix_u64(mut hash: u64, value: u64) -> u64 {
    let bytes = value.to_le_bytes();
    let mut i = 0;
    while i < 8 {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Returns whether a reducer message mutates persisted tabs, splits, or dock layout.
///
/// Direct `ExplorerDrag` file opens, `QuickOpenAcceptRow`, and `TabContextMenuAction` are also
/// caught by [`SessionPersistKey`] comparison even when a message variant carries non-session tags.
#[must_use]
pub(crate) const fn msg_affects_session(message: &WorkbenchMsg) -> bool {
    matches!(
        message,
        WorkbenchMsg::OpenFile(_)
            | WorkbenchMsg::OpenLocation(_)
            | WorkbenchMsg::ActivateTab(_)
            | WorkbenchMsg::CloseTab(_)
            | WorkbenchMsg::NewTab
            | WorkbenchMsg::SplitEditor
            | WorkbenchMsg::SplitRight
            | WorkbenchMsg::SplitDown
            | WorkbenchMsg::CloseSplit
            | WorkbenchMsg::MoveTabToOtherPane
            | WorkbenchMsg::FocusSplitGroup(_)
            | WorkbenchMsg::QuickOpenAcceptRow(_)
            | WorkbenchMsg::TabContextAction(_)
            | WorkbenchMsg::TogglePreview
            | WorkbenchMsg::TabRailAction(_)
            | WorkbenchMsg::ToggleLeftPanel(_)
            | WorkbenchMsg::ToggleRightPanel(_)
            | WorkbenchMsg::ToggleBottomPanel(_)
            | WorkbenchMsg::HidePanel(_)
            | WorkbenchMsg::RestorePanel(_)
            | WorkbenchMsg::MovePanel(_, _)
    )
}

/// Persists the active workbench session snapshot if the controller is not currently borrowed.
pub(crate) fn persist_default_session(state: &WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        controller.save_default_session(&state.shell, &state.w10);
    }
}

/// Persists the session when `force` is set or when the session signature changed during dispatch.
pub(crate) fn persist_if_session_changed(
    state: &WorkbenchState,
    force: bool,
    before: Option<SessionPersistKey>,
) {
    let changed = match (before, SessionPersistKey::capture(state)) {
        (Some(prev), Some(next)) => prev != next,
        _ => false,
    };
    if force || changed {
        persist_default_session(state);
    }
}

#[cfg(test)]
mod tests {
    use kode_core::services::DocumentRegistry;

    #[test]
    fn first_view_for_document_matches_allocating_views_for_document() {
        let mut registry = DocumentRegistry::new();
        let opened = registry
            .open_untitled(1, "hello\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let doc_id = opened.document_id();
        assert_eq!(
            registry.first_view_for_document(doc_id),
            registry.views_for_document(doc_id).into_iter().next()
        );
        assert_eq!(registry.first_view_for_document(doc_id), Some(opened.view_id()));
        let missing = kode_core::services::DocumentId::new(999_999);
        assert_eq!(registry.first_view_for_document(missing), None);
    }
}
