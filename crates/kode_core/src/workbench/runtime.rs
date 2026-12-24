// @author kongweiguang
#![deny(unsafe_code)]

//! Atomic workbench config publication and the production runtime composition root.

use std::sync::{Arc, Mutex};

use crate::services::{CommandRegistry, ContributionRegistry, WorkspaceTrust};

use super::config::{
    ConfigDiagnostic, ConfigSource, DiagnosticSeverity, ExecutableKind, ReloadError, ReloadStage,
    WorkbenchConfigSnapshot, WorkbenchPack, resolve_packs,
};
use super::jsonc::JsoncParser;
use super::pack::parse_pack;
use super::palette::{CommandPalette, CommandPaletteView};
use super::pipeline::{
    append_trust_warnings, check_budgets, compile_candidate, discover, has_errors, lock,
    ordered_sources, push_diagnostic, registry_failure, reload_error, resolve_references,
    schema_diagnostic,
};
use super::registry::{
    DockPresetRegistry, ExecutableRegistry, KeymapRegistry, TaskRegistry, ThemeRegistry,
};
use super::session::{RecoveryManager, SessionStore};
use super::trust::{CapabilityAuthorizationError, WorkspaceTrustManager};

/// Maximum source files accepted in one complete discovery pass.
pub const MAX_CONFIG_PACKS: usize = 64;
/// Maximum aggregate JSONC bytes processed in one reload.
pub const MAX_RELOAD_BYTES: usize = 16 * 1024 * 1024;
/// Maximum structured diagnostics retained for one reload.
pub const MAX_RELOAD_DIAGNOSTICS: usize = 128;
/// Maximum contribution records across all packs in a generation.
pub const MAX_RELOAD_CONTRIBUTIONS: usize = 4096;

/// One successful publish result, including non-blocking trust warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReloadReport {
    generation: u64,
    diagnostics: Vec<ConfigDiagnostic>,
}

impl ReloadReport {
    /// Returns the newly published generation number.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns bounded warnings produced while checking workspace trust precedence.
    #[must_use]
    pub fn diagnostics(&self) -> &[ConfigDiagnostic] {
        &self.diagnostics
    }
}

/// Atomic config store backed by the existing KH-01 `ContributionRegistry`.
#[derive(Clone, Debug)]
pub struct WorkbenchConfigStore {
    registry: Arc<ContributionRegistry<WorkbenchPack>>,
    commands: CommandRegistry,
    reload_gate: Arc<Mutex<()>>,
}

impl Default for WorkbenchConfigStore {
    /// Creates an empty generation-zero store with an empty frozen command registry.
    fn default() -> Self {
        Self::new(CommandRegistry::default())
    }
}

impl WorkbenchConfigStore {
    /// Creates an empty store that resolves keymap references through the supplied registry.
    #[must_use]
    pub fn new(commands: CommandRegistry) -> Self {
        Self {
            registry: Arc::new(ContributionRegistry::default()),
            commands,
            reload_gate: Arc::new(Mutex::new(())),
        }
    }

    /// Captures a complete immutable config view from exactly one contribution generation.
    #[must_use]
    pub fn snapshot(&self) -> WorkbenchConfigSnapshot {
        let source = self.registry.snapshot();
        resolve_packs(source.generation(), source)
    }

    /// Returns the current published generation without rebuilding resolved maps.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.registry.snapshot().generation()
    }

    /// Runs discovery through atomic publication; blocking failures keep the old generation.
    pub fn reload(
        &self,
        sources: Vec<ConfigSource>,
        trust: WorkspaceTrust,
    ) -> Result<ReloadReport, ReloadError> {
        let _gate = lock(&self.reload_gate);
        let previous = self.registry.snapshot();
        let mut diagnostics = discover(&sources);
        if has_errors(&diagnostics) {
            return Err(reload_error(ReloadStage::Discover, diagnostics));
        }
        let packs = self.parse_sources(ordered_sources(&sources), &mut diagnostics)?;
        if let Err(error) = resolve_references(&packs, &self.commands) {
            push_diagnostic(&mut diagnostics, error);
            return Err(reload_error(ReloadStage::ResolveReferences, diagnostics));
        }
        if let Err(error) = check_budgets(&packs) {
            push_diagnostic(&mut diagnostics, error);
            return Err(reload_error(ReloadStage::BudgetAndTrustCheck, diagnostics));
        }
        append_trust_warnings(&packs, trust, &mut diagnostics);
        self.publish(packs, trust, previous.generation(), diagnostics)
    }

    /// Separates parsing and schema validation so the pipeline reports the correct failed stage.
    fn parse_sources(
        &self,
        sources: Vec<ConfigSource>,
        diagnostics: &mut Vec<ConfigDiagnostic>,
    ) -> Result<Vec<WorkbenchPack>, ReloadError> {
        let parser = JsoncParser;
        let mut roots = Vec::with_capacity(sources.len());
        let mut parse_failed = false;
        for source in sources {
            match parser.parse(&source.text) {
                Ok(root) => roots.push((source, root)),
                Err(error) => {
                    parse_failed = true;
                    push_diagnostic(
                        diagnostics,
                        ConfigDiagnostic::new_for_runtime(
                            &source,
                            "$",
                            error.line(),
                            error.column(),
                            &error.to_string(),
                            DiagnosticSeverity::Error,
                        ),
                    );
                }
            }
        }
        if parse_failed {
            return Err(reload_error(ReloadStage::Parse, diagnostics.clone()));
        }
        let mut packs = Vec::with_capacity(roots.len());
        let mut schema_failed = false;
        for (source, root) in roots {
            match parse_pack(source.clone(), &root) {
                Ok(pack) => packs.push(pack),
                Err(error) => {
                    schema_failed = true;
                    push_diagnostic(diagnostics, schema_diagnostic(&source, error));
                }
            }
        }
        if schema_failed {
            return Err(reload_error(
                ReloadStage::SchemaValidate,
                diagnostics.clone(),
            ));
        }
        Ok(packs)
    }

    /// Performs the only publication call; old Arc snapshots retire after their final reader drops them.
    fn publish(
        &self,
        packs: Vec<WorkbenchPack>,
        trust: WorkspaceTrust,
        current_generation: u64,
        diagnostics: Vec<ConfigDiagnostic>,
    ) -> Result<ReloadReport, ReloadError> {
        if current_generation.checked_add(1).is_none() {
            return Err(reload_error(
                ReloadStage::CompileCandidate,
                vec![ConfigDiagnostic::registry_error(
                    "generation",
                    "registry",
                    "generation counter exhausted",
                )],
            ));
        }
        let candidate = compile_candidate(packs, trust);
        match self
            .registry
            .publish_candidate(current_generation, candidate, |_| Ok(()))
        {
            Ok(generation) => Ok(ReloadReport {
                generation,
                diagnostics,
            }),
            Err(error) => Err(reload_error(
                ReloadStage::Publish,
                vec![registry_failure(error)],
            )),
        }
    }
}

