// @author kongweiguang
#![deny(unsafe_code)]

//! Right-top Toast notification stack (max 4 visible), `progress_key` coalescing,
//! hover-paused auto-expiry, and 200-entry Notifications Center history drawer.

use std::collections::VecDeque;

/// Shared `progress_key` linking background Git progress notices to their completion toasts.
pub(crate) const GIT_BG_PROGRESS_KEY: &str = "git:bg-op";

/// Maximum simultaneously expanded Toast cards anchored at the right edge.
pub(crate) const MAX_VISIBLE_TOASTS: usize = 4;
/// Maximum retained entries inside the Notifications Center history drawer.
pub(crate) const MAX_NOTIFICATION_HISTORY: usize = 200;
/// Auto-dismiss timeout for Info and Success notifications.
pub(crate) const TOAST_INFO_EXPIRE_MS: u64 = 4_000;
/// Auto-dismiss timeout for Warning notifications.
pub(crate) const TOAST_WARN_EXPIRE_MS: u64 = 6_000;

/// Semantic severity level driving Toast icon color and auto-expiry policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ToastSeverity {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastSeverity {
    /// Returns the default auto-dismiss duration, or `None` when sticky until user dismissal.
    #[must_use]
    pub(crate) const fn default_ttl_ms(self, has_actions: bool) -> Option<u64> {
        if has_actions {
            return None;
        }
        match self {
            Self::Info | Self::Success => Some(TOAST_INFO_EXPIRE_MS),
            Self::Warning => Some(TOAST_WARN_EXPIRE_MS),
            Self::Error => None,
        }
    }

    /// Returns a concise display tag for history drawer filtering.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Success => "OK",
            Self::Warning => "WARN",
            Self::Error => "ERR",
        }
    }

    /// Returns the localized Toast header key corresponding to this severity.
    #[must_use]
    pub(crate) const fn title_key(self) -> &'static str {
        match self {
            Self::Info => "common-notice-title",
            Self::Success => "common-toast-title-success",
            Self::Warning => "common-toast-title-warning",
            Self::Error => "common-toast-title-error",
        }
    }
}

/// Optional primary or secondary button embedded inside a Toast card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToastAction {
    pub(crate) label: String,
    pub(crate) command_id: String,
    pub(crate) primary: bool,
}

/// One Toast notification or archived Notifications Center record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NotificationItem {
    pub(crate) id: u64,
    pub(crate) progress_key: Option<String>,
    pub(crate) severity: ToastSeverity,
    pub(crate) title: String,
    pub(crate) body: String,
    /// Optional normalized completion fraction (`0.0..=1.0`).
    pub(crate) progress: Option<f32>,
    pub(crate) actions: Vec<ToastAction>,
    pub(crate) created_at_ms: u64,
    pub(crate) expires_at_ms: Option<u64>,
    pub(crate) source: &'static str,
    pub(crate) read: bool,
    pub(crate) dismissed: bool,
}

/// Parameters supplied when publishing a notification into [`NotificationStore`].
#[derive(Clone, Debug)]
pub(crate) struct NotificationRequest {
    pub(crate) progress_key: Option<String>,
    pub(crate) severity: ToastSeverity,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) progress: Option<f32>,
    pub(crate) actions: Vec<ToastAction>,
    pub(crate) source: &'static str,
}

/// Stateful queue backing both the right-top Toast stack and the 200-entry history drawer.
#[derive(Clone, Debug)]
pub(crate) struct NotificationStore {
    next_id: u64,
    /// Active floating Toasts in display order (newest pushed to back, capped when rendered).
    active: Vec<NotificationItem>,
    /// Bounded 200-entry history ring (newest first via `push_front`).
    history: VecDeque<NotificationItem>,
    pub(crate) drawer_open: bool,
    pub(crate) severity_filter: Option<ToastSeverity>,
    hovered_toast_id: Option<u64>,
    /// Wall-clock timestamp when the current hover pause started so expiry resumes cleanly.
    hover_started_ms: Option<u64>,
    last_bridged_notice: Option<String>,
}

