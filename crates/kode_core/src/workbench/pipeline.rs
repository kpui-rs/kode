// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded reload validation helpers kept separate from the public runtime surface.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard};

use crate::services::{
    CommandRegistry, Contribution, ContributionError, ContributionTrust, OwnerId, WorkspaceTrust,
};

use super::config::{
    ConfigDiagnostic, ConfigSource, ConfigTier, DiagnosticSeverity, ReloadError, ReloadStage,
    WorkbenchPack,
};
use super::pack::{MAX_CONTRIBUTIONS_PER_PACK, SchemaError};
use super::runtime::{
    MAX_CONFIG_PACKS, MAX_RELOAD_BYTES, MAX_RELOAD_CONTRIBUTIONS, MAX_RELOAD_DIAGNOSTICS,
};
use super::trust::is_restricted_setting;

/// Checks source count, total bytes, and stable pack-file identity before parsing.
pub(super) fn discover(sources: &[ConfigSource]) -> Vec<ConfigDiagnostic> {
    let mut diagnostics = Vec::new();
    if sources.len() > MAX_CONFIG_PACKS {
        push_diagnostic(
            &mut diagnostics,
            registry_diagnostic("discovery", "packs", "pack count exceeds 64"),
        );
        return diagnostics;
    }
    let mut total_bytes = 0_usize;
    let mut identities = BTreeSet::new();
    for source in sources {
        total_bytes = total_bytes.saturating_add(source.text.len());
        if source.pack_id.is_empty() || source.pack_id.len() > 128 {
            push_diagnostic(
                &mut diagnostics,
                diagnostic(
                    source,
                    "$",
                    1,
                    1,
                    "invalid pack id",
                    DiagnosticSeverity::Error,
                ),
            );
        }
        if source.file_path.is_empty() || source.file_path.len() > 1024 {
            push_diagnostic(
                &mut diagnostics,
                diagnostic(
                    source,
                    "$",
                    1,
                    1,
                    "invalid config file path",
                    DiagnosticSeverity::Error,
                ),
            );
        }
        if !identities.insert((source.pack_id.clone(), source.file_path.clone())) {
            push_diagnostic(
                &mut diagnostics,
                diagnostic(
                    source,
                    "$",
                    1,
                    1,
                    "duplicate pack file discovered",
                    DiagnosticSeverity::Error,
                ),
            );
        }
    }
    if total_bytes > MAX_RELOAD_BYTES {
        push_diagnostic(
            &mut diagnostics,
            registry_diagnostic("discovery", "input", "aggregate input exceeds 16 MiB"),
        );
    }
    diagnostics
}

/// Sorts ties so publication does not depend on filesystem discovery order.
pub(super) fn ordered_sources(sources: &[ConfigSource]) -> Vec<ConfigSource> {
    let mut ordered = sources.to_vec();
    ordered.sort_by(|left, right| {
        left.tier
            .cmp(&right.tier)
            .then_with(|| left.pack_id.cmp(&right.pack_id))
            .then_with(|| left.file_path.cmp(&right.file_path))
    });
    ordered
}

/// Resolves theme and command references against the frozen host registry.
pub(super) fn resolve_references(
    packs: &[WorkbenchPack],
    commands: &CommandRegistry,
) -> Result<(), ConfigDiagnostic> {
    let mut themes = BTreeSet::from(["kode.dark".to_owned()]);
    for pack in packs {
        themes.extend(pack.themes.iter().map(|item| item.value.id().to_owned()));
    }
    for pack in packs {
        for setting in &pack.settings {
            if matches!(setting.value.0.as_str(), "theme" | "workbench.theme") {
                let Some(theme_id) = setting.value.1.as_str() else {
                    return Err(pack_diagnostic(
                        pack,
                        &setting.field_path,
                        setting.line,
                        setting.column,
                        "theme setting must be a string",
                    ));
                };
                if !themes.contains(theme_id) {
                    return Err(pack_diagnostic(
                        pack,
                        &setting.field_path,
                        setting.line,
                        setting.column,
                        "theme setting references an unknown theme",
                    ));
                }
            }
        }
        for item in &pack.keymaps {
            if commands.lookup(item.value.command()).is_none() {
                return Err(pack_diagnostic(
                    pack,
                    &format!("{}.command", item.field_path),
                    item.line,
                    item.column,
                    "keymap references an unregistered command",
                ));
            }
        }
    }
    Ok(())
}

