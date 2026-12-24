// @author kongweiguang

//! Deferred workbench command registration and host dispatch queue.

use std::sync::{Arc, Mutex};

use kode_core::services::{
    CommandContext, CommandDefinition, CommandId, CommandOwnerLease, CommandRegistry,
    ContextPredicate, OwnerId,
};
use kode_core::workbench::WorkbenchRuntime;

/// Deferred work routed by registered built-in and contributed commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkbenchAction {
    SaveActive,
    ToggleVim,
    OpenTerminal,
    CloseTerminal,
    Search(String),
}

/// Owns the command services and leases required by the native dispatch host.
pub(crate) struct CommandRuntime {
    pub(crate) runtime: WorkbenchRuntime,
    pub(crate) registry: CommandRegistry,
    pub(crate) leases: Vec<CommandOwnerLease>,
    pub(crate) pending_actions: Arc<Mutex<Vec<WorkbenchAction>>>,
}

/// Registers both product and community command namespaces on one palette registry.
pub(crate) fn create_command_runtime() -> Result<CommandRuntime, String> {
    let commands = CommandRegistry::default();
    let pending = Arc::new(Mutex::new(Vec::new()));
    let builtins = vec![
        action_definition(
            "kode.save",
            "Save Active Document",
            &pending,
            WorkbenchAction::SaveActive,
        ),
        action_definition(
            "kode.toggle-vim",
            "Toggle Vim Mode",
            &pending,
            WorkbenchAction::ToggleVim,
        ),
        action_definition(
            "kode.terminal.open",
            "Open Terminal",
            &pending,
            WorkbenchAction::OpenTerminal,
        ),
        action_definition(
            "kode.terminal.close",
            "Close Terminal",
            &pending,
            WorkbenchAction::CloseTerminal,
        ),
        search_definition(&pending),
    ];
    let contributed = vec![action_definition(
        "community.sample.save",
        "Save from Sample Pack",
        &pending,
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
    })
}

/// Queues one host action so callbacks never mutate controller state under the registry lock.
fn action_definition(
    id: &str,
    title: &str,
    pending: &Arc<Mutex<Vec<WorkbenchAction>>>,
    action: WorkbenchAction,
) -> CommandDefinition {
    let pending = Arc::clone(pending);
    CommandDefinition::new(
        CommandId::new(id),
        title,
        ContextPredicate::All(Vec::new()),
        move |_| {
            lock_recover(&pending).push(action.clone());
            Ok(())
        },
    )
}

/// Captures search parameters as deferred work for the background search controller.
fn search_definition(pending: &Arc<Mutex<Vec<WorkbenchAction>>>) -> CommandDefinition {
    let pending = Arc::clone(pending);
    CommandDefinition::new(
        CommandId::new("kode.search"),
        "Search Workspace",
        ContextPredicate::All(Vec::new()),
        move |context: &CommandContext| {
            let query = context.parameters.get("query").cloned().unwrap_or_default();
            lock_recover(&pending).push(WorkbenchAction::Search(query));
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
