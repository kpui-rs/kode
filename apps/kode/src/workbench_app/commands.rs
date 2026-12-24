// @author kongweiguang

//! Deferred workbench commands with dispatch-time identity and generation snapshots.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kode_buffer::SourceGeneration;
use kode_core::services::{
    CommandContext, CommandDefinition, CommandExecutionError, CommandId, CommandOwnerLease,
    CommandRegistry, ContextPredicate, DocumentId, OwnerId, ResourceId, ViewId,
};
use kode_core::workbench::WorkbenchRuntime;

#[cfg(test)]
mod tests;

thread_local! {
    /// Keeps concurrent dispatchers from overwriting each other's target snapshot.
    static DISPATCH_TARGET: Cell<Option<CommandTarget>> = const { Cell::new(None) };
}

/// Deferred work routed by registered built-in and contributed commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkbenchAction {
    SaveActive,
    ToggleVim,
    OpenTerminal,
    CloseTerminal,
    Search(String),
    #[cfg(test)]
    FailForTests(&'static str),
}

/// The active identity captured when a command is dispatched, never when it executes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandTarget {
    document_id: Option<DocumentId>,
    resource_id: Option<ResourceId>,
    view_id: Option<ViewId>,
    source_generation: Option<SourceGeneration>,
}

impl CommandTarget {
    /// Captures all identity dimensions needed to validate a deferred target.
    pub(crate) const fn new(
        document_id: Option<DocumentId>,
        resource_id: Option<ResourceId>,
        view_id: Option<ViewId>,
        source_generation: Option<SourceGeneration>,
    ) -> Self {
        Self {
            document_id,
            resource_id,
            view_id,
            source_generation,
        }
    }

    /// Returns the captured document identity.
    pub(crate) const fn document_id(&self) -> Option<DocumentId> {
        self.document_id
    }

    /// Returns the captured resource identity.
    pub(crate) const fn resource_id(&self) -> Option<ResourceId> {
        self.resource_id
    }

    /// Returns the captured view identity.
    pub(crate) const fn view_id(&self) -> Option<ViewId> {
        self.view_id
    }

    /// Returns the captured source replacement generation.
    pub(crate) const fn source_generation(&self) -> Option<SourceGeneration> {
        self.source_generation
    }
}

/// One queued action and its explicit dependency edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingCommand {
    action: WorkbenchAction,
    target: CommandTarget,
    sequence: u64,
    depends_on: Vec<u64>,
}

impl PendingCommand {
    /// Creates one target-bound queue entry.
    pub(crate) fn new(
        action: WorkbenchAction,
        target: CommandTarget,
        sequence: u64,
        depends_on: Vec<u64>,
    ) -> Self {
        Self {
            action,
            target,
            sequence,
            depends_on,
        }
    }

    /// Returns the action to execute after callback locks are released.
    pub(crate) const fn action(&self) -> &WorkbenchAction {
        &self.action
    }

    /// Returns the dispatch-time target snapshot.
    pub(crate) const fn target(&self) -> &CommandTarget {
        &self.target
    }

    /// Returns this command's stable queue sequence.
    pub(crate) const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// Returns only the sequences explicitly allowed to cancel this command.
    pub(crate) fn depends_on(&self) -> &[u64] {
        &self.depends_on
    }
}

/// Monotonic sequence state shared by callbacks on every dispatch thread.
#[derive(Debug)]
pub(crate) struct CommandDispatchState {
    next_sequence: u64,
}

impl Default for CommandDispatchState {
    fn default() -> Self {
        Self { next_sequence: 1 }
    }
}

impl CommandDispatchState {
    /// Allocates a non-zero monotonic queue sequence without wrapping.
    pub(crate) fn allocate_sequence(&mut self) -> Result<u64, CommandExecutionError> {
        let sequence = self.next_sequence;
        if sequence == 0 {
            return Err(CommandExecutionError::Rejected(
                "command sequence exhausted".to_string(),
            ));
        }
        self.next_sequence = sequence.checked_add(1).ok_or_else(|| {
            CommandExecutionError::Rejected("command sequence exhausted".to_string())
        })?;
        Ok(sequence)
    }
}

/// Restores the previous dispatch target on every return, nesting, or unwind path.
#[derive(Debug)]
pub(crate) struct DispatchTargetGuard {
    previous: Option<CommandTarget>,
}

impl DispatchTargetGuard {
    /// Installs one target and captures the exact slot value replaced by this scope.
    pub(crate) fn new(target: CommandTarget) -> Self {
        let previous = DISPATCH_TARGET.with(|current| current.replace(Some(target)));
        Self { previous }
    }
}

