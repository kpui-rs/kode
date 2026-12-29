// @author kongweiguang
#![deny(unsafe_code)]

//! Lifecycle transitions, crash observation, idle shutdown, and missing-server guidance.

use std::time::{Duration, Instant};

use kode_lsp::{IDLE_SHUTDOWN_SECS, LspLifecycleState};

use super::{LspIntegration, LspServerStatus};

impl LspIntegration {
    /// Records the language this integration was launched for (used by missing-server details).
    pub(crate) fn set_language(&mut self, language: &str) {
        self.language = Some(language.to_owned());
    }

    /// Returns the unified lifecycle state for statusbar and details surfaces.
    #[must_use]
    #[allow(dead_code, reason = "Consumed by status details popover")]
    pub(crate) const fn lifecycle(&self) -> LspLifecycleState {
        self.lifecycle
    }

    /// Overrides the lifecycle state while a crash-recovery driver owns the transition.
    pub(crate) fn set_lifecycle(&mut self, lifecycle: LspLifecycleState) {
        self.lifecycle = lifecycle;
    }

    /// Marks the integration as waiting for a missing server without raising a failure status.
    ///
    /// Missing servers (such as Markdown, TOML, or `.gitignore`) are expected states and must not
    /// surface a red `Fault` indicator in the status bar; `missing_server_hint()` remains available
    /// when a user explicitly invokes an LSP action or opens status details.
    pub(crate) fn note_missing(&mut self, language: &str) {
        self.language = Some(language.to_owned());
        self.lifecycle = LspLifecycleState::NotInstalled;
        if matches!(
            self.status,
            LspServerStatus::Failed(_) | LspServerStatus::Running(_)
        ) {
            self.status = if self.enabled {
                LspServerStatus::Idle
            } else {
                LspServerStatus::Disabled
            };
        }
        self.notify_wake();
    }

    /// Records a bounded launch or handshake failure for display in status details.
    pub(crate) fn note_failure(&mut self, language: &str, reason: &str) {
        self.language = Some(language.to_owned());
        self.lifecycle = LspLifecycleState::Stopped;
        self.status = LspServerStatus::Failed(reason.to_owned());
        self.notify_wake();
    }

    /// Detects an unexpected server exit once and reports it so the controller can back off.
    pub(crate) fn observe_session(&mut self) -> bool {
        if !self.lifecycle.is_running() || self.session.is_connected() {
            return false;
        }
        self.lifecycle = LspLifecycleState::Crashed { attempt: 1 };
        self.status = LspServerStatus::Failed(self.crash_detail());
        self.initialized = false;
        self.notify_wake();
        true
    }

    /// Formats a bounded stderr tail, never dumping arbitrary server output into the UI.
    fn crash_detail(&self) -> String {
        let tail = self
            .stdio
            .as_ref()
            .map(|transport| transport.stderr_tail())
            .unwrap_or_default();
        let trimmed = tail.trim();
        if trimmed.is_empty() {
            "Language server exited unexpectedly".to_owned()
        } else {
            let bounded: String = trimmed.chars().take(512).collect();
            format!("Language server exited: {bounded}")
        }
    }

    /// Returns a missing-server explanation with a safe install command and settings entry.
    pub(crate) fn missing_server_hint(&self) -> Option<String> {
        let language = self.language.as_deref()?;
        let hint = kode_lsp::missing_server_hint(language)?;
        Some(format!(
            "No language server installed for {language}. Install `{}` with `{}`, or add an entry under `{}` in settings.",
            hint.server_name, hint.install_command, hint.settings_entry
        ))
    }

    /// Stops an unused server after the idle grace window; returns whether it stopped.
    pub(crate) fn poll_idle_shutdown(&mut self, now: Instant) -> bool {
        if !self.initialized || !self.tracked.is_empty() {
            self.idle_since = None;
            return false;
        }
        let since = *self.idle_since.get_or_insert(now);
        if now.saturating_duration_since(since) < Duration::from_secs(IDLE_SHUTDOWN_SECS) {
            return false;
        }
        self.stop_external_server();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_missing_keeps_not_installed_and_clears_failed_status() {
        let mut lsp = LspIntegration::new().unwrap_or_else(|e| panic!("lsp init failed: {e}"));
        lsp.set_enabled(true);
        lsp.note_failure("rust", "boom");
        assert!(matches!(lsp.server_status(), LspServerStatus::Failed(_)));

        lsp.note_missing("markdown");
        assert_eq!(lsp.lifecycle(), LspLifecycleState::NotInstalled);
        assert!(
            !matches!(lsp.server_status(), LspServerStatus::Failed(_)),
            "missing server must never surface as Failed/Fault: {:?}",
            lsp.server_status()
        );
        assert_eq!(*lsp.server_status(), LspServerStatus::Idle);
    }
}
