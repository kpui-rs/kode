// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit workspace trust, capability checks, and revocation reconciliation.

use std::fmt;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::services::{TaskDescriptor, TaskError, WorkspaceTrust};

mod capability;
mod report;

pub use capability::{
    CapabilityAuthorizationError, RESTRICTED_CAPABILITY_KEYS, RESTRICTED_KEYS,
    RESTRICTED_SETTING_KEYS, authorize_capability, authorize_capability_for,
    is_allowed_in_untrusted_workspace, is_restricted_capability, is_restricted_key,
    is_restricted_setting,
};
pub use report::TrustRevocationReport;

/// Listener callback invoked after the trust state has already become untrusted.
type RevocationListener = Arc<dyn Fn(&TrustRevocationReport) + Send + Sync + 'static>;

struct TrustState {
    current: WorkspaceTrust,
    next_listener_id: u64,
    listeners: Vec<(u64, RevocationListener)>,
    queued_tasks: Vec<String>,
    published_actions: Vec<String>,
}

/// Shared trust state; only explicit host actions change the workspace decision.
#[derive(Clone)]
pub struct WorkspaceTrustManager {
    state: Arc<RwLock<TrustState>>,
}

impl fmt::Debug for WorkspaceTrustManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceTrustManager")
            .field("current", &self.current())
            .finish_non_exhaustive()
    }
}

impl Default for WorkspaceTrustManager {
    /// Creates a manager that blocks restricted capabilities by default.
    fn default() -> Self {
        Self::new(WorkspaceTrust::Untrusted)
    }
}

impl WorkspaceTrustManager {
    /// Creates a manager with the supplied frozen trust state.
    #[must_use]
    pub fn new(initial: WorkspaceTrust) -> Self {
        Self {
            state: Arc::new(RwLock::new(TrustState {
                current: initial,
                next_listener_id: 1,
                listeners: Vec::new(),
                queued_tasks: Vec::new(),
                published_actions: Vec::new(),
            })),
        }
    }

    /// Returns the current host trust decision.
    #[must_use]
    pub fn current(&self) -> WorkspaceTrust {
        read(&self.state).current
    }

    /// Records explicit user approval for restricted workspace capabilities.
    pub fn trust_workspace(&self) {
        write(&self.state).current = WorkspaceTrust::Trusted;
    }

    /// Revokes trust, drains queued work, and notifies listeners after releasing the state lock.
    ///
    /// Published action IDs remain registered for reconciliation. They are reported as external
    /// effects to verify or compensate, never as operations that were automatically rolled back.
    pub fn revoke_trust(&self) -> TrustRevocationReport {
        let (report, listeners) = {
            let mut state = write(&self.state);
            revoke_state(&mut state)
        };
        notify_listeners(listeners, &report);
        report
    }

    /// Registers queued work only if trust still holds under the revocation write lock.
    ///
    /// Revocation either drains this insertion or wins first and returns `WorkspaceTrustRequired`.
    pub fn register_queued_task(&self, id: impl Into<String>) -> Result<(), TaskError> {
        let mut state = write(&self.state);
        enqueue_trusted_task(&mut state, id.into())
    }

    /// Registers an already-published external action and retires any queued work with its ID.
    pub fn register_published_action(&self, id: impl Into<String>) {
        let mut state = write(&self.state);
        publish_action(&mut state, id.into());
    }

    /// Authorizes and records a queued task through the canonical task error contract.
    pub fn enqueue_authorized_task(&self, id: impl Into<String>) -> Result<(), TaskError> {
        let mut state = write(&self.state);
        enqueue_trusted_task(&mut state, id.into())
    }

    /// Authorizes and records a queued task while holding the same lock used by revocation.
    pub fn queue_task(&self, id: impl Into<String>) -> Result<(), CapabilityAuthorizationError> {
        let mut state = write(&self.state);
        enqueue_trusted_task(&mut state, id.into())
            .map_err(|_| CapabilityAuthorizationError::WorkspaceTrustRequired)
    }

    /// Atomically merges historical host operation sets and revokes them.
    ///
    /// Supplied IDs are not a new authorization path; the merge and drain share one critical section.
    pub fn revoke_trust_with(
        &self,
        queued_tasks: Vec<String>,
        published_actions: Vec<String>,
    ) -> TrustRevocationReport {
        let (report, listeners) = {
            let mut state = write(&self.state);
            for id in queued_tasks {
                push_unique(&mut state.queued_tasks, id);
            }
            for id in published_actions {
                publish_action(&mut state, id);
            }
            revoke_state(&mut state)
        };
        notify_listeners(listeners, &report);
        report
    }