/// Enforces total and per-pack contribution caps before candidate compilation.
pub(super) fn check_budgets(packs: &[WorkbenchPack]) -> Result<(), ConfigDiagnostic> {
    let total = packs
        .iter()
        .map(WorkbenchPack::contribution_count)
        .sum::<usize>();
    if total > MAX_RELOAD_CONTRIBUTIONS {
        return Err(registry_diagnostic(
            "budget",
            "contributions",
            "generation exceeds 4096 contributions",
        ));
    }
    for pack in packs {
        if pack.contribution_count() > MAX_CONTRIBUTIONS_PER_PACK {
            return Err(pack_diagnostic(
                pack,
                "$",
                1,
                1,
                "pack contribution count exceeds 256",
            ));
        }
    }
    Ok(())
}

/// Reports executable collisions while allowing descriptors to remain inert and inspectable.
pub(super) fn append_trust_warnings(
    packs: &[WorkbenchPack],
    trust: WorkspaceTrust,
    diagnostics: &mut Vec<ConfigDiagnostic>,
) {
    if trust == WorkspaceTrust::Trusted {
        return;
    }
    let mut task_ids = BTreeSet::new();
    let mut executable_ids = BTreeSet::new();
    for pack in packs {
        append_restricted_warnings(pack, diagnostics);
        for item in &pack.tasks {
            if pack.source.tier == ConfigTier::TrustedWorkspace && task_ids.contains(&item.value.id)
            {
                push_diagnostic(
                    diagnostics,
                    trust_warning(
                        pack,
                        &format!("{}.id", item.field_path),
                        item.line,
                        item.column,
                        "untrusted workspace cannot override an executable task",
                    ),
                );
            }
            task_ids.insert(item.value.id.clone());
        }
        for item in &pack.executables {
            let identity = (item.value.kind(), item.value.id().to_owned());
            if pack.source.tier == ConfigTier::TrustedWorkspace
                && executable_ids.contains(&identity)
            {
                push_diagnostic(
                    diagnostics,
                    trust_warning(
                        pack,
                        &format!("{}.id", item.field_path),
                        item.line,
                        item.column,
                        "untrusted workspace cannot override an executable descriptor",
                    ),
                );
            }
            executable_ids.insert(identity);
        }
    }
}

/// Emits non-blocking diagnostics for each restricted untrusted workspace contribution.
fn append_restricted_warnings(pack: &WorkbenchPack, diagnostics: &mut Vec<ConfigDiagnostic>) {
    if pack.source.tier != ConfigTier::TrustedWorkspace {
        return;
    }
    for item in &pack.settings {
        if is_restricted_setting(&item.value.0) {
            push_diagnostic(
                diagnostics,
                trust_warning(
                    pack,
                    &item.field_path,
                    item.line,
                    item.column,
                    "untrusted workspace setting is restricted",
                ),
            );
        }
    }
    for item in &pack.tasks {
        push_diagnostic(
            diagnostics,
            trust_warning(
                pack,
                &item.field_path,
                item.line,
                item.column,
                "untrusted workspace task requires explicit trust",
            ),
        );
    }
    for item in &pack.executables {
        push_diagnostic(
            diagnostics,
            trust_warning(
                pack,
                &item.field_path,
                item.line,
                item.column,
                "untrusted workspace executable requires explicit trust",
            ),
        );
    }
}

