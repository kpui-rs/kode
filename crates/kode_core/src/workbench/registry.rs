// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only views over one atomically published workbench generation.

use crate::services::{CommandId, ContextKeyService, TaskDescriptor, TaskError, WorkspaceTrust};

use super::config::{ExecutableDescriptor, ExecutableKind};
use super::dock::DockPreset;
use super::keymap::{KeySequence, KeymapBinding, TargetOsProfile};
use super::runtime::WorkbenchConfigStore;
use super::theme::Theme;
use super::trust::{CapabilityAuthorizationError, authorize_capability as check_capability};

/// Theme lookup and palette snapshots from the current config generation.
#[derive(Clone, Debug)]
pub struct ThemeRegistry {
    store: WorkbenchConfigStore,
}

impl ThemeRegistry {
    /// Creates a view backed by the supplied atomic configuration store.
    #[must_use]
    pub fn new(store: WorkbenchConfigStore) -> Self {
        Self { store }
    }

    /// Returns one resolved theme by stable id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Theme> {
        self.store
            .snapshot()
            .resolved
            .themes
            .get(id)
            .map(|item| item.value.clone())
    }

    /// Returns themes in stable identifier order.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Theme> {
        self.store
            .snapshot()
            .resolved
            .themes
            .values()
            .map(|item| item.value.clone())
            .collect()
    }
}

/// Context-sensitive shortcut lookup over the current config generation.
#[derive(Clone, Debug)]
pub struct KeymapRegistry {
    store: WorkbenchConfigStore,
}

impl KeymapRegistry {
    /// Creates a view backed by the supplied atomic configuration store.
    #[must_use]
    pub fn new(store: WorkbenchConfigStore) -> Self {
        Self { store }
    }

    /// Returns all effective bindings in stable chord, tier, and source order.
    #[must_use]
    pub fn bindings(&self) -> Vec<KeymapBinding> {
        let mut bindings: Vec<_> = self
            .store
            .snapshot()
            .resolved
            .keymaps
            .iter()
            .map(|item| (item.value.clone(), item.tier, item.order.clone()))
            .collect();
        bindings.sort_by(|left, right| {
            left.0
                .sequence()
                .cmp(right.0.sequence())
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| left.2.cmp(&right.2))
        });
        bindings.into_iter().map(|item| item.0).collect()
    }

    /// Resolves a chord by context and precedence without executing the command.
    #[must_use]
    pub fn resolve(
        &self,
        sequence: &KeySequence,
        context: &ContextKeyService,
    ) -> Option<CommandId> {
        self.resolve_for_os(sequence, context, TargetOsProfile::current())
    }

    /// Resolves a physical chord against bindings normalized for the selected target OS.
    #[must_use]
    pub fn resolve_for_os(
        &self,
        sequence: &KeySequence,
        context: &ContextKeyService,
        target: TargetOsProfile,
    ) -> Option<CommandId> {
        self.store
            .snapshot()
            .resolved
            .keymaps
            .iter()
            .filter(|item| {
                item.value.sequence().resolve_for_target(target) == *sequence
                    && context.evaluate(item.value.when())
            })
            .max_by(|left, right| {
                left.tier
                    .cmp(&right.tier)
                    .then_with(|| left.order.cmp(&right.order))
                    .then_with(|| left.value.command().cmp(right.value.command()))
            })
            .map(|item| item.value.command().clone())
    }
}

/// Task descriptor lookup and explicit launch authorization.
#[derive(Clone, Debug)]
pub struct TaskRegistry {
    store: WorkbenchConfigStore,
}

impl TaskRegistry {
    /// Creates a view backed by the supplied atomic configuration store.
    #[must_use]
    pub fn new(store: WorkbenchConfigStore) -> Self {
        Self { store }
    }

