// @author kongweiguang
#![deny(unsafe_code)]

//! Namespaced command registration with owner-scoped revocation and context gating.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use super::context::{ContextKeyService, ContextPredicate};
use super::identity::{CommandId, OwnerId};
use crate::WorkspaceId;

/// Context passed to a command after host authorization and enablement checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandContext {
    /// Workspace selected by the host, when one is active.
    pub workspace: Option<WorkspaceId>,
    /// Stable scalar arguments supplied by the caller.
    pub parameters: BTreeMap<String, String>,
}

/// A command execution failure reported by its provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandExecutionError {
    /// The command rejected its current state or arguments.
    Rejected(String),
    /// The command could not complete due to an unavailable service.
    Unavailable,
}

/// A host-owned command callback.
pub type CommandCallback =
    Arc<dyn Fn(&CommandContext) -> Result<(), CommandExecutionError> + Send + Sync + 'static>;

/// A command offered for one namespace registration.
#[derive(Clone)]
pub struct CommandDefinition {
    id: CommandId,
    title: String,
    enabled_when: ContextPredicate,
    callback: CommandCallback,
}

impl std::fmt::Debug for CommandDefinition {
    /// Formats command metadata without exposing callback internals.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CommandDefinition")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("enabled_when", &self.enabled_when)
            .finish_non_exhaustive()
    }
}

impl CommandDefinition {
    /// Creates a command definition with an explicit deterministic enablement predicate.
    #[must_use]
    pub fn new(
        id: CommandId,
        title: impl Into<String>,
        enabled_when: ContextPredicate,
        callback: impl Fn(&CommandContext) -> Result<(), CommandExecutionError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            enabled_when,
            callback: Arc::new(callback),
        }
    }
}

/// Public command metadata used by palettes and command lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMetadata {
    /// Stable namespaced command identifier.
    pub id: CommandId,
    /// Human-readable title supplied by the command owner.
    pub title: String,
    /// Owner whose lease controls this command's lifetime.
    pub owner: OwnerId,
}

/// Errors raised while registering or dispatching host commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRegistryError {
    /// Namespace spelling is empty or has an invalid segment.
    InvalidNamespace,
    /// Another owner already controls this namespace.
    NamespaceOwned,
    /// A command id is outside the namespace being registered.
    NamespaceMismatch,
    /// The candidate contains the same command id more than once.
    DuplicateCommand,
    /// No registered command has the requested id.
    MissingCommand,
    /// The command's context predicate currently evaluates to false.
    Disabled,
    /// The command callback returned a provider-defined failure.
    CommandFailed(CommandExecutionError),
}

#[derive(Clone)]
struct CommandEntry {
    metadata: CommandMetadata,
    enabled_when: ContextPredicate,
    callback: CommandCallback,
}

impl std::fmt::Debug for CommandEntry {
    /// Formats command state without exposing its callback.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CommandEntry")
            .field("metadata", &self.metadata)
            .field("enabled_when", &self.enabled_when)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct CommandState {
    namespaces: BTreeMap<String, OwnerId>,
    commands: BTreeMap<CommandId, CommandEntry>,
}

/// Thread-safe command registry; a returned lease unregisters its complete namespace on drop.
#[derive(Clone, Default)]
pub struct CommandRegistry {
    state: Arc<Mutex<CommandState>>,
}

impl std::fmt::Debug for CommandRegistry {
    /// Formats the stable registered command metadata.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = lock(&self.state);
        formatter
            .debug_struct("CommandRegistry")
            .field("namespaces", &state.namespaces)
            .field("commands", &state.commands)
            .finish()
    }
}

/// RAII ownership token that removes one namespace when dropped or revoked.
#[derive(Debug)]
pub struct CommandOwnerLease {
    state: Weak<Mutex<CommandState>>,
    namespace: String,
    owner: OwnerId,
    active: bool,
}

impl CommandOwnerLease {
    /// Explicitly releases the namespace and makes later drops a no-op.
    pub fn revoke(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.active = false;
        self.state
            .upgrade()
            .is_some_and(|state| remove_namespace(&mut lock(&state), &self.namespace, self.owner))
    }
}

impl Drop for CommandOwnerLease {
    /// Removes commands still owned by this lease.
    fn drop(&mut self) {
        let _ = self.revoke();
    }
}

