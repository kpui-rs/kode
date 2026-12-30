// @author kongweiguang
#![deny(unsafe_code)]

//! In-place session restart (stop + respawn in same tab/cwd/split) and stable tab ordering.

use std::collections::BTreeSet;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{TerminalSessionId, TerminalSessionSummary};

use super::TerminalSlot;
use super::shell_selector::{concise_shell_label, native_transport_for_command};

impl TerminalSlot {
    /// Cleanly stops the active session and respawns a fresh shell in the same tab and cwd.
    ///
    /// Preserves custom tab title, tab slot position, paste-confirmation mute flag, and split-tree
    /// leaf position without mutating the global `workspace_root`.
    pub(crate) fn restart_active(&mut self) -> Result<TerminalSessionId, String> {
        let active = self
            .manager
            .active_session_id()
            .ok_or_else(|| "no active terminal session".to_string())?;
        let command = self
            .active_shell_command
            .clone()
            .or_else(|| self.available_shells().into_iter().next().map(|p| p.command))
            .ok_or_else(|| "no shell profiles discovered".to_string())?;
        let transport = native_transport_for_command(&command);
        self.restart_session_with_transport(active, transport)
    }

    /// Stops `target` and respawns a replacement session using `transport` in the same slot.
    pub(crate) fn restart_session_with_transport(
        &mut self,
        target: TerminalSessionId,
        transport: TerminalTransport,
    ) -> Result<TerminalSessionId, String> {
        if self.manager.summary(target).is_none() {
            return Err("terminal session not found".to_string());
        }
        let saved_cwd = self
            .session_cwds
            .get(&target)
            .cloned()
            .or_else(|| self.workspace_root.clone());
        let saved_title = self.custom_titles.get(&target).cloned();
        let saved_suppressed = self.is_paste_confirm_suppressed(target);
        let saved_pos = self.tab_order.iter().position(|&id| id == target);
        let workspace_gen = self.workspace_gen;

        self.teardown_session_state(target);
        match self.open_in(transport, saved_cwd.as_deref(), workspace_gen) {
            Ok(new_id) => {
                if let Some(pos) = saved_pos {
                    self.tab_order.retain(|&id| id != new_id);
                    if pos < self.tab_order.len() && self.tab_order[pos] == target {
                        self.tab_order[pos] = new_id;
                    } else {
                        self.tab_order.push(new_id);
                    }
                }
                if let Some(title) = saved_title {
                    self.custom_titles.insert(new_id, title);
                }
                if saved_suppressed {
                    self.paste_confirm_suppressed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(new_id);
                }
                if let Some(tree) = self.extras.split_tree.as_mut() {
                    let _ = tree.replace_leaf(target, new_id);
                }
                self.extras.last_grid_scrollback = 0;
                self.extras.command_blocks = kode_terminal::CommandBlockTracker::new(512);
                self.delta_gen = self.delta_gen.saturating_add(1);
                Ok(new_id)
            }
            Err(err) => {
                self.tab_order.retain(|&id| id != target);
                if let Some(next_leaf) = self
                    .extras
                    .split_tree
                    .as_mut()
                    .and_then(|t| t.remove_leaf(target))
                {
                    let _ = self.manager.set_active_session(next_leaf);
                } else {
                    self.extras.split_tree = None;
                }
                self.delta_gen = self.delta_gen.saturating_add(1);
                Err(err)
            }
        }
    }

    /// Stops `target` and clears transient per-session UI state while keeping slot placement.
    fn teardown_session_state(&mut self, target: TerminalSessionId) {
        let _ = self.manager.close_session(target);
        self.mirrors.remove(&target);
        self.session_cwds.remove(&target);
        self.custom_titles.remove(&target);
        self.paste_confirm_suppressed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&target);
        if self.snap_pending_session.load(Ordering::Acquire) == target.raw() {
            self.snap_pending_session.store(0, Ordering::Release);
        }
        if self.rename.as_ref().is_some_and(|r| r.session_id == target) {
            self.rename = None;
        }
        if self
            .pending_close
            .as_ref()
            .is_some_and(|p| p.session_id == target)
        {
            self.pending_close = None;
        }
        {
            let mut guard = self
                .pending_paste
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if guard.as_ref().is_some_and(|p| p.session_id == target) {
                *guard = None;
            }
        }
        {
            let mut hit = self.hit_pane.lock().unwrap_or_else(PoisonError::into_inner);
            if *hit == Some(target) {
                *hit = None;
            }
        }
        self.last_synced_resize = None;
        if self.selection_session == Some(target) {
            self.selection.clear();
            self.selection_session = None;
        }
    }

    /// Projects open tab descriptors preserving `tab_order` across in-place session restarts.
    pub(super) fn ordered_session_summaries(&self) -> Vec<(TerminalSessionId, String, bool)> {
        let active = self.manager.active_session_id();
        let open: Vec<TerminalSessionSummary> = self
            .manager
            .summaries()
            .into_iter()
            .filter(TerminalSessionSummary::is_open)
            .collect();
        let mut ordered = Vec::with_capacity(open.len());
        let mut seen = BTreeSet::new();
        for &id in &self.tab_order {
            if let Some(summary) = open.iter().find(|s| s.id() == id) {
                ordered.push(summary);
                seen.insert(id);
            }
        }
        for summary in &open {
            if seen.insert(summary.id()) {
                ordered.push(summary);
            }
        }
        ordered
            .into_iter()
            .enumerate()
            .map(|(index, summary)| {
                let label = self
                    .custom_titles
                    .get(&summary.id())
                    .cloned()
                    .unwrap_or_else(|| {
                        let short = concise_shell_label(summary.title());
                        format!("{short} {}", index + 1)
                    });
                (summary.id(), label, active == Some(summary.id()))
            })
            .collect()
    }
}