    /// Adds a revocation listener and returns its stable registration identifier.
    pub fn on_revocation<F>(&self, listener: F) -> u64
    where
        F: Fn(&TrustRevocationReport) + Send + Sync + 'static,
    {
        let mut state = write(&self.state);
        let id = state.next_listener_id;
        state.next_listener_id = state.next_listener_id.saturating_add(1);
        state.listeners.push((id, Arc::new(listener)));
        id
    }

    /// Alias for host code that names listener registration explicitly.
    pub fn add_revocation_listener<F>(&self, listener: F) -> u64
    where
        F: Fn(&TrustRevocationReport) + Send + Sync + 'static,
    {
        self.on_revocation(listener)
    }

    /// Alias for host code that uses registry terminology.
    pub fn register_revocation_listener<F>(&self, listener: F) -> u64
    where
        F: Fn(&TrustRevocationReport) + Send + Sync + 'static,
    {
        self.on_revocation(listener)
    }

    /// Removes a listener and reports whether its registration existed.
    pub fn remove_revocation_listener(&self, id: u64) -> bool {
        let mut state = write(&self.state);
        let previous_len = state.listeners.len();
        state.listeners.retain(|(candidate, _)| *candidate != id);
        state.listeners.len() != previous_len
    }

    /// Marks one published action as reconciled without changing its historical report.
    pub fn acknowledge_reconciliation(&self, id: &str) {
        write(&self.state)
            .published_actions
            .retain(|candidate| candidate != id);
    }

    /// Returns currently queued operation identifiers.
    #[must_use]
    pub fn queued_tasks(&self) -> Vec<String> {
        read(&self.state).queued_tasks.clone()
    }

    /// Returns published operation identifiers still awaiting reconciliation.
    #[must_use]
    pub fn published_actions(&self) -> Vec<String> {
        read(&self.state).published_actions.clone()
    }

    /// Checks a capability against the current trust decision without executing it.
    pub fn authorize_capability(
        &self,
        capability: &str,
    ) -> Result<(), CapabilityAuthorizationError> {
        authorize_capability(capability, self.current())
    }

    /// Checks a capability against an explicit trust snapshot.
    pub fn authorize_capability_with(
        &self,
        capability: &str,
        trust: WorkspaceTrust,
    ) -> Result<(), CapabilityAuthorizationError> {
        authorize_capability(capability, trust)
    }

    /// Applies the frozen task contract through the canonical restricted-capability policy.
    pub fn authorize_task(&self, descriptor: &TaskDescriptor) -> Result<(), TaskError> {
        let trust = self.current();
        authorize_capability("tasks.*", trust).map_err(|_| TaskError::WorkspaceTrustRequired)?;
        descriptor.authorize_launch(trust)
    }
}

/// Revokes and drains state while the caller holds the write lock.
fn revoke_state(state: &mut TrustState) -> (TrustRevocationReport, Vec<RevocationListener>) {
    state.current = WorkspaceTrust::Untrusted;
    let report = TrustRevocationReport::new(
        std::mem::take(&mut state.queued_tasks),
        state.published_actions.clone(),
    );
    let listeners = state
        .listeners
        .iter()
        .map(|(_, listener)| Arc::clone(listener))
        .collect::<Vec<_>>();
    (report, listeners)
}

/// Notifies outside the state lock so listeners can safely re-enter manager methods.
fn notify_listeners(listeners: Vec<RevocationListener>, report: &TrustRevocationReport) {
    for listener in listeners {
        listener(report);
    }
}

/// Checks trust and enqueues in one critical section so revocation cannot leave orphaned work.
fn enqueue_trusted_task(state: &mut TrustState, id: String) -> Result<(), TaskError> {
    if state.current != WorkspaceTrust::Trusted {
        return Err(TaskError::WorkspaceTrustRequired);
    }
    push_unique(&mut state.queued_tasks, id);
    Ok(())
}

/// Moves an ID from pending cancellation to published reconciliation atomically.
fn publish_action(state: &mut TrustState, id: String) {
    state.queued_tasks.retain(|candidate| candidate != &id);
    push_unique(&mut state.published_actions, id);
}

/// Adds an identifier once while preserving host registration order.
fn push_unique(values: &mut Vec<String>, id: String) {
    if !values.contains(&id) {
        values.push(id);
    }
}