/// Wraps complete pack payloads in the frozen registry's atomic candidate format.
pub(super) fn compile_candidate(
    packs: Vec<WorkbenchPack>,
    trust: WorkspaceTrust,
) -> Vec<Contribution<WorkbenchPack>> {
    packs
        .into_iter()
        .enumerate()
        .map(|(index, pack)| {
            let key = format!("{}::{}", pack.source.pack_id, pack.source.file_path);
            let executable = !pack.tasks.is_empty() || !pack.executables.is_empty();
            let captured_trust = if pack.source.tier == ConfigTier::TrustedWorkspace
                && trust == WorkspaceTrust::Untrusted
            {
                ContributionTrust::Untrusted
            } else {
                ContributionTrust::Trusted
            };
            Contribution::new(
                key,
                OwnerId::new(index as u64 + 1),
                pack.primary_kind(),
                executable,
                captured_trust,
                pack,
            )
        })
        .collect()
}

/// Distinguishes blocking diagnostics from trust warnings before publication.
pub(super) fn has_errors(diagnostics: &[ConfigDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|item| item.severity() == DiagnosticSeverity::Error)
}

/// Converts a schema failure into a source-addressed public diagnostic.
pub(super) fn schema_diagnostic(source: &ConfigSource, error: SchemaError) -> ConfigDiagnostic {
    diagnostic(
        source,
        &error.field_path,
        error.line,
        error.column,
        &error.message,
        DiagnosticSeverity::Error,
    )
}

/// Maps registry-level rejection to structured source-less diagnostic data.
pub(super) fn registry_failure(error: ContributionError) -> ConfigDiagnostic {
    registry_diagnostic(
        "registry",
        "contributions",
        &format!("atomic publish rejected: {error:?}"),
    )
}

/// Appends only while the fixed reload diagnostic budget has room.
pub(super) fn push_diagnostic(diagnostics: &mut Vec<ConfigDiagnostic>, item: ConfigDiagnostic) {
    if diagnostics.len() < MAX_RELOAD_DIAGNOSTICS {
        diagnostics.push(item);
    }
}

/// Packages stage and diagnostics together without changing the current snapshot.
pub(super) fn reload_error(stage: ReloadStage, diagnostics: Vec<ConfigDiagnostic>) -> ReloadError {
    ReloadError { stage, diagnostics }
}

/// Recovers a poisoned internal gate while preserving serialized reload access.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Attaches pack and JSON field coordinates to a parse or discovery failure.
fn diagnostic(
    source: &ConfigSource,
    field_path: &str,
    line: usize,
    column: usize,
    message: &str,
    severity: DiagnosticSeverity,
) -> ConfigDiagnostic {
    ConfigDiagnostic {
        pack_id: source.pack_id.clone(),
        file_path: source.file_path.clone(),
        field_path: field_path.to_owned(),
        line,
        column,
        message: message.to_owned(),
        severity,
    }
}

/// Creates an error diagnostic using one pack's declared file identity.
fn pack_diagnostic(
    pack: &WorkbenchPack,
    field_path: &str,
    line: usize,
    column: usize,
    message: &str,
) -> ConfigDiagnostic {
    diagnostic(
        &pack.source,
        field_path,
        line,
        column,
        message,
        DiagnosticSeverity::Error,
    )
}

/// Creates a non-blocking trust diagnostic for a safely suppressed override.
fn trust_warning(
    pack: &WorkbenchPack,
    field_path: &str,
    line: usize,
    column: usize,
    message: &str,
) -> ConfigDiagnostic {
    diagnostic(
        &pack.source,
        field_path,
        line,
        column,
        message,
        DiagnosticSeverity::Warning,
    )
}

/// Labels failures that do not belong to a particular source file.
fn registry_diagnostic(pack_id: &str, file_path: &str, message: &str) -> ConfigDiagnostic {
    ConfigDiagnostic {
        pack_id: pack_id.to_owned(),
        file_path: file_path.to_owned(),
        field_path: "$".to_owned(),
        line: 1,
        column: 1,
        message: message.to_owned(),
        severity: DiagnosticSeverity::Error,
    }
}
