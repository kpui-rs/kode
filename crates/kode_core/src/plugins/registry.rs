// @author kongweiguang
#![deny(unsafe_code)]

//! Atomic validate-before-publish plugin registry coordinating all 8 extension points.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crate::contributions::WorkbenchContributions;
use crate::services::ContributionError;

use super::discovery::{
    builtin_plugin_descriptors, discover_external_plugins, resolve_confined_plugin_path,
};
use super::proxy::{PluginContributionSnapshot, PluginHostProxy};
use super::snapshot::{build_contribution_snapshot, publish_to_workbench, rebuild_snapshot_and_conflicts};
use super::types::{
    PluginCapabilityPolicy, PluginContribution, PluginDescriptor, PluginId, PluginLifecycleEvent,
    PluginLifecycleRecord, PluginLifecycleStatus, PluginManifestError, PluginReloadReport,
    PluginSource,
};

const MAX_LIFECYCLE_RECORDS: usize = 128;

/// Persisted enable/disable configuration consumed during discovery and reload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginConfigState {
    pub disabled: BTreeSet<String>,
    pub enabled: BTreeSet<String>,
    pub auto_activate: bool,
}

/// Authoritative in-memory registry tracking built-in, user, and workspace plugins.
#[derive(Clone, Debug)]
pub struct PluginRegistry {
    generation: u64,
    descriptors: Vec<PluginDescriptor>,
    active_snapshot: Arc<PluginContributionSnapshot>,
    policy: PluginCapabilityPolicy,
    lifecycle: Vec<PluginLifecycleRecord>,
    reload_diagnostics: Vec<String>,
    diagnostics: Vec<String>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    /// Creates a registry seeded with built-in workbench modules and safe declarative defaults.
    #[must_use]
    pub fn new() -> Self {
        let descriptors = builtin_plugin_descriptors();
        let active_snapshot = Arc::new(build_contribution_snapshot(1, &descriptors));
        Self {
            generation: 1,
            descriptors,
            active_snapshot,
            policy: PluginCapabilityPolicy::declarative_defaults(),
            lifecycle: Vec::new(),
            reload_diagnostics: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Returns the current monotonic publication generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns all known built-in and discovered plugin descriptors in deterministic order.
    #[must_use]
    pub fn descriptors(&self) -> &[PluginDescriptor] {
        &self.descriptors
    }

    /// Looks up the winning descriptor for `id` (preferring non-error, higher-precedence sources).
    #[must_use]
    pub fn get(&self, id: &PluginId) -> Option<&PluginDescriptor> {
        self.descriptors
            .iter()
            .filter(|d| d.manifest.id == *id)
            .max_by_key(|d| {
                (
                    !matches!(d.status, PluginLifecycleStatus::Error(_)),
                    d.source.precedence(),
                )
            })
    }

    /// Returns the current registry diagnostics (discovery errors, duplicate IDs, and conflicts).
    #[must_use]
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Returns the immutable flat snapshot of active contributions across all enabled plugins.
    #[must_use]
    pub fn active_contributions(&self) -> Arc<PluginContributionSnapshot> {
        Arc::clone(&self.active_snapshot)
    }

    /// Returns the bounded ring of lifecycle events for audit and diagnostics panels.
    #[must_use]
    pub fn lifecycle_events(&self) -> &[PluginLifecycleRecord] {
        &self.lifecycle
    }

    /// Replaces the default capability policy (for example to enforce strict deny-all tests).
    pub fn set_capability_policy(&mut self, policy: PluginCapabilityPolicy) {
        self.policy = policy;
    }

    /// Atomically scans user and workspace roots, validates every manifest, and publishes a new
    /// generation with deterministic precedence (`WorkspaceDir > UserDir`, built-ins protected).
    pub fn reload(
        &mut self,
        user_plugins_dir: Option<&Path>,
        workspace_plugins_dir: Option<&Path>,
        config: &PluginConfigState,
        safe_mode: bool,
    ) -> PluginReloadReport {
        let mut next_descriptors = builtin_plugin_descriptors();
        for desc in &mut next_descriptors {
            let disabled = config.disabled.contains(desc.manifest.id.as_str());
            desc.enabled = !disabled;
            desc.status = if disabled {
                PluginLifecycleStatus::Disabled
            } else {
                PluginLifecycleStatus::Builtin
            };
        }

        let (external, mut reload_diagnostics) =
            discover_external_plugins(user_plugins_dir, workspace_plugins_dir, safe_mode);
        let mut seen_ids: BTreeMap<String, usize> = next_descriptors
            .iter()
            .enumerate()
            .map(|(idx, d)| (d.manifest.id.as_str().to_owned(), idx))
            .collect();

        for mut desc in external {
            let id_key = desc.manifest.id.as_str().to_owned();
            if let Some(err_detail) = validate_and_resolve_duplicate_id(
                &mut desc,
                &mut next_descriptors,
                &mut seen_ids,
                &mut reload_diagnostics,
            ) {
                self.record_event(&id_key, PluginLifecycleEvent::Error, &err_detail);
                next_descriptors.push(desc);
                continue;
            }
            apply_enablement_policy(&mut desc, &self.policy, config, &id_key);
            seen_ids.insert(id_key.clone(), next_descriptors.len());
            self.record_event(&id_key, PluginLifecycleEvent::Loaded, "discovered");
            next_descriptors.push(desc);
        }

        let next_gen = self.generation.saturating_add(1);
        let (snapshot, conflict_diagnostics) =
            rebuild_snapshot_and_conflicts(next_gen, &mut next_descriptors);
        let mut all_diagnostics = reload_diagnostics.clone();
        all_diagnostics.extend(conflict_diagnostics);
        let conflict_count = all_diagnostics.len().saturating_sub(reload_diagnostics.len());
        let active_plugins = next_descriptors.iter().filter(|d| d.enabled).count();
        let total_plugins = next_descriptors.len();
        self.generation = next_gen;
        self.descriptors = next_descriptors;
        self.active_snapshot = Arc::new(snapshot);
        self.reload_diagnostics = reload_diagnostics;
        self.diagnostics = all_diagnostics.clone();
        let detail = if conflict_count == 0 {
            format!("gen={next_gen}")
        } else {
            format!("gen={next_gen}, conflicts={conflict_count}")
        };
        self.record_event("*", PluginLifecycleEvent::Reloaded, &detail);
        PluginReloadReport {
            generation: next_gen,
            total_plugins,
            active_plugins,
            diagnostics: all_diagnostics,
            committed: true,
        }
    }

    /// Toggles the winning descriptor for `id` live and recomputes contributions and conflicts.
    pub fn set_enabled(
        &mut self,
        id: &PluginId,
        enabled: bool,
    ) -> Result<PluginLifecycleEvent, PluginManifestError> {
        let Some(idx) = self
            .descriptors
            .iter()
            .enumerate()
            .filter(|(_, d)| d.manifest.id == *id)
            .max_by_key(|(_, d)| {
                (
                    !matches!(d.status, PluginLifecycleStatus::Error(_)),
                    d.source.precedence(),
                )
            })
            .map(|(idx, _)| idx)
        else {
            return Err(PluginManifestError::InvalidId(id.as_str().to_owned()));
        };
        let desc = &mut self.descriptors[idx];
        if matches!(desc.status, PluginLifecycleStatus::Error(_)) {
            return Err(PluginManifestError::ParseError(format!(
                "cannot toggle invalid plugin `{id}`"
            )));
        }
        desc.enabled = enabled;
        desc.status = if enabled {
            if desc.source.is_builtin() {
                PluginLifecycleStatus::Builtin
            } else {
                PluginLifecycleStatus::Enabled
            }
        } else {
            PluginLifecycleStatus::Disabled
        };
        let next_gen = self.generation.saturating_add(1);
        let (snapshot, conflict_diagnostics) =
            rebuild_snapshot_and_conflicts(next_gen, &mut self.descriptors);
        let mut all_diagnostics = self.reload_diagnostics.clone();
        all_diagnostics.extend(conflict_diagnostics);
        self.generation = next_gen;
        self.active_snapshot = Arc::new(snapshot);
        self.diagnostics = all_diagnostics;
        let event = if enabled {
            PluginLifecycleEvent::Enabled
        } else {
            PluginLifecycleEvent::Disabled
        };
        self.record_event(id.as_str(), event, "toggled");
        Ok(event)
    }

    /// Pushes the active contribution snapshot through a decoupled `PluginHostProxy`.
    pub fn sync_to_proxy(&self, proxy: &mut impl PluginHostProxy) {
        proxy.sync_snapshot(&self.active_snapshot);
    }

    /// Publishes enabled plugin panels, statusbar items, and languages into `WorkbenchContributions`.
    pub fn sync_to_workbench_contributions(
        &self,
        hub: &WorkbenchContributions,
    ) -> Result<(), ContributionError> {
        publish_to_workbench(&self.active_snapshot, hub)
    }

    fn record_event(&mut self, plugin_id: &str, event: PluginLifecycleEvent, detail: &str) {
        if self.lifecycle.len() >= MAX_LIFECYCLE_RECORDS {
            self.lifecycle.remove(0);
        }
        self.lifecycle.push(PluginLifecycleRecord {
            plugin_id: plugin_id.to_owned(),
            event,
            detail: detail.to_owned(),
        });
    }
}

fn validate_and_resolve_duplicate_id(
    desc: &mut PluginDescriptor,
    existing: &mut [PluginDescriptor],
    seen_ids: &mut BTreeMap<String, usize>,
    diagnostics: &mut Vec<String>,
) -> Option<String> {
    let id_key = desc.manifest.id.as_str().to_owned();
    if matches!(desc.status, PluginLifecycleStatus::Error(_)) {
        diagnostics.extend(desc.diagnostics.iter().cloned());
        return Some("manifest validation failed".to_owned());
    }
    if let Some(root_dir) = desc.root_dir.as_deref()
        && let Err(err) = validate_confined_resources(root_dir, &desc.manifest.contributions)
    {
        let msg = format!("plugin `{id_key}` rejected: {err}");
        diagnostics.push(msg.clone());
        desc.enabled = false;
        desc.status = PluginLifecycleStatus::Error(msg.clone());
        desc.diagnostics.push(msg.clone());
        return Some(msg);
    }
    if let Some(&prev_idx) = seen_ids.get(&id_key) {
        let prev = &mut existing[prev_idx];
        // Built-in modules cannot be shadowed; workspace plugins override user plugins.
        if !prev.source.is_builtin() && desc.source.precedence() > prev.source.precedence() {
            let msg = format!(
                "warning: duplicate plugin id `{id_key}`: workspace plugin overrides user plugin"
            );
            diagnostics.push(msg.clone());
            prev.enabled = false;
            prev.status = PluginLifecycleStatus::Error(msg.clone());
            prev.diagnostics.push(msg.clone());
            desc.diagnostics.push(msg);
            return None;
        }
        let msg = format!("duplicate plugin id `{id_key}` rejected");
        diagnostics.push(msg.clone());
        desc.enabled = false;
        desc.status = PluginLifecycleStatus::Error(msg.clone());
        desc.diagnostics.push(msg.clone());
        return Some(msg);
    }
    None
}

fn apply_enablement_policy(
    desc: &mut PluginDescriptor,
    policy: &PluginCapabilityPolicy,
    config: &PluginConfigState,
    id_key: &str,
) {
    let denied = policy.first_denied(&desc.manifest.capabilities);
    let explicitly_disabled = config.disabled.contains(id_key);
    let explicitly_enabled = config.enabled.contains(id_key);
    match (&desc.source, denied, explicitly_disabled, explicitly_enabled) {
        (_, _, true, _) => {
            desc.enabled = false;
            desc.status = PluginLifecycleStatus::Disabled;
        }
        (PluginSource::WorkspaceDir(_), _, false, false) => {
            desc.enabled = false;
            desc.status = PluginLifecycleStatus::AwaitingConsent;
        }
        (_, Some(cap), false, false) => {
            desc.enabled = false;
            desc.status = PluginLifecycleStatus::AwaitingConsent;
            desc.diagnostics
                .push(format!("requires approval for capability `{}`", cap.as_str()));
        }
        _ => {
            desc.enabled = true;
            desc.status = PluginLifecycleStatus::Enabled;
        }
    }
}

fn validate_confined_resources(
    root_dir: &Path,
    contributions: &[PluginContribution],
) -> Result<(), PluginManifestError> {
    for contrib in contributions {
        match contrib {
            PluginContribution::Theme { path, .. } if root_dir.join(path).exists() => {
                let _ = resolve_confined_plugin_path(root_dir, path)?;
            }
            PluginContribution::Language {
                syntax_query_path: Some(path),
                ..
            } if root_dir.join(path).exists() => {
                let _ = resolve_confined_plugin_path(root_dir, path)?;
            }
            _ => {}
        }
    }
    Ok(())
}