/// Recovers poisoned trust locks so authorization remains available after a provider panic.
fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Updates trust under the same lock observed by all runtime registry views.
fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Confirms parsing a descriptor does not grant trust or authorize execution.
    #[test]
    fn untrusted_workspace_requires_explicit_trust_for_task_authorization() {
        let task = TaskDescriptor {
            id: String::from("build"),
            executable: String::from("cargo"),
            arguments: vec![String::from("build")],
        };
        let manager = WorkspaceTrustManager::default();
        assert_eq!(
            manager.authorize_task(&task),
            Err(TaskError::WorkspaceTrustRequired)
        );
        manager.trust_workspace();
        assert_eq!(manager.authorize_task(&task), Ok(()));
        manager.revoke_trust();
        assert_eq!(
            manager.authorize_task(&task),
            Err(TaskError::WorkspaceTrustRequired)
        );
    }

    /// Confirms revocation notifies listeners and separates cancellation from reconciliation.
    #[test]
    fn revocation_notifies_and_preserves_published_reconciliation() {
        let manager = WorkspaceTrustManager::new(WorkspaceTrust::Trusted);
        let observed = Arc::new(Mutex::new(Vec::new()));
        let listener_observed = Arc::clone(&observed);
        manager.on_revocation(move |report| {
            listener_observed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(report.clone());
        });
        assert_eq!(manager.register_queued_task(String::from("build")), Ok(()));
        manager.register_published_action(String::from("push-7"));
        let report = manager.revoke_trust();
        assert_eq!(report.cancelled_queued_tasks(), &[String::from("build")]);
        assert_eq!(report.published_actions(), &[String::from("push-7")]);
        assert!(report.has_queued_cancellations());
        assert!(report.needs_reconciliation());
        assert_eq!(manager.queued_tasks(), Vec::<String>::new());
        assert_eq!(manager.published_actions(), vec![String::from("push-7")]);
        assert_eq!(
            manager.authorize_capability("terminal.shell"),
            Err(CapabilityAuthorizationError::WorkspaceTrustRequired)
        );
        assert_eq!(manager.authorize_capability("editor.fontSize"), Ok(()));
        assert_eq!(
            observed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1
        );
    }

    /// Confirms authorization cannot be reused to enqueue after revocation has drained the queue.
    #[test]
    fn authorize_revoke_then_register_queued_task_is_rejected() {
        let manager = WorkspaceTrustManager::new(WorkspaceTrust::Trusted);
        let task = TaskDescriptor {
            id: String::from("build"),
            executable: String::from("cargo"),
            arguments: vec![String::from("build")],
        };
        assert_eq!(manager.authorize_task(&task), Ok(()));
        manager.revoke_trust();
        assert_eq!(
            manager.register_queued_task(String::from("build")),
            Err(TaskError::WorkspaceTrustRequired)
        );
        assert_eq!(
            manager.enqueue_authorized_task(String::from("build")),
            Err(TaskError::WorkspaceTrustRequired)
        );
        assert_eq!(
            manager.queue_task(String::from("build")),
            Err(CapabilityAuthorizationError::WorkspaceTrustRequired)
        );
        assert!(manager.queued_tasks().is_empty());
        assert!(manager.revoke_trust().cancelled_queued_tasks().is_empty());
    }

    /// Confirms publication retires matching queued work before revocation reports the ID.
    #[test]
    fn published_action_retires_matching_queued_task_before_revocation() {
        let manager = WorkspaceTrustManager::new(WorkspaceTrust::Trusted);
        assert_eq!(manager.register_queued_task(String::from("build")), Ok(()));
        manager.register_published_action(String::from("build"));
        let report = manager.revoke_trust();
        assert!(report.cancelled_queued_tasks().is_empty());
        assert_eq!(report.published_actions(), &[String::from("build")]);
        assert!(manager.queued_tasks().is_empty());
        assert_eq!(manager.published_actions(), vec![String::from("build")]);
    }

    /// Confirms the bulk host adapter applies the same disjoint publication invariant.
    #[test]
    fn bulk_revocation_retires_published_ids_from_supplied_queue() {
        let manager = WorkspaceTrustManager::new(WorkspaceTrust::Trusted);
        let report = manager.revoke_trust_with(
            vec![String::from("build"), String::from("test")],
            vec![String::from("build"), String::from("push-7")],
        );
        assert_eq!(report.cancelled_queued_tasks(), &[String::from("test")]);
        assert_eq!(
            report.published_actions(),
            &[String::from("build"), String::from("push-7")]
        );
    }
}
