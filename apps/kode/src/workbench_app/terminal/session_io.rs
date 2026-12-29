// @author kongweiguang
#![deny(unsafe_code)]

//! Delta draining into mirrors plus raw input forwarding and bracketed-paste dispatch.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use kode_terminal::{CancellationToken, TerminalSessionId, TerminalSessionSummary};

use super::shell_selector::{lifecycle_detail, lifecycle_tag};
use super::{INLINE_PASTE_LIMIT_BYTES, SummaryFingerprint, TermScreenMirror, TerminalSlot};

impl TerminalSlot {
    /// Drains pending `GridDelta` updates for all open sessions into local screen mirrors.
    pub(crate) fn poll_deltas(&mut self) -> bool {
        let mut changed = self.poll_debounced_resize(std::time::Instant::now());
        self.manager.begin_drain();
        changed |= self.flush_pending_snap();
        let summaries = self.manager.summaries();
        let open_ids: BTreeSet<TerminalSessionId> = summaries
            .iter()
            .filter(|summary| summary.is_open())
            .map(TerminalSessionSummary::id)
            .collect();
        self.mirrors.retain(|id, _| open_ids.contains(id));
        if self
            .selection_session
            .is_some_and(|id| !open_ids.contains(&id))
        {
            self.selection.clear();
            self.selection_session = None;
        }

        let active_id = self.manager.active_session_id();
        for summary in &summaries {
            let id = summary.id();
            let Some(delta) = self.manager.take_delta(id) else {
                continue;
            };
            let outcome = self.apply_mirror_delta(id, active_id == Some(id), &delta);
            if outcome.applied {
                changed = true;
                if outcome.invalidate_selection
                    && (self.selection_session == Some(id) || active_id == Some(id))
                {
                    self.selection.clear();
                    self.selection_session = None;
                }
            } else if let Some(session) = self.manager.session(id) {
                let _ = session.request_full_sync();
            }
        }

        let fingerprint: SummaryFingerprint = summaries
            .iter()
            .map(|summary| {
                (
                    summary.id(),
                    lifecycle_tag(summary.state()),
                    lifecycle_detail(summary.state()),
                )
            })
            .collect();
        if fingerprint != self.last_summary_fingerprint {
            for (id, tag, _) in &fingerprint {
                if *tag == 2
                    && !self
                        .last_summary_fingerprint
                        .iter()
                        .any(|(old_id, old_tag, _)| old_id == id && *old_tag == 2)
                    && let Some(session) = self.manager.session(*id)
                {
                    let _ = session.resize(self.desired_size.0, self.desired_size.1);
                }
            }
            self.last_summary_fingerprint = fingerprint;
            changed = true;
        }

        self.manager.finish_drain(false);
        if changed {
            self.delta_gen = self.delta_gen.saturating_add(1);
        }
        changed
    }

    /// Writes raw terminal bytes and marks the active session to snap scrollback to live bottom.
    pub(crate) fn write_active_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        let Some(active) = self.manager.active_session_id() else {
            return Err("no active terminal session".to_string());
        };
        let Some(session) = self.manager.session(active) else {
            return Err("active terminal session is starting or unavailable".to_string());
        };
        session
            .feed_bytes(bytes)
            .map_err(|error| format!("terminal write failed: {error}"))?;
        self.snap_pending_session
            .store(active.raw(), Ordering::Release);
        Ok(())
    }

    /// Sends pasted text asynchronously, honoring `DEC ?2004h` bracketed-paste framing.
    ///
    /// When the payload contains newlines (`\n` or `\r`), bracketed paste is NOT active, and the
    /// user has not suppressed confirmation for the active session, this queues a compact safety
    /// confirmation modal instead of immediately writing to the PTY.
    pub(crate) fn paste_active_async(&self, text: String) {
        if text.is_empty() {
            return;
        }
        let Some(active) = self.manager.active_session_id() else {
            return;
        };
        let guard = super::dialogs::PasteGuard {
            bracketed_paste: self
                .mirrors
                .get(&active)
                .is_some_and(TermScreenMirror::is_bracketed_paste),
            suppressed: self.is_paste_confirm_suppressed(active),
        };
        if super::dialogs::needs_multiline_paste_confirm(&text, guard) {
            *self
                .pending_paste
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(super::dialogs::PendingMultilinePaste::new(active, text));
            return;
        }
        self.dispatch_paste_to_session(active, text);
    }

    /// Writes validated paste bytes to `target` without re-triggering the safety prompt.
    pub(super) fn dispatch_paste_to_session(&self, target: TerminalSessionId, text: String) {
        if text.is_empty() {
            return;
        }
        let Some(session) = self.manager.session(target) else {
            return;
        };
        let bracketed = self
            .mirrors
            .get(&target)
            .is_some_and(TermScreenMirror::is_bracketed_paste);
        let payload = kode_terminal::encode_paste(&text, bracketed);
        self.snap_pending_session
            .store(target.raw(), Ordering::Release);
        if payload.len() <= INLINE_PASTE_LIMIT_BYTES {
            match session.feed_bytes(&payload) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
        let _ = std::thread::Builder::new()
            .name("kode-terminal-paste".to_string())
            .spawn(move || {
                let cancellation = CancellationToken::new();
                let _ = session.write_paste_chunked(&payload, &cancellation);
            });
    }
}