/// Production workbench composition root over frozen KH-01 host services.
#[derive(Clone, Debug)]
pub struct WorkbenchRuntime {
    config: WorkbenchConfigStore,
    trust: WorkspaceTrustManager,
    commands: CommandRegistry,
    sessions: SessionStore,
    recovery: RecoveryManager,
}

impl Default for WorkbenchRuntime {
    /// Creates a runtime with no contributed commands and an untrusted workspace.
    fn default() -> Self {
        Self::new(CommandRegistry::default())
    }
}

impl WorkbenchRuntime {
    /// Creates the runtime using the frozen host command registry.
    #[must_use]
    pub fn new(commands: CommandRegistry) -> Self {
        Self {
            config: WorkbenchConfigStore::new(commands.clone()),
            trust: WorkspaceTrustManager::default(),
            commands,
            sessions: SessionStore::default(),
            recovery: RecoveryManager,
        }
    }

    /// Returns the shared atomic config store.
    #[must_use]
    pub fn config_store(&self) -> WorkbenchConfigStore {
        self.config.clone()
    }

    /// Reloads all discovered packs using the current explicit workspace trust state.
    pub fn reload(&self, sources: Vec<ConfigSource>) -> Result<ReloadReport, ReloadError> {
        self.config.reload(sources, self.trust.current())
    }

    /// Returns the shared theme registry view.
    #[must_use]
    pub fn themes(&self) -> ThemeRegistry {
        ThemeRegistry::new(self.config.clone())
    }

    /// Returns the shared context-aware keymap view.
    #[must_use]
    pub fn keymaps(&self) -> KeymapRegistry {
        KeymapRegistry::new(self.config.clone())
    }

    /// Returns the shared task descriptor and authorization view.
    #[must_use]
    pub fn tasks(&self) -> TaskRegistry {
        TaskRegistry::new(self.config.clone())
    }

    /// Returns validated dock presets from the current generation.
    #[must_use]
    pub fn dock_presets(&self) -> DockPresetRegistry {
        DockPresetRegistry::new(self.config.clone())
    }

    /// Returns process descriptors whose launch authorization remains separate.
    #[must_use]
    pub fn executables(&self) -> ExecutableRegistry {
        ExecutableRegistry::new(self.config.clone())
    }

    /// Ranks built-in and contributed commands registered through the frozen host service.
    #[must_use]
    pub fn command_palette(&self, query: &str, limit: usize) -> CommandPaletteView {
        CommandPalette.query(&self.commands, query, limit)
    }

    /// Returns the shared trust manager for explicit user approval actions.
    #[must_use]
    pub fn trust(&self) -> WorkspaceTrustManager {
        self.trust.clone()
    }

    /// Authorizes a capability at the execution boundary using current workspace trust.
    pub fn authorize_capability(
        &self,
        capability: &str,
    ) -> Result<(), CapabilityAuthorizationError> {
        self.trust.authorize_capability(capability)
    }

    /// Returns the shared persistent session store.
    #[must_use]
    pub fn sessions(&self) -> SessionStore {
        self.sessions.clone()
    }

    /// Returns the recovery prompt builder used by this runtime.
    #[must_use]
    pub const fn recovery(&self) -> RecoveryManager {
        self.recovery
    }
}

/// Identifies process-spawning descriptor families without authorizing their launch.
#[must_use]
pub const fn is_process_spawning_kind(kind: ExecutableKind) -> bool {
    matches!(
        kind,
        ExecutableKind::LanguageServer | ExecutableKind::Formatter
    )
}

#[cfg(test)]
#[path = "runtime/tests.rs"]
mod tests;
