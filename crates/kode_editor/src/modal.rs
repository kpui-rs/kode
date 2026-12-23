// @author kongweiguang
#![deny(unsafe_code)]

//! Independent Vim modal input provider built on the shared `kode_core` input contract.
//!
//! The host receives stable command IDs through `InputInterceptor` and reads the associated
//! bounded semantic payload from `take_action`, keeping document edits outside the input layer.

mod input;
mod parser;
#[cfg(test)]
mod tests;
mod types;

use std::sync::{Mutex, MutexGuard};

use kode_core::services::{InputDisposition, InputEvent, InputInterceptor};

use types::VimState;
pub use types::{
    MAX_VIM_COUNT, VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VIM_MODIFIER_SHIFT,
    VimAction, VimInsertPosition, VimKeymap, VimKeymapError, VimMode, VimMotion, VimOperator,
    VimPendingState, VimSearchDirection, VimStatus,
};

/// Thread-safe modal provider whose command payload remains available to the dispatching host.
#[derive(Debug, Default)]
pub struct VimInputInterceptor {
    state: Mutex<VimState>,
}

impl VimInputInterceptor {
    /// Creates a provider in Normal mode with the built-in Vim bindings enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a provider with declarative mappings installed before input starts.
    #[must_use]
    pub fn with_keymap(keymap: VimKeymap) -> Self {
        Self {
            state: Mutex::new(VimState {
                keymap,
                ..VimState::default()
            }),
        }
    }

    /// Registers or replaces a mode-specific mapping without changing built-in parser state.
    pub fn register_mapping(
        &self,
        mode: VimMode,
        lhs: &str,
        action: VimAction,
    ) -> Result<Option<VimAction>, VimKeymapError> {
        self.lock_state().keymap.register_mapping(mode, lhs, action)
    }

    /// Returns a bounded snapshot of mode, incomplete input, and the latest completed action.
    #[must_use]
    pub fn status(&self) -> VimStatus {
        self.lock_state().status()
    }

    /// Removes the semantic payload for the last `Dispatch`; call it before the next input event.
    #[must_use]
    pub fn take_action(&self) -> Option<VimAction> {
        self.lock_state().last_action.take()
    }

    /// Recovers a poisoned lock by dropping partial input and returning to Normal mode.
    fn lock_state(&self) -> MutexGuard<'_, VimState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => {
                let mut state = poisoned.into_inner();
                state.mode = VimMode::Normal;
                state.pending = VimPendingState::default();
                state.command_line_kind = None;
                state.last_action = None;
                self.state.clear_poison();
                state
            }
        }
    }
}

impl InputInterceptor for VimInputInterceptor {
    /// Returns a shared service disposition and never claims IME composition keys.
    fn intercept(&self, event: &InputEvent) -> InputDisposition {
        parser::intercept(&mut self.lock_state(), event)
    }
}

impl core::fmt::Display for VimKeymapError {
    /// Keeps malformed mapping details stable for settings validation and diagnostics.
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "invalid Vim keymap: {self:?}")
    }
}

impl std::error::Error for VimKeymapError {}
