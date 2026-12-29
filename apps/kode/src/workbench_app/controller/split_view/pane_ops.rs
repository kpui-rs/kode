// @author kongweiguang
#![deny(unsafe_code)]

//! Split pane commands, divider ratio management, independent wheel scroll, and per-view lookups.

use kode_core::services::{OpenDocument, ViewId};

use super::KodeWorkbench;
use super::super::split_groups::EditorGroupId;
#[cfg(test)]
use super::super::split_groups::MIN_EDITOR_PANE_PX;
use super::super::split_groups::SplitAxisKind;

impl KodeWorkbench {
    /// Splits horizontally (Left/Right) opening the active document in the Secondary pane.
    pub(crate) fn split_right(&mut self) -> Result<(), String> {
        self.open_active_in_split_axis(SplitAxisKind::Horizontal)
    }

    /// Splits vertically (Top/Bottom) opening the active document in the Secondary pane.
    pub(crate) fn split_down(&mut self) -> Result<(), String> {
        self.open_active_in_split_axis(SplitAxisKind::Vertical)
    }

    fn open_active_in_split_axis(&mut self, axis: SplitAxisKind) -> Result<(), String> {
        let Some(source_view) = self.active_view_id() else {
            return Err("there is no active document to split".to_string());
        };
        let Some((doc_id, resource_id)) = self
            .registry
            .view(source_view)
            .map(|v| (v.document_id(), v.resource_id()))
        else {
            return Err("active document is unavailable".to_string());
        };
        // Sync live registry tabs before splitting so shortcut-driven splits preserve Primary tabs.
        self.sync_split_layout();
        self.w8.split.set_axis(axis);
        let plan = self
            .w8
            .split
            .open_in_secondary_split(doc_id, Some(source_view), |vid| {
                self.registry.view(vid).map(|v| v.document_id())
            });
        let target_view = if let Some(existing) = plan.reuse_existing_view {
            existing
        } else {
            let new_view = self
                .registry
                .open_view(resource_id)
                .map_err(|e| format!("split view could not be opened: {e}"))?
                .view_id();
            let seed = self
                .view_states
                .get(&source_view)
                .copied()
                .unwrap_or_default();
            self.view_states.insert(new_view, seed);
            new_view
        };
        self.w8.split.commit_secondary_split_view(target_view);
        self.activate_view(target_view)?;
        self.bump_tabs_gen();
        Ok(())
    }

    /// Focuses an existing view for `canonical_path` (preferring the focused split group) or opens
    /// a new document routed into the currently focused split pane.
    pub(crate) fn focus_or_open_file_in_active_pane(
        &mut self,
        canonical_path: &std::path::Path,
        relative: String,
    ) -> Result<OpenDocument, String> {
        let preferred = self.existing_view_for_path_in_active_group(canonical_path);
        let opened = match self
            .registry
            .focus_existing_file_preferred(canonical_path, preferred)
            .map_err(|error| format!("document view focus failed: {error}"))?
        {
            Some(existing) => existing,
            None => {
                let opened = self
                    .registry
                    .open_file(canonical_path, relative)
                    .map_err(|error| format!("document buffer could not be opened: {error}"))?;
                self.record_document_disk_stamp(opened.document_id(), canonical_path);
                opened
            }
        };
        self.sync_split_after_view_change();
        Ok(opened)
    }

    /// Returns the view inside the currently focused split group referencing `canonical_path`.
    pub(crate) fn existing_view_for_path_in_active_group(
        &self,
        canonical_path: &std::path::Path,
    ) -> Option<ViewId> {
        if !self.w8.split.split_active {
            return None;
        }
        let key = kode_core::services::ResourceKey::File(canonical_path.to_path_buf());
        let doc_id = self.registry.document_for_key(&key)?.document_id();
        let active = self.w8.split.active_group;
        self.w8
            .split
            .group(active)
            .tab_order
            .iter()
            .copied()
            .find(|&vid| {
                self.registry
                    .view(vid)
                    .is_some_and(|entry| entry.document_id() == doc_id)
            })
    }

    /// Reconciles `w8.split` after registry mutations whenever split mode is active.
    pub(crate) fn sync_split_after_view_change(&mut self) {
        if self.w8.split.split_active {
            self.sync_split_layout();
        }
    }

