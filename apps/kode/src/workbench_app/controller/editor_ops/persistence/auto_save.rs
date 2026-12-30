// @author kongweiguang
#![deny(unsafe_code)]

//! Auto-save mode policy, zero-idle debounce scheduler, and tab-switch save helper.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use kode_core::services::DocumentId;

use super::super::super::KodeWorkbench;

/// Default delay for `files.autoSave = "afterDelay"`.
pub(crate) const DEFAULT_AUTO_SAVE_DELAY_MS: u64 = 1000;

/// Supported `files.autoSave` policies matching IDE expectations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AutoSaveMode {
    #[default]
    Off,
    OnFocusChange,
    AfterDelay {
        delay_ms: u64,
    },
}

impl AutoSaveMode {
    /// Parses a Settings string into an `AutoSaveMode`, falling back to `Off` for unknown values.
    #[must_use]
    pub(crate) fn parse(raw: &str) -> Self {
        match raw.trim() {
            "onFocusChange" | "onWindowChange" => Self::OnFocusChange,
            "afterDelay" => Self::AfterDelay {
                delay_ms: DEFAULT_AUTO_SAVE_DELAY_MS,
            },
            _ => Self::Off,
        }
    }

    /// Returns whether auto-save should run when focus leaves the window or editor tab.
    #[must_use]
    pub(crate) const fn saves_on_focus_or_tab_change(self) -> bool {
        matches!(self, Self::OnFocusChange | Self::AfterDelay { .. })
    }
}

/// Zero-idle debounce scheduler for `afterDelay` auto-save.
///
/// `next_deadline()` strictly returns `None` whenever no dirty documents are queued or the mode
/// is not `AfterDelay`, so clean idle sessions never wake the event loop.
#[derive(Clone, Debug)]
pub(crate) struct AutoSaveScheduler {
    mode: AutoSaveMode,
    pending_deadline: Option<Instant>,
    dirty_docs: BTreeSet<DocumentId>,
}

impl Default for AutoSaveScheduler {
    fn default() -> Self {
        Self::new(AutoSaveMode::Off)
    }
}

impl AutoSaveScheduler {
    /// Creates a scheduler configured with `mode` and no armed timer.
    #[must_use]
    pub(crate) fn new(mode: AutoSaveMode) -> Self {
        Self {
            mode,
            pending_deadline: None,
            dirty_docs: BTreeSet::new(),
        }
    }

    /// Returns the active auto-save policy.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn mode(&self) -> AutoSaveMode {
        self.mode
    }

    /// Switches policy and disarms any pending timer when leaving `AfterDelay`.
    pub(crate) fn set_mode(&mut self, mode: AutoSaveMode) {
        self.mode = mode;
        if !matches!(mode, AutoSaveMode::AfterDelay { .. }) {
            self.pending_deadline = None;
        }
    }

    /// Records a dirty edit and restarts the debounce window when `AfterDelay` is enabled.
    pub(crate) fn mark_dirty(&mut self, doc_id: DocumentId, now: Instant) {
        let AutoSaveMode::AfterDelay { delay_ms } = self.mode else {
            return;
        };
        self.dirty_docs.insert(doc_id);
        self.pending_deadline = Some(now + Duration::from_millis(delay_ms));
    }

    /// Removes a clean or closed document and disarms the timer when the queue becomes empty.
    pub(crate) fn clear_clean(&mut self, doc_id: DocumentId) {
        self.dirty_docs.remove(&doc_id);
        if self.dirty_docs.is_empty() {
            self.pending_deadline = None;
        }
    }

    /// Returns the next wake instant, or `None` when clean or not in `AfterDelay` mode.
    #[must_use]
    pub(crate) const fn next_deadline(&self) -> Option<Instant> {
        self.pending_deadline
    }

    /// Drains queued document IDs once the debounce deadline has elapsed.
    pub(crate) fn poll_due(&mut self, now: Instant) -> Vec<DocumentId> {
        let Some(deadline) = self.pending_deadline else {
            return Vec::new();
        };
        if now < deadline {
            return Vec::new();
        }
        self.pending_deadline = None;
        std::mem::take(&mut self.dirty_docs).into_iter().collect()
    }
}

impl KodeWorkbench {
    /// Auto-saves a single dirty file-backed document when switching away from its tab.
    ///
    /// Documents with an active external conflict are skipped so auto-save never overwrites
    /// concurrent disk changes before the user chooses how to resolve the conflict.
    pub(crate) fn auto_save_on_tab_switch(
        &mut self,
        previous_doc_id: DocumentId,
    ) -> Result<bool, String> {
        if self.w8.external_conflicts.contains_key(&previous_doc_id)
            || self.w8.missing_on_disk.contains(&previous_doc_id)
        {
            return Ok(false);
        }
        let target = self.registry.document(previous_doc_id).and_then(|entry| {
            (entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some())
                .then_some(entry.resource_id())
        });
        let Some(resource_id) = target else {
            return Ok(false);
        };
        let active_doc_id = self.registry.active_document_id();
        self.save_single_document_for_auto_save(previous_doc_id, resource_id, active_doc_id)
    }

    /// Flushes any due `afterDelay` documents through the atomic auto-save pipeline.
    pub(crate) fn poll_auto_save_due(
        &mut self,
        scheduler: &mut AutoSaveScheduler,
        now: Instant,
    ) -> Result<usize, String> {
        let due = scheduler.poll_due(now);
        if due.is_empty() {
            return Ok(0);
        }
        let active_doc_id = self.registry.active_document_id();
        let mut saved = 0_usize;
        for doc_id in due {
            if self.w8.external_conflicts.contains_key(&doc_id)
                || self.w8.missing_on_disk.contains(&doc_id)
            {
                continue;
            }
            let target = self.registry.document(doc_id).and_then(|entry| {
                (entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some())
                    .then_some(entry.resource_id())
            });
            let Some(resource_id) = target else {
                continue;
            };
            if self.save_single_document_for_auto_save(doc_id, resource_id, active_doc_id)? {
                saved = saved.saturating_add(1);
            }
        }
        Ok(saved)
    }

    /// Arms the zero-idle `afterDelay` debounce timer for the active document when enabled.
    pub(crate) fn mark_active_dirty_for_auto_save(&mut self, auto_save_enabled: bool) {
        let mode = if auto_save_enabled {
            AutoSaveMode::AfterDelay {
                delay_ms: DEFAULT_AUTO_SAVE_DELAY_MS,
            }
        } else {
            AutoSaveMode::Off
        };
        self.w8.auto_save_scheduler.set_mode(mode);
        if let Some(doc_id) = self.registry.active_document_id() {
            self.w8.auto_save_scheduler.mark_dirty(doc_id, Instant::now());
        }
    }

    /// Flushes due `afterDelay` auto-saves without allocating when no deadline is armed.
    pub(crate) fn poll_scheduled_auto_save(&mut self, now: Instant) -> bool {
        if self.w8.auto_save_scheduler.next_deadline().is_none() {
            return false;
        }
        let mut scheduler = std::mem::take(&mut self.w8.auto_save_scheduler);
        let saved = self.poll_auto_save_due(&mut scheduler, now).unwrap_or(0);
        self.w8.auto_save_scheduler = scheduler;
        saved > 0
    }
}
