// @author kongweiguang

//! Shared committed-slot inspection and native activation helpers for v7 acceptance.

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, IconId, NodeKey, Px, Size, Slot, WindowId};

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

/// Clones the fixed-size slot records so mutable activation can follow inspection.
pub(in crate::workbench_app::acceptance) fn slots(session: &Session) -> Vec<Slot> {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .map_or_else(Vec::new, <[Slot]>::to_vec)
}

/// Returns one node and all of its descendants through the committed child links.
pub(in crate::workbench_app::acceptance) fn subtree(session: &Session, root: NodeKey) -> Vec<Slot> {
    let slots = slots(session);
    let Some(root_index) = slots.iter().position(|slot| slot.key == root) else {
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

/// Reads committed text from an arbitrary slot slice.
pub(in crate::workbench_app::acceptance) fn texts(
    session: &Session,
    slots: &[Slot],
) -> Vec<String> {
    slots
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_text(session.scope, slot)
                .map(str::to_string)
        })
        .collect()
}

/// Reads committed vector icons from an arbitrary slot slice.
pub(super) fn icons(session: &Session, slots: &[Slot]) -> Vec<IconId> {
    slots
        .iter()
        .filter_map(|slot| session.runtime.kernel().committed_icon(session.scope, slot))
        .collect()
}

/// Reads committed open `IconSource` descriptors from an arbitrary slot slice.
pub(super) fn icon_sources(
    session: &Session,
    slots: &[Slot],
) -> Vec<kpui::render::IconSource> {
    slots
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_icon_source(session.scope, slot)
        })
        .collect()
}

/// Activates a real bound native container and reports whether its key existed.
pub(in crate::workbench_app::acceptance) fn activate_key(
    session: &mut Session,
    node: NodeKey,
) -> Result<bool, String> {
    let index = slots(session)
        .iter()
        .position(|slot| slot.key == node && slot.binding != Slot::NONE_INDEX);
    if let Some(index) = index {
        session.activate(index)?;
        return Ok(true);
    }
    Ok(false)
}

/// Creates a semantic key with less repetition in acceptance cases.
pub(in crate::workbench_app::acceptance) const fn key(value: &'static str) -> NodeKey {
    NodeKey::from_str(value)
}