    /// Returns a parsed task descriptor without authorizing or launching it.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<TaskDescriptor> {
        self.store
            .snapshot()
            .resolved
            .tasks
            .get(id)
            .map(|item| item.value.clone())
    }

    /// Returns all effective task descriptors in stable id order.
    #[must_use]
    pub fn snapshot(&self) -> Vec<TaskDescriptor> {
        self.store
            .snapshot()
            .resolved
            .tasks
            .values()
            .map(|item| item.value.clone())
            .collect()
    }

    /// Reports the trust state captured when this task entered the current generation.
    #[must_use]
    pub fn was_trusted_at_publication(&self, id: &str) -> Option<bool> {
        self.store
            .snapshot()
            .resolved
            .tasks
            .get(id)
            .map(|item| item.workspace_trusted)
    }

    /// Checks the frozen KH-01 trust contract; no process is started here.
    pub fn authorize_launch(&self, id: &str, trust: WorkspaceTrust) -> Result<(), TaskError> {
        let descriptor = self.get(id).ok_or(TaskError::ProviderFailed)?;
        check_capability("tasks.*", trust).map_err(|_| TaskError::WorkspaceTrustRequired)?;
        descriptor.authorize_launch(trust)
    }

    /// Checks an arbitrary task capability at the execution boundary.
    pub fn authorize_capability(
        &self,
        capability: &str,
        trust: WorkspaceTrust,
    ) -> Result<(), CapabilityAuthorizationError> {
        check_capability(capability, trust)
    }
}

/// Stable dock preset lookup after panel, ratio, and count validation.
#[derive(Clone, Debug)]
pub struct DockPresetRegistry {
    store: WorkbenchConfigStore,
}

impl DockPresetRegistry {
    /// Creates a view backed by the supplied atomic configuration store.
    #[must_use]
    pub fn new(store: WorkbenchConfigStore) -> Self {
        Self { store }
    }

    /// Returns one validated preset by id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<DockPreset> {
        self.store
            .snapshot()
            .resolved
            .dock_presets
            .get(id)
            .map(|item| item.value.clone())
    }

    /// Returns all effective presets in stable identifier order.
    #[must_use]
    pub fn snapshot(&self) -> Vec<DockPreset> {
        self.store
            .snapshot()
            .resolved
            .dock_presets
            .values()
            .map(|item| item.value.clone())
            .collect()
    }
}

/// Parsed language-server and formatter descriptors; authorization stays separate from parsing.
#[derive(Clone, Debug)]
pub struct ExecutableRegistry {
    store: WorkbenchConfigStore,
}

impl ExecutableRegistry {
    /// Creates a view backed by the supplied atomic configuration store.
    #[must_use]
    pub fn new(store: WorkbenchConfigStore) -> Self {
        Self { store }
    }

    /// Returns a validated process descriptor without starting it.
    #[must_use]
    pub fn get(&self, kind: ExecutableKind, id: &str) -> Option<ExecutableDescriptor> {
        self.store
            .snapshot()
            .resolved
            .executables
            .get(&(kind, id.to_owned()))
            .map(|item| item.value.clone())
    }

    /// Authorizes a future launch only after an explicit trusted workspace decision.
    pub fn authorize_launch(
        &self,
        kind: ExecutableKind,
        id: &str,
        trust: WorkspaceTrust,
    ) -> Result<(), ProcessAuthorizationError> {
        if self.get(kind, id).is_none() {
            return Err(ProcessAuthorizationError::MissingDescriptor);
        }
        let capability = match kind {
            ExecutableKind::LanguageServer => "lsp.*",
            ExecutableKind::Formatter => "formatter.*",
        };
        check_capability(capability, trust)
            .map_err(|_| ProcessAuthorizationError::WorkspaceTrustRequired)
    }

    /// Checks an arbitrary process capability at the execution boundary.
    pub fn authorize_capability(
        &self,
        capability: &str,
        trust: WorkspaceTrust,
    ) -> Result<(), CapabilityAuthorizationError> {
        check_capability(capability, trust)
    }
}

/// Authorization failure for a parsed language-server or formatter descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProcessAuthorizationError {
    /// No descriptor with this kind and id is published.
    MissingDescriptor,
    /// The workspace has not received explicit trust.
    WorkspaceTrustRequired,
}
