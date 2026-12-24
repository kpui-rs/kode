// @author kongweiguang

//! Deferred built-in command execution at the workbench frame boundary.

use super::super::commands::WorkbenchAction;
use super::KodeWorkbench;

impl KodeWorkbench {
    /// Applies queued host commands after callbacks release the command registry lock.
    pub(crate) fn apply_queued_actions(&mut self) -> Result<(), String> {
        let actions = {
            let mut pending = super::lock_recover(&self.pending_actions);
            std::mem::take(&mut *pending)
        };
        for action in actions {
            match action {
                WorkbenchAction::SaveActive => {
                    let _ = self.save_active()?;
                }
                WorkbenchAction::ToggleVim => {
                    self.set_vim_enabled(!self.editor.vim_enabled());
                }
                WorkbenchAction::Search(query) => self.search(query)?,
                WorkbenchAction::OpenTerminal => self.open_terminal("cmd.exe")?,
                WorkbenchAction::CloseTerminal => self.close_terminal(),
            }
        }
        Ok(())
    }
}
