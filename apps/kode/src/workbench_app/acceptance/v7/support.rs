// @author kongweiguang

//! Shared committed-slot inspection and native activation helpers for v7 acceptance.

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

use super::TempWorkspace;
use crate::fixture::{WorkbenchSession, create_workbench_runtime};

pub(in crate::workbench_app::acceptance) type Session = WorkbenchSession<HeadlessHost>;

/// Builds a real runtime at the requested logical viewport.
pub(in crate::workbench_app::acceptance) fn new_session(
    workspace: &TempWorkspace,
    width: f32,
    height: f32,
) -> Session {
    create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(width), Px(height))),
        workspace.root(),
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("v7 runtime creation failed: {error}"))
}

/// Clones the fixed-size slot records from all mounted scopes for v7 assertions.
pub(in crate::workbench_app::acceptance) fn slots(session: &Session) -> Vec<Slot> {
    let mut all = Vec::new();
    for scope in session.scopes.all() {
        if let Some(committed) = session.runtime.kernel().committed_scope_slots(scope) {
            all.extend_from_slice(committed);
        }
    }
    all
}

/// Returns one node and all of its descendants across whichever scope owns `root`.
pub(in crate::workbench_app::acceptance) fn subtree(session: &Session, root: NodeKey) -> Vec<Slot> {
    let Some((scope, root_index, _)) = session.find_slot_across_scopes(root) else {
        return Vec::new();
    };
    let Some(slots) = session.runtime.kernel().committed_scope_slots(scope) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut pending = vec![root_index];
    while let Some(index) = pending.pop() {
        let Some(slot) = slots.get(index).copied() else {
            continue;
        };
        result.push(slot);
        let mut child = slot.first_child;
        while child != Slot::NONE_INDEX {
            let Ok(child_index) = usize::try_from(child) else {
                break;
            };
            pending.push(child_index);
            child = slots
                .get(child_index)
                .map_or(Slot::NONE_INDEX, |slot| slot.next_sibling);
        }
    }
    result
}

/// Reads committed text matching any slot inside its owning scope.
pub(in crate::workbench_app::acceptance) fn texts(
    session: &Session,
    slots: &[Slot],
) -> Vec<String> {
    slots
        .iter()
        .filter_map(|slot| {
            let scope = session.scopes.all().into_iter().find(|&scope| {
                session
                    .runtime
                    .kernel()
                    .committed_scope_slots(scope)
                    .is_some_and(|list| list.contains(slot))
            })?;
            session
                .runtime
                .kernel()
                .committed_text(scope, slot)
                .map(str::to_string)
        })
        .collect()
}

/// Reads committed open `IconSource` descriptors matching any slot inside its owning scope.
pub(super) fn icon_sources(session: &Session, slots: &[Slot]) -> Vec<kpui::render::IconSource> {
    slots
        .iter()
        .filter_map(|slot| {
            let scope = session.scopes.all().into_iter().find(|&scope| {
                session
                    .runtime
                    .kernel()
                    .committed_scope_slots(scope)
                    .is_some_and(|list| list.contains(slot))
            })?;
            session
                .runtime
                .kernel()
                .committed_icon_source(scope, slot)
        })
        .collect()
}

/// Activates a real bound native container in its owning scope and reports whether it existed.
pub(in crate::workbench_app::acceptance) fn activate_key(
    session: &mut Session,
    node: NodeKey,
) -> Result<bool, String> {
    let found = session.scopes.all().into_iter().find_map(|scope| {
        let committed = session.runtime.kernel().committed_scope_slots(scope)?;
        let idx = committed
            .iter()
            .position(|slot| slot.key == node && slot.binding != Slot::NONE_INDEX)?;
        Some((scope, idx))
    });
    if let Some((scope, index)) = found {
        session.activate_in(scope, index)?;
        return Ok(true);
    }
    Ok(false)
}

/// Creates a semantic key with less repetition in acceptance cases.
pub(in crate::workbench_app::acceptance) const fn key(value: &'static str) -> NodeKey {
    NodeKey::from_str(value)
}
