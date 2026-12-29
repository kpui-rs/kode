// @author kongweiguang

//! Deferred built-in command execution at the workbench frame boundary.

use std::collections::BTreeSet;

#[cfg(test)]
use super::super::commands::{DispatchTargetGuard, enqueue_action};
use super::super::commands::{PendingCommand, WorkbenchAction};
use super::KodeWorkbench;
use kode_buffer::SaveOutcome;

impl KodeWorkbench {
    /// Executes target-bound commands, cancelling only explicit dependents of failures.
    pub(crate) fn apply_queued_actions(&mut self) -> Result<(), String> {
        self.apply_queued_actions_tracked().1
    }

    /// Executes target-bound commands and reports whether at least one queued action was drained.
    pub(crate) fn apply_queued_actions_tracked(&mut self) -> (bool, Result<(), String>) {
        let mut drained = false;
        let mut first_error = None;
        let mut cancelled = BTreeSet::new();
        loop {
            let command = {
                let mut pending = super::lock_recover(&self.pending_actions);
                pending.pop_front()
            };
            let Some(command) = command else {
                break;
            };
            drained = true;
            if command
                .depends_on()
                .iter()
                .any(|sequence| cancelled.contains(sequence))
            {
                cancelled.insert(command.sequence());
                continue;
            }
            if let Err(error) = self.execute_pending(&command) {
                cancelled.insert(command.sequence());
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        let result = match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        };
        (drained, result)
    }

    /// Executes one dequeued action against its captured target rather than the active view.
    fn execute_pending(&mut self, command: &PendingCommand) -> Result<(), String> {
        match command.action() {
            WorkbenchAction::SaveActive => {
                let outcome = self.save_target(command.target())?;
                match &outcome {
                    SaveOutcome::Aborted { .. } | SaveOutcome::RecoveryRequired { .. } => {
                        let message = self.last_save_status.as_ref().map_or_else(
                            || "document save did not complete".to_string(),
                            |record| record.notice().to_string(),
                        );
                        Err(message)
                    }
                    SaveOutcome::Committed { .. }
                    | SaveOutcome::CommittedRemapPending { .. }
                    | SaveOutcome::CommittedDurabilityUncertain { .. } => Ok(()),
                }
            }
            WorkbenchAction::ToggleVim => {
                self.set_vim_enabled(!self.editor.vim_enabled());
                Ok(())
            }
            WorkbenchAction::Search(query) => self.search(query.clone()),
            WorkbenchAction::OpenTerminal => self.open_terminal("cmd.exe"),
            WorkbenchAction::CloseTerminal => {
                self.close_terminal();
                Ok(())
            }
            #[cfg(test)]
            WorkbenchAction::FailForTests(message) => Err((*message).to_string()),
        }
    }

    /// Captures a test command now, allowing the active view to change before queue execution.
    #[cfg(test)]
    pub(crate) fn queue_action_for_test(
        &mut self,
        action: WorkbenchAction,
        depends_on: Vec<u64>,
    ) -> Result<u64, String> {
        let target = self.command_target();
        let result = {
            let _target_guard = DispatchTargetGuard::new(target);
            enqueue_action(
                &self.pending_actions,
                &self.command_dispatch,
                action,
                depends_on,
            )
        };
        result.map_err(|error| format!("command queue rejected action: {error:?}"))
    }
}