    /// Replaces a loading placeholder view inside `w8.split` so async completion never collapses
    /// a split pane whose only tab was the placeholder.
    pub(crate) fn replace_placeholder_in_split(&mut self, old_view: ViewId, new_view: ViewId) {
        if !self.w8.split.split_active {
            return;
        }
        if let Some(group_id) = self.w8.split.group_for_view(old_view) {
            let group = match group_id {
                EditorGroupId::Primary => &mut self.w8.split.primary,
                EditorGroupId::Secondary => &mut self.w8.split.secondary,
            };
            let has_new = group.tab_order.contains(&new_view);
            if let Some(idx) = group.tab_order.iter().position(|&v| v == old_view) {
                if has_new {
                    group.tab_order.remove(idx);
                } else {
                    group.tab_order[idx] = new_view;
                }
            }
            if group.active_view == Some(old_view) {
                group.active_view = Some(new_view);
            }
            self.w8.split.active_group = group_id;
        }
        self.sync_split_layout();
    }

    /// Merges all Secondary pane tabs back into Primary and collapses the split cleanly.
    pub(crate) fn close_split(&mut self) -> Result<(), String> {
        if !self.w8.split.close_split() {
            return Ok(());
        }
        if let Some(vid) = self.w8.split.active_view() {
            self.activate_view(vid)?;
        }
        self.bump_tabs_gen();
        Ok(())
    }

    /// Moves the focused pane's active tab to the opposite pane, auto-collapsing empty panes.
    pub(crate) fn move_active_tab_to_other_pane(&mut self) -> Result<(), String> {
        if self.w8.split.move_active_tab_to_other_group().is_none() {
            return Ok(());
        }
        if let Some(vid) = self.w8.split.active_view() {
            self.activate_view(vid)?;
        }
        self.bump_tabs_gen();
        Ok(())
    }

    /// Moves focus to the next split pane in the active 2-pane facade.
    ///
    /// Note: `SplitLayoutState` holds at most two panes (`Primary` / `Secondary`), so cycling
    /// forward and backward both toggle `active_group`; arbitrary N-pane trees use
    /// `SplitTreeState::cycle_focus(true / false)`.
    pub(crate) fn focus_next_pane(&mut self) -> Result<(), String> {
        if self.w8.split.cycle_group()
            && let Some(vid) = self.w8.split.active_view()
        {
            self.activate_view(vid)?;
        }
        Ok(())
    }

    /// Moves focus to the previous split pane in the active 2-pane facade (symmetric with
    /// `focus_next_pane` on 2 panes; N-pane trees use `SplitTreeState::cycle_focus(false)`).
    pub(crate) fn focus_prev_pane(&mut self) -> Result<(), String> {
        self.focus_next_pane()
    }

    /// Updates the editor split divider ratio while keeping both panes at least `160 px`.
    #[cfg(test)]
    pub(crate) fn set_split_ratio_for_span(&mut self, ratio: f32, span_px: f32) -> f32 {
        self.w8
            .split
            .set_ratio_for_span(ratio, span_px, MIN_EDITOR_PANE_PX)
    }

    /// Resets the editor split divider ratio to `0.5` (double-click behavior).
    #[cfg(test)]
    pub(crate) fn reset_split_ratio(&mut self) -> f32 {
        self.w8.split.reset_ratio()
    }

    /// Scrolls the hovered split pane independently without stealing active keyboard focus.
    pub(crate) fn scroll_pane_by_lines(
        &mut self,
        group: EditorGroupId,
        delta_lines: f64,
        visible_lines: usize,
    ) -> bool {
        let Some(vid) = self.w8.split.active_view_in(group) else {
            return false;
        };
        let Some(view_entry) = self.registry.view(vid) else {
            return false;
        };
        let Some(doc) = self.registry.document(view_entry.document_id()) else {
            return false;
        };
        let total = self.editor.folding_for_view(vid).map_or_else(
            || doc.buffer().line_count(),
            |m| {
                let rows = m.display_row_count();
                if rows == 0 {
                    doc.buffer().line_count()
                } else {
                    rows
                }
            },
        );
        let max_scroll = total.saturating_sub(visible_lines.max(1) as u64);
        let entry = self.view_states.entry(vid).or_default();
        let before = entry.scroll_line;
        let next = (before as f64 + delta_lines)
            .round()
            .clamp(0.0, max_scroll as f64) as u64;
        entry.scroll_line = next;
        next != before
    }