impl Drop for DispatchTargetGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        DISPATCH_TARGET.with(|current| current.set(previous));
    }
}

/// Reads only the current thread's dispatch-time target.
fn current_dispatch_target() -> CommandTarget {
    DISPATCH_TARGET.with(|current| current.get().unwrap_or_default())
}

/// Owns the command services and leases required by the native dispatch host.
pub(crate) struct CommandRuntime {
    pub(crate) runtime: WorkbenchRuntime,
    pub(crate) registry: CommandRegistry,
    pub(crate) leases: Vec<CommandOwnerLease>,
    pub(crate) pending_actions: Arc<Mutex<VecDeque<PendingCommand>>>,
    pub(crate) dispatch: Arc<Mutex<CommandDispatchState>>,
}

/// Registers both product and community command namespaces on one palette registry.
pub(crate) fn create_command_runtime() -> Result<CommandRuntime, String> {
    let commands = CommandRegistry::default();
    let pending = Arc::new(Mutex::new(VecDeque::new()));
    let dispatch = Arc::new(Mutex::new(CommandDispatchState::default()));
    let builtins = vec![
        action_definition(
            "kode.save",
            "Save Active Document",
            &pending,
            &dispatch,
            WorkbenchAction::SaveActive,
        ),
        action_definition(
            "kode.toggle-vim",
            "Toggle Vim Mode",
            &pending,
            &dispatch,
            WorkbenchAction::ToggleVim,
        ),
        action_definition(
            "kode.terminal.open",
            "Open Terminal",
            &pending,
            &dispatch,
            WorkbenchAction::OpenTerminal,
        ),
        action_definition(
            "kode.terminal.close",
            "Close Terminal",
            &pending,
            &dispatch,
            WorkbenchAction::CloseTerminal,
        ),
        search_definition(&pending, &dispatch),
    ];
    let contributed = vec![action_definition(
        "community.sample.save",
        "Save from Sample Pack",
        &pending,
        &dispatch,
        WorkbenchAction::SaveActive,
    )];
    let builtin_lease = commands
        .register_namespace("kode", OwnerId::new(1), builtins)
        .map_err(|error| format!("built-in command registration failed: {error:?}"))?;
    let contribution_lease = commands
        .register_namespace("community.sample", OwnerId::new(2), contributed)
        .map_err(|error| format!("contributed command registration failed: {error:?}"))?;
    let runtime = WorkbenchRuntime::new(commands.clone());
    Ok(CommandRuntime {
        runtime,
        registry: commands,
        leases: vec![builtin_lease, contribution_lease],
        pending_actions: pending,
        dispatch,
    })
}

/// Queues one action with the target currently installed by the synchronous dispatcher.
pub(crate) fn enqueue_action(
    pending: &Arc<Mutex<VecDeque<PendingCommand>>>,
    dispatch: &Arc<Mutex<CommandDispatchState>>,
    action: WorkbenchAction,
    depends_on: Vec<u64>,
) -> Result<u64, CommandExecutionError> {
    let target = current_dispatch_target();
    let sequence = lock_recover(dispatch).allocate_sequence()?;
    lock_recover(pending).push_back(PendingCommand::new(action, target, sequence, depends_on));
    Ok(sequence)
}

/// Queues one host action so callbacks never mutate controller state under the registry lock.
fn action_definition(
    id: &str,
    title: &str,
    pending: &Arc<Mutex<VecDeque<PendingCommand>>>,
    dispatch: &Arc<Mutex<CommandDispatchState>>,
    action: WorkbenchAction,
) -> CommandDefinition {
    let pending = Arc::clone(pending);
    let dispatch = Arc::clone(dispatch);
    CommandDefinition::new(
        CommandId::new(id),
        title,
        ContextPredicate::All(Vec::new()),
        move |_| {
            enqueue_action(&pending, &dispatch, action.clone(), Vec::new())?;
            Ok(())
        },
    )
}

/// Captures search parameters as deferred work for the background search controller.
fn search_definition(
    pending: &Arc<Mutex<VecDeque<PendingCommand>>>,
    dispatch: &Arc<Mutex<CommandDispatchState>>,
) -> CommandDefinition {
    let pending = Arc::clone(pending);
    let dispatch = Arc::clone(dispatch);
    CommandDefinition::new(
        CommandId::new("kode.search"),
        "Search Workspace",
        ContextPredicate::All(Vec::new()),
        move |context: &CommandContext| {
            let query = context.parameters.get("query").cloned().unwrap_or_default();
            enqueue_action(
                &pending,
                &dispatch,
                WorkbenchAction::Search(query),
                Vec::new(),
            )?;
            Ok(())
        },
    )
}

/// Recovers a poisoned command queue without losing its last committed actions.
fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