impl NotificationStore {
    /// Creates an empty notification queue and history drawer.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            next_id: 1,
            active: Vec::new(),
            history: VecDeque::new(),
            drawer_open: false,
            severity_filter: None,
            hovered_toast_id: None,
            hover_started_ms: None,
            last_bridged_notice: None,
        }
    }

    /// Publishes a notification, updating in place when an active entry shares `progress_key`.
    pub(crate) fn push(&mut self, req: NotificationRequest, now_ms: u64) -> u64 {
        let clamped_progress = req.progress.map(|p| p.clamp(0.0, 1.0));
        let has_actions = !req.actions.is_empty();
        let ttl = req.severity.default_ttl_ms(has_actions);
        let expires_at_ms = ttl.map(|d| now_ms.saturating_add(d));

        let existing_idx = if let Some(ref key) = req.progress_key {
            self.active
                .iter()
                .position(|item| item.progress_key.as_deref() == Some(key.as_str()))
        } else {
            // Collapse identical active notices (e.g. repeated corrupt-settings clicks) in place.
            self.active.iter().position(|item| {
                item.progress_key.is_none()
                    && item.severity == req.severity
                    && item.title == req.title
                    && item.body == req.body
            })
        };
        if let Some(idx) = existing_idx {
            let existing = &mut self.active[idx];
            existing.severity = req.severity;
            existing.title = req.title;
            existing.body = req.body;
            existing.progress = clamped_progress;
            existing.actions = req.actions;
            existing.expires_at_ms = expires_at_ms;
            existing.source = req.source;
            let updated_id = existing.id;
            let snapshot = existing.clone();
            if self.hovered_toast_id == Some(updated_id) {
                self.hover_started_ms = Some(now_ms);
            }
            self.upsert_history(snapshot);
            return updated_id;
        }

        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let item = NotificationItem {
            id,
            progress_key: req.progress_key,
            severity: req.severity,
            title: req.title,
            body: req.body,
            progress: clamped_progress,
            actions: req.actions,
            created_at_ms: now_ms,
            expires_at_ms,
            source: req.source,
            read: false,
            dismissed: false,
        };
        self.active.push(item.clone());
        self.upsert_history(item);
        id
    }

    /// Bridges legacy single-string `shell.notice` writes into the structured queue without duplicates.
    pub(crate) fn bridge_legacy_notice(&mut self, notice: Option<&str>, now_ms: u64) {
        let Some(text) = notice.filter(|s| !s.is_empty()) else {
            self.last_bridged_notice = None;
            return;
        };
        if self.last_bridged_notice.as_deref() == Some(text) {
            return;
        }
        self.last_bridged_notice = Some(text.to_owned());
        let body = elide_notice_body(text, 96);
        let severity = classify_legacy_notice(text);
        let progress_key = is_background_progress_notice(text).then(|| GIT_BG_PROGRESS_KEY.to_owned());
        let _ = self.push(
            NotificationRequest {
                progress_key,
                severity,
                title: crate::workbench_app::i18n::tr(severity.title_key()),
                body,
                progress: None,
                actions: Vec::new(),
                source: "System",
            },
            now_ms,
        );
    }

    /// Publishes a notice with an explicit severity and marks it bridged so `reduce.rs` does not duplicate it.
    pub(crate) fn push_bridged_notice(
        &mut self,
        severity: ToastSeverity,
        text: &str,
        source: &'static str,
        now_ms: u64,
    ) {
        self.push_bridged_notice_with_key(severity, text, source, None, now_ms);
    }

    /// Publishes a bridged notice tagged with an optional `progress_key` so completion toasts
    /// automatically replace matching in-progress notices instead of stacking beneath them.
    pub(crate) fn push_bridged_notice_with_key(
        &mut self,
        severity: ToastSeverity,
        text: &str,
        source: &'static str,
        progress_key: Option<&str>,
        now_ms: u64,
    ) {
        if text.is_empty() {
            return;
        }
        self.last_bridged_notice = Some(text.to_owned());
        let body = elide_notice_body(text, 96);
        let key = progress_key
            .map(str::to_owned)
            .or_else(|| is_background_progress_notice(text).then(|| GIT_BG_PROGRESS_KEY.to_owned()));
        let _ = self.push(
            NotificationRequest {
                progress_key: key,
                severity,
                title: crate::workbench_app::i18n::tr(severity.title_key()),
                body,
                progress: None,
                actions: Vec::new(),
                source,
            },
            now_ms,
        );
    }

    /// Records which Toast is currently hovered and pauses/resumes its expiry clock.
    ///
    /// Returns `true` when the hovered identity changed so the caller can schedule a wake or
    /// re-emit if needed. When leaving a toast, the time spent hovered is added back to its
    /// deadline so remaining time resumes instead of expiring immediately.
    pub(crate) fn update_hover(&mut self, toast_id: Option<u64>, now_ms: u64) -> bool {
        if self.hovered_toast_id == toast_id {
            return false;
        }
        if let Some(previous) = self.hovered_toast_id
            && let Some(started) = self.hover_started_ms
            && let Some(item) = self.active.iter_mut().find(|item| item.id == previous)
            && let Some(deadline) = item.expires_at_ms
        {
            item.expires_at_ms = Some(deadline.saturating_add(now_ms.saturating_sub(started)));
        }
        self.hovered_toast_id = toast_id;
        self.hover_started_ms = toast_id.map(|_| now_ms);
        true
    }

    /// Test-only convenience wrapper preserving the original hover hook contract.
    #[cfg(test)]
    pub(crate) fn set_hovered(&mut self, toast_id: Option<u64>) {
        let _ = self.update_hover(toast_id, 0);
    }

    /// Returns the currently hovered Toast identity for hover-pause regression tests.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn hovered_toast_id(&self) -> Option<u64> {
        self.hovered_toast_id
    }

    /// Returns the earliest pending auto-dismiss deadline for non-hovered toasts.
    #[must_use]
    pub(crate) fn next_expiry_ms(&self) -> Option<u64> {
        self.active
            .iter()
            .filter(|item| self.hovered_toast_id != Some(item.id))
            .filter_map(|item| item.expires_at_ms)
            .min()
    }

    /// Returns a cloned action descriptor for a live Toast so reducers can execute and dismiss it.
    #[must_use]
    pub(crate) fn action_for(&self, id: u64, index: usize) -> Option<ToastAction> {
        self.active
            .iter()
            .find(|item| item.id == id)
            .and_then(|item| item.actions.get(index))
            .cloned()
    }

    /// Dismisses expired Toasts while keeping hovered, sticky, and action-bearing cards open.
    pub(crate) fn tick(&mut self, now_ms: u64) -> usize {
        let hovered = self.hovered_toast_id;
        if hovered.is_some() && self.hover_started_ms.is_none() {
            self.hover_started_ms = Some(now_ms);
        }
        let before = self.active.len();
        self.active.retain(|item| {
            if hovered == Some(item.id) {
                return true;
            }
            match item.expires_at_ms {
                Some(deadline) => now_ms < deadline,
                None => true,
            }
        });
        if let Some(id) = hovered
            && !self.active.iter().any(|item| item.id == id)
        {
            self.hovered_toast_id = None;
            self.hover_started_ms = None;
        }
        before.saturating_sub(self.active.len())
    }

    /// Returns up to [`MAX_VISIBLE_TOASTS`] newest active cards plus the overflow collapsed count.
    #[must_use]
    pub(crate) fn visible_toasts(&self) -> (Vec<&NotificationItem>, usize) {
        let total = self.active.len();
        let overflow = total.saturating_sub(MAX_VISIBLE_TOASTS);
        let skip = total.saturating_sub(MAX_VISIBLE_TOASTS);
        let slice = self.active.iter().skip(skip).rev().collect();
        (slice, overflow)
    }

    /// Dismisses a single active Toast while retaining its history drawer record.
    pub(crate) fn dismiss(&mut self, id: u64) -> bool {
        let before = self.active.len();
        self.active.retain(|item| item.id != id);
        if self.hovered_toast_id == Some(id) {
            self.hovered_toast_id = None;
            self.hover_started_ms = None;
        }
        if let Some(entry) = self.history.iter_mut().find(|item| item.id == id) {
            entry.dismissed = true;
            entry.read = true;
        }
        before != self.active.len()
    }

    /// Returns history drawer entries filtered by severity (newest first).
    #[must_use]
    pub(crate) fn filtered_history(&self) -> Vec<&NotificationItem> {
        self.history
            .iter()
            .filter(|item| self.severity_filter.is_none_or(|f| item.severity == f))
            .collect()
    }

    /// Returns total entries stored in the bounded 200-entry history ring.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Returns total unread notifications shown on the right-stripe Notifications bell badge.
    #[must_use]
    pub(crate) fn unread_count(&self) -> usize {
        self.history.iter().filter(|item| !item.read).count()
    }

    /// Marks every archived notification as read when the user opens the history drawer.
    pub(crate) fn mark_all_read(&mut self) {
        for item in &mut self.history {
            item.read = true;
        }
    }

    /// Clears the history drawer records.
    pub(crate) fn clear_history(&mut self) {
        self.history.clear();
    }

    fn upsert_history(&mut self, item: NotificationItem) {
        if let Some(pos) = self.history.iter().position(|existing| existing.id == item.id) {
            let _ = self.history.remove(pos);
        }
        self.history.push_front(item);
        while self.history.len() > MAX_NOTIFICATION_HISTORY {
            let _ = self.history.pop_back();
        }
    }
}

