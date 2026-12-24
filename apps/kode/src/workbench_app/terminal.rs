// @author kongweiguang

//! Decoupled multi-session terminal slot backed by `TerminalSessionManager`.

use std::sync::Arc;

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    TerminalConfirmClose, TerminalSession, TerminalSessionId, TerminalSessionLifecycle,
    TerminalSessionManager, TerminalSessionSummary,
};

/// Owns independent terminal sessions decoupled from dock visibility and panel reassignment.
#[derive(Debug)]
pub(crate) struct TerminalSlot {
    manager: TerminalSessionManager,
}

impl TerminalSlot {
    /// Starts with zero open sessions until the user opens one explicitly.
    pub(crate) fn new() -> Self {
        Self {
            manager: TerminalSessionManager::headless(),
        }
    }

    /// Starts one managed session over the requested transport without closing existing ones.
    pub(crate) fn open(
        &mut self,
        transport: TerminalTransport,
    ) -> Result<TerminalSessionId, String> {
        let id = match transport {
            TerminalTransport::Helper { command } => {
                let id = self.manager.spawn_helper_session_async(command, 80, 24);
                if !id.is_defined() {
                    return Err("terminal manager is not accepting new sessions".to_string());
                }
                id
            }
            TerminalTransport::ConPty { command } => {
                let id = self.manager.spawn_conpty_session_async(command, 80, 24);
                if !id.is_defined() {
                    return Err("terminal manager is not accepting new sessions".to_string());
                }
                id
            }
            TerminalTransport::LoopbackForTests => {
                let session = TerminalSession::loopback_for_tests(80, 24, Arc::new(|| {}));
                self.manager.insert_session(session)
            }
        };
        let _ = self.manager.set_active_session(id);
        Ok(id)
    }

    /// Closes the currently active managed session and releases its worker resources.
    pub(crate) fn close_active(&mut self) -> bool {
        let Some(active) = self.manager.active_session_id() else {
            return false;
        };
        self.manager.close_session(active).is_ok()
    }

    /// Detaches view attachment metadata without touching any live session process.
    pub(crate) fn detach_active_view(&self) {
        if let Some(active) = self.manager.active_session_id() {
            let _ = self.manager.detach_view(active);
        }
    }

    /// Returns the number of open managed sessions, including starting ones.
    pub(crate) fn open_count(&self) -> usize {
        self.manager.open_session_count()
    }

    /// Returns only sessions whose lifecycle requires B04 close confirmation.
    pub(crate) fn running_close_blockers(&self) -> Vec<TerminalSessionSummary> {
        self.manager
            .sessions_requiring_close_confirmation(TerminalConfirmClose::Running)
    }

    /// Reports the latest failed-session reason, if any open session failed to start or run.
    pub(crate) fn latest_failure(&self) -> Option<String> {
        self.manager
            .summaries()
            .into_iter()
            .rev()
            .find_map(|summary| match summary.state() {
                TerminalSessionLifecycle::Failed(reason) => Some(reason.clone()),
                _ => None,
            })
    }

    /// Reports whether at least one managed session is still open.
    pub(crate) fn is_open(&self) -> bool {
        self.open_count() > 0
    }

    /// Reports whether any managed session is still starting asynchronously.
    #[cfg(test)]
    pub(crate) fn has_starting(&self) -> bool {
        self.manager
            .summaries()
            .iter()
            .any(|s| matches!(s.state(), TerminalSessionLifecycle::Starting))
    }

    /// Exposes the underlying manager for deterministic lifecycle acceptance tests.
    #[cfg(test)]
    pub(crate) const fn manager(&self) -> &TerminalSessionManager {
        &self.manager
    }

    /// Returns a concise, lifecycle-accurate terminal label for UI chrome.
    pub(crate) fn status_label(&self) -> String {
        let summaries = self.manager.summaries();
        if summaries.is_empty() {
            return "Terminal session ready".to_string();
        }
        let mut active = 0_usize;
        let mut exited = 0_usize;
        let mut last_failed: Option<String> = None;
        for summary in &summaries {
            match summary.state() {
                TerminalSessionLifecycle::Starting
                | TerminalSessionLifecycle::Running
                | TerminalSessionLifecycle::Uncertain => active = active.saturating_add(1),
                TerminalSessionLifecycle::Exited { .. } => exited = exited.saturating_add(1),
                TerminalSessionLifecycle::Failed(reason) => {
                    last_failed = Some(reason.clone());
                }
                _ => active = active.saturating_add(1),
            }
        }
        if active > 0 {
            return match active {
                1 => "Terminal · 1 session active".to_string(),
                many => format!("Terminal · {many} sessions active"),
            };
        }
        if let Some(reason) = last_failed {
            return format!("Terminal failed · {reason}");
        }
        if exited > 0 {
            return match exited {
                1 => "Terminal · 1 session exited".to_string(),
                many => format!("Terminal · {many} sessions exited"),
            };
        }
        "Terminal session ready".to_string()
    }
}
