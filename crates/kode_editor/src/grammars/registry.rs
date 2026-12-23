// @author kongweiguang

//! Atomic language-definition publication over immutable compiled generations.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::syntax::Language;

use super::engine::GrammarEngine;
use super::model::{GrammarError, LanguageDefinition};
use super::workspace_cache_bytes;

#[derive(Debug, Default)]
struct RegistryState {
    generation: u64,
    engines: HashMap<String, Arc<GrammarEngine>>,
}

/// Workspace registry that publishes only fully validated grammar generations.
#[derive(Debug, Default)]
pub struct GrammarRegistry {
    state: RwLock<RegistryState>,
}

impl GrammarRegistry {
    /// Creates an empty registry sharing the process-wide workspace grammar budget.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Compiles and atomically replaces one language generation after every budget passes.
    pub fn hot_reload(&self, definition: LanguageDefinition) -> Result<u64, GrammarError> {
        let candidate = Arc::new(GrammarEngine::compile(definition)?);
        let mut state = self.state.write().map_err(|_| GrammarError::LockPoisoned)?;
        let generation = state
            .generation
            .checked_add(1)
            .ok_or(GrammarError::GenerationExhausted)?;
        candidate.publish_generation(generation);
        state
            .engines
            .insert(candidate.language_id().to_owned(), candidate);
        state.generation = generation;
        Ok(generation)
    }

    /// Returns the currently published immutable generation for one language identifier.
    #[must_use]
    pub fn get(&self, language_id: &str) -> Option<Arc<GrammarEngine>> {
        self.state
            .read()
            .ok()
            .and_then(|state| state.engines.get(language_id).cloned())
    }

    /// Compiles and installs the distinct built-in language definitions in stable order.
    pub fn install_builtins(&self) -> Result<usize, GrammarError> {
        let mut installed = 0_usize;
        for language in Language::ALL {
            self.hot_reload(LanguageDefinition::builtin(language))?;
            installed = installed.saturating_add(1);
        }
        Ok(installed)
    }

    /// Removes one language mapping and releases its cache when no reader holds the old engine.
    pub fn remove(&self, language_id: &str) -> Result<bool, GrammarError> {
        let mut state = self.state.write().map_err(|_| GrammarError::LockPoisoned)?;
        Ok(state.engines.remove(language_id).is_some())
    }

    /// Returns the latest successful publication number in this registry.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.state.read().map_or(0, |state| state.generation)
    }

    /// Returns the process-wide compiled grammar charge, including retired generations still held by readers.
    #[must_use]
    pub fn workspace_cache_bytes(&self) -> usize {
        workspace_cache_bytes()
    }

    /// Returns the number of currently published languages in this registry.
    #[must_use]
    pub fn language_count(&self) -> usize {
        self.state.read().map_or(0, |state| state.engines.len())
    }
}