impl Default for NotificationStore {
    fn default() -> Self {
        Self::new()
    }
}

use super::notification_classify::classify_legacy_notice;

/// Detects background Git progress notices so they share [`GIT_BG_PROGRESS_KEY`] for in-place
/// replacement when the operation completes.
fn is_background_progress_notice(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with("Running ") && trimmed.contains("in background"))
        || trimmed.contains("后台运行")
        || trimmed.contains("后台执行")
}

/// Elides long legacy notice strings cleanly on a UTF-8 char boundary so toasts never clip.
fn elide_notice_body(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_active_notices_collapse_and_long_bodies_elide() {
        let mut store = NotificationStore::new();
        let req = || NotificationRequest {
            progress_key: None,
            severity: ToastSeverity::Info,
            title: "Notice".to_owned(),
            body: "Cannot parse settings; write aborted.".to_owned(),
            progress: None,
            actions: Vec::new(),
            source: "System",
        };
        let id1 = store.push(req(), 100);
        let id2 = store.push(req(), 500);
        assert_eq!(id1, id2);
        assert_eq!(store.visible_toasts().0.len(), 1);
        assert_eq!(store.history_len(), 1);

        let long_msg = "x".repeat(160);
        store.bridge_legacy_notice(Some(&long_msg), 900);
        let body = &store
            .visible_toasts()
            .0
            .iter()
            .find(|t| t.body.ends_with('…'))
            .unwrap_or_else(|| panic!("expected elided toast"))
            .body;
        assert_eq!(body.chars().count(), 96);
        assert!(body.ends_with('…'));
    }
}