impl CommandRegistry {
    /// Registers a complete namespace atomically and returns its revocation lease.
    pub fn register_namespace(
        &self,
        namespace: &str,
        owner: OwnerId,
        definitions: Vec<CommandDefinition>,
    ) -> Result<CommandOwnerLease, CommandRegistryError> {
        if !valid_namespace(namespace) {
            return Err(CommandRegistryError::InvalidNamespace);
        }
        let prefix = format!("{namespace}.");
        let mut candidate = BTreeMap::new();
        for definition in definitions {
            if !definition.id.as_str().starts_with(&prefix) {
                return Err(CommandRegistryError::NamespaceMismatch);
            }
            if candidate.contains_key(&definition.id) {
                return Err(CommandRegistryError::DuplicateCommand);
            }
            let metadata = CommandMetadata {
                id: definition.id.clone(),
                title: definition.title,
                owner,
            };
            candidate.insert(
                definition.id,
                CommandEntry {
                    metadata,
                    enabled_when: definition.enabled_when,
                    callback: definition.callback,
                },
            );
        }
        let mut state = lock(&self.state);
        if state.namespaces.contains_key(namespace) {
            return Err(CommandRegistryError::NamespaceOwned);
        }
        state.namespaces.insert(namespace.to_owned(), owner);
        state.commands.extend(candidate);
        Ok(CommandOwnerLease {
            state: Arc::downgrade(&self.state),
            namespace: namespace.to_owned(),
            owner,
            active: true,
        })
    }

    /// Returns command metadata in stable command-id order.
    #[must_use]
    pub fn list(&self) -> Vec<CommandMetadata> {
        lock(&self.state)
            .commands
            .values()
            .map(|entry| entry.metadata.clone())
            .collect()
    }

    /// Looks up a command without invoking its provider.
    #[must_use]
    pub fn lookup(&self, id: &CommandId) -> Option<CommandMetadata> {
        lock(&self.state)
            .commands
            .get(id)
            .map(|entry| entry.metadata.clone())
    }

    /// Checks context enablement and dispatches the named command.
    pub fn execute(
        &self,
        id: &CommandId,
        context: &CommandContext,
        keys: &ContextKeyService,
    ) -> Result<(), CommandRegistryError> {
        let entry = lock(&self.state)
            .commands
            .get(id)
            .cloned()
            .ok_or(CommandRegistryError::MissingCommand)?;
        if !keys.evaluate(&entry.enabled_when) {
            return Err(CommandRegistryError::Disabled);
        }
        (entry.callback)(context).map_err(CommandRegistryError::CommandFailed)
    }

    /// Revokes every namespace and command registered by one owner.
    pub fn revoke_owner(&self, owner: OwnerId) -> usize {
        let mut state = lock(&self.state);
        let namespaces: Vec<String> = state
            .namespaces
            .iter()
            .filter(|(_, registered_owner)| **registered_owner == owner)
            .map(|(namespace, _)| namespace.clone())
            .collect();
        namespaces
            .iter()
            .filter(|namespace| remove_namespace(&mut state, namespace, owner))
            .count()
    }
}

/// Removes a namespace only when its current owner matches the revoking identity.
fn remove_namespace(state: &mut CommandState, namespace: &str, owner: OwnerId) -> bool {
    if state.namespaces.get(namespace) != Some(&owner) {
        return false;
    }
    state.namespaces.remove(namespace);
    let prefix = format!("{namespace}.");
    state
        .commands
        .retain(|id, entry| !(id.as_str().starts_with(&prefix) && entry.metadata.owner == owner));
    true
}

/// Accepts nonempty dot-separated ASCII namespace segments.
fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

/// Recovers a poisoned mutex while retaining the registry's last state.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::ContextKey;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Confirms namespace ownership, context gating, listing, dispatch, and owner revocation.
    #[test]
    fn command_namespace_and_revoke_lifecycle() {
        let registry = CommandRegistry::default();
        let enabled = ContextKey::<bool>::new("editor.ready");
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        let definition = CommandDefinition::new(
            CommandId::new("editor.save"),
            "Save",
            super::super::context::equals(&enabled, true),
            move |_| {
                observed.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );
        let owner = OwnerId::new(3);
        let lease = registry.register_namespace("editor", owner, vec![definition]);
        assert!(lease.is_ok());
        let lease = match lease {
            Ok(lease) => lease,
            Err(error) => panic!("unexpected registration error: {error:?}"),
        };
        assert_eq!(registry.list().len(), 1);
        let mut keys = ContextKeyService::default();
        assert_eq!(
            registry.execute(
                &CommandId::new("editor.save"),
                &CommandContext::default(),
                &keys
            ),
            Err(CommandRegistryError::Disabled)
        );
        keys.set(&enabled, true);
        assert!(
            registry
                .execute(
                    &CommandId::new("editor.save"),
                    &CommandContext::default(),
                    &keys
                )
                .is_ok()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(registry.revoke_owner(owner), 1);
        assert!(registry.lookup(&CommandId::new("editor.save")).is_none());
        drop(lease);
        let dropped_lease = registry.register_namespace(
            "editor",
            OwnerId::new(4),
            vec![CommandDefinition::new(
                CommandId::new("editor.open"),
                "Open",
                ContextPredicate::All(Vec::new()),
                |_| Ok(()),
            )],
        );
        let dropped_lease = match dropped_lease {
            Ok(lease) => lease,
            Err(error) => panic!("unexpected registration error: {error:?}"),
        };
        assert!(registry.lookup(&CommandId::new("editor.open")).is_some());
        drop(dropped_lease);
        assert!(registry.lookup(&CommandId::new("editor.open")).is_none());
    }
}
