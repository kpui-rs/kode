// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit workspace trust state backed by the frozen KH-01 trust contract.

use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::services::{TaskDescriptor, TaskError, WorkspaceTrust};

/// Shared trust state; only an explicit host action changes an untrusted workspace.
#[derive(Clone, Debug)]
pub struct WorkspaceTrustManager {
    state: Arc<RwLock<WorkspaceTrust>>,
}

impl Default for WorkspaceTrustManager {
    /// Creates a manager that blocks executable contributions by default.
    fn default() -> Self {
        Self::new(WorkspaceTrust::Untrusted)
    }
}

impl WorkspaceTrustManager {
    /// Creates a manager with the supplied frozen trust state.
    #[must_use]
    pub fn new(initial: WorkspaceTrust) -> Self {
        Self {
            state: Arc::new(RwLock::new(initial)),
        }
    }

    /// Returns the current host trust decision.
    #[must_use]
    pub fn current(&self) -> WorkspaceTrust {
        *read(&self.state)
    }

    /// Records explicit user approval for executable workspace contributions.
    pub fn trust_workspace(&self) {
        *write(&self.state) = WorkspaceTrust::Trusted;
    }

    /// Revokes trust and immediately blocks later task authorization checks.
    pub fn revoke_trust(&self) {
        *write(&self.state) = WorkspaceTrust::Untrusted;
    }

    /// Applies the frozen task contract without launching a process.
    pub fn authorize_task(&self, descriptor: &TaskDescriptor) -> Result<(), TaskError> {
        descriptor.authorize_launch(self.current())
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

    /// Confirms parsing a descriptor does not grant trust or authorize execution.
    #[test]
    fn untrusted_workspace_requires_explicit_trust_for_task_authorization() {
        let task = TaskDescriptor {
            id: "build".to_owned(),
            executable: "cargo".to_owned(),
            arguments: vec!["build".to_owned()],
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
}