    /// Resolves `[line_start, line_end]` byte bounds for a specific `ViewId`'s document.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn line_byte_range_for_specific_view(
        &self,
        view_id: ViewId,
        line_number: u64,
    ) -> Option<(u64, u64)> {
        if line_number == 0 {
            return None;
        }
        let doc_id = self.registry.view(view_id)?.document_id();
        let buffer = self.registry.document(doc_id)?.buffer();
        let line0 = line_number.saturating_sub(1);
        if line0 >= buffer.line_count() {
            return None;
        }
        let start = buffer.line_to_offset(line0).ok()?.0;
        let next_start = if line0.saturating_add(1) < buffer.line_count() {
            buffer
                .line_to_offset(line0.saturating_add(1))
                .map_or(buffer.len(), |o| o.0)
        } else {
            buffer.len()
        };
        let mut end = next_start;
        if end > start
            && let Ok(bytes) = buffer.read_range(
                kode_buffer::ByteOffset(end.saturating_sub(2)),
                kode_buffer::ByteOffset(end),
            )
        {
            if bytes.ends_with(b"\r\n") {
                end = end.saturating_sub(2);
            } else if bytes.ends_with(b"\n") {
                end = end.saturating_sub(1);
            }
        }
        Some((start, end.max(start)))
    }

    /// Returns the horizontal scroll byte offset for `line_number` in `view_id`.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn line_scroll_byte_offset_for_specific_view(
        &self,
        view_id: ViewId,
        line_number: u64,
    ) -> Option<usize> {
        let (start, end) = self.line_byte_range_for_specific_view(view_id, line_number)?;
        let vstate = self.view_states.get(&view_id).copied().unwrap_or_default();
        if vstate.scroll_col == 0 {
            return Some(0);
        }
        let doc_id = self.registry.view(view_id)?.document_id();
        let buffer = self.registry.document(doc_id)?.buffer();
        let raw = buffer
            .read_range(kode_buffer::ByteOffset(start), kode_buffer::ByteOffset(end))
            .ok()?;
        let text = String::from_utf8_lossy(&raw);
        let bounds = kpui::types::text_span::compute_grapheme_boundaries(&text);
        let idx = vstate.scroll_col.min(bounds.len().saturating_sub(1));
        Some(bounds[idx])
    }

    /// Returns visible 1-based physical line numbers currently projected for `group`.
    #[must_use]
    pub(crate) fn visible_line_numbers_for_group(&self, group: EditorGroupId) -> Vec<u64> {
        let Some(vid) = self.w8.split.active_view_in(group) else {
            return Vec::new();
        };
        let Some(doc_id) = self.registry.view(vid).map(|v| v.document_id()) else {
            return Vec::new();
        };
        let Some(doc) = self.registry.document(doc_id) else {
            return Vec::new();
        };
        let vstate = self.view_states.get(&vid).copied().unwrap_or_default();
        let visible = self.visible_lines_count().max(1);
        let folding = self.editor.folding_for_view(vid);
        let total_display = folding.map_or_else(
            || doc.buffer().line_count(),
            |m| {
                let rows = m.display_row_count();
                if rows == 0 {
                    doc.buffer().line_count()
                } else {
                    rows
                }
            },
        );
        let start_row = vstate.scroll_line.min(total_display.saturating_sub(1));
        let mut out = Vec::with_capacity(visible as usize);
        match folding {
            Some(map) => {
                let mut row = start_row;
                while row < total_display && (out.len() as u64) < visible {
                    if let Some(physical) = map.physical_line(row) {
                        out.push(physical.saturating_add(1));
                    }
                    row = row.saturating_add(1);
                }
            }
            None => {
                let end = doc
                    .buffer()
                    .line_count()
                    .min(start_row.saturating_add(visible));
                out.extend((start_row..end).map(|l| l.saturating_add(1)));
            }
        }
        out
    }
}
