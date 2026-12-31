// @author kongweiguang
#![deny(unsafe_code)]

//! Independent Vim modal input provider built on the shared `kode_core` input contract.
//!
//! The host receives stable command IDs through `InputInterceptor` and reads the associated
//! bounded semantic payload from `take_action`, keeping document edits outside the input layer.

mod ex_commands;
mod handle_keys;
mod input;
mod keymap;
mod parser;
mod parser_ext;
mod runtime;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_commands;
mod types;

use std::sync::{Mutex, MutexGuard};

use kode_core::services::{InputDisposition, InputEvent, InputInterceptor};

pub use ex_commands::{ExCommand, SubstituteSpec, apply_ex_substitute, parse_ex_command};
pub use handle_keys::{VimHandleKeys, format_event_chord};
pub use runtime::{
    VimMacroError, VimRuntimeState, apply_surround_add, apply_surround_change,
    apply_surround_delete, apply_visual_block_delete, apply_visual_block_insert,
    find_text_object_range,
};
use types::VimState;
pub use types::{
    CursorShape, MAX_MACRO_DEPTH, MAX_VIM_COUNT, TextObjectScope, VIM_MODIFIER_ALT,
    VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VIM_MODIFIER_SHIFT, VimAction, VimDocPos,
    VimInsertPosition, VimKeymap, VimKeymapError, VimMode, VimMotion, VimOperator,
    VimPendingState, VimSearchDirection, VimStatus, VimTextObjectKind, VimTextObjectSpec,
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

    /// Replaces the `vim.handleKeys` arbitration table used for `Ctrl+<key>` routing.
    pub fn set_handle_keys(&self, handle_keys: VimHandleKeys) {
        self.lock_state().handle_keys = handle_keys;
    }

    /// Returns a snapshot of the active `vim.handleKeys` arbitration table.
    #[must_use]
    pub fn handle_keys(&self) -> VimHandleKeys {
        self.lock_state().handle_keys.clone()
    }

    /// Reports whether Vim owns `event` under the current mode and `vim.handleKeys` table.
    #[must_use]
    pub fn should_handle_event(&self, event: &InputEvent) -> bool {
        let state = self.lock_state();
        state.handle_keys.should_vim_handle(state.mode, event)
    }

    /// Returns a bounded snapshot of mode, cursor shape, incomplete input, and latest action.
    #[must_use]
    pub fn status(&self) -> VimStatus {
        self.lock_state().status()
    }

    /// Removes the semantic payload for the last `Dispatch`; call it before the next input event.
    #[must_use]
    pub fn take_action(&self) -> Option<VimAction> {
        self.lock_state().last_action.take()
    }

    /// Forces the interceptor back to `Normal` mode, clearing pending prefixes and Ex input.
    pub fn reset_to_normal(&self) {
        let mut state = self.lock_state();
        state.mode = VimMode::Normal;
        state.pending = VimPendingState::default();
        state.command_line_kind = None;
        state.last_action = None;
    }

    /// Replays a recorded macro register while strictly enforcing [`MAX_MACRO_DEPTH`] (`16`).
    pub fn play_macro(&self, register: char, count: u32) -> Result<Vec<VimAction>, VimMacroError> {
        let macros = self.lock_state().macros.clone();
        let replay = Self::new();
        replay.set_handle_keys(self.handle_keys());
        runtime::play_macro_events(
            register,
            count,
            0,
            &|reg| macros.get(&reg).cloned(),
            &mut |event| {
                let _ = replay.intercept(event);
                replay.take_action()
            },
        )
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
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "invalid Vim keymap: {self:?}")
    }
}

impl std::error::Error for VimKeymapError {}
