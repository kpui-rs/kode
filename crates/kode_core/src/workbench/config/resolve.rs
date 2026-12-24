// @author kongweiguang
#![deny(unsafe_code)]

//! Resolution of one immutable contribution snapshot into typed registries.

use std::sync::Arc;

use crate::services::{ContributionSnapshot, TaskDescriptor};
use crate::workbench::theme::Theme;

use super::super::trust::is_restricted_setting;
use super::{
    ConfigTier, DockPreset, ExecutableDescriptor, ExecutableKind, KeymapBinding, Stamped,
    WorkbenchConfigSnapshot, WorkbenchPack,
};

/// Resolves one immutable contribution snapshot into typed registry maps.
pub(in crate::workbench) fn resolve_packs(
    generation: u64,
    source: Arc<ContributionSnapshot<WorkbenchPack>>,
) -> WorkbenchConfigSnapshot {
    let mut resolved = super::ResolvedWorkbench::default();
    resolved.themes.insert(
        "kode.dark".to_owned(),
        Stamped {
            tier: ConfigTier::BuiltIn,
            order: "builtin".to_owned(),
            workspace_trusted: true,
            value: Theme::default_dark(),
        },
    );
    let mut packs: Vec<_> = source.contributions().iter().collect();
    packs.sort_by(|left, right| {
        let left_source = &left.payload().source;
        let right_source = &right.payload().source;
        left_source
            .tier
            .cmp(&right_source.tier)
            .then_with(|| left_source.pack_id.cmp(&right_source.pack_id))
            .then_with(|| left_source.file_path.cmp(&right_source.file_path))
    });
    for contribution in packs {
        let pack = contribution.payload();
        let order = format!("{}\0{}", pack.source.pack_id, pack.source.file_path);
        let trusted = contribution.workspace_is_trusted();
        resolve_settings(&mut resolved, pack, &order, trusted);
        resolve_themes(&mut resolved, pack, &order, trusted);
        resolve_keymaps(&mut resolved.keymaps, pack, &order, trusted);
        resolve_tasks(&mut resolved.tasks, pack, &order, trusted);
        resolve_executables(&mut resolved.executables, pack, &order, trusted);
        resolve_dock_presets(&mut resolved.dock_presets, pack, &order, trusted);
    }
    WorkbenchConfigSnapshot {
        generation,
        resolved: Arc::new(resolved),
        source,
    }
}

/// Applies settings in sorted pack order so later equal-tier sources win.
fn resolve_settings(
    resolved: &mut super::ResolvedWorkbench,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.settings {
        if pack.source.tier == ConfigTier::TrustedWorkspace
            && !trusted
            && is_restricted_setting(&item.value.0)
        {
            continue;
        }
        resolved.settings.insert(
            item.value.0.clone(),
            Stamped {
                tier: pack.source.tier,
                order: order.to_owned(),
                workspace_trusted: trusted,
                value: item.value.1.clone(),
            },
        );
    }
}

/// Replaces themes by id according to the already sorted tier and source order.
fn resolve_themes(
    resolved: &mut super::ResolvedWorkbench,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.themes {
        resolved.themes.insert(
            item.value.id().to_owned(),
            Stamped {
                tier: pack.source.tier,
                order: order.to_owned(),
                workspace_trusted: trusted,
                value: item.value.clone(),
            },
        );
    }
}

/// Deduplicates identical chord predicates while retaining context-specific alternatives.
fn resolve_keymaps(
    destination: &mut Vec<Stamped<KeymapBinding>>,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.keymaps {
        let existing = destination.iter_mut().find(|existing| {
            existing.value.sequence() == item.value.sequence()
                && existing.value.when() == item.value.when()
        });
        let resolved = Stamped {
            tier: pack.source.tier,
            order: order.to_owned(),
            workspace_trusted: trusted,
            value: item.value.clone(),
        };
        match existing {
            Some(existing) if pack.source.tier >= existing.tier => *existing = resolved,
            Some(_) => {}
            None => destination.push(resolved),
        }
    }
}

/// Keeps a lower-tier executable when an untrusted workspace redeclares its id.
fn resolve_tasks(
    destination: &mut std::collections::BTreeMap<String, Stamped<TaskDescriptor>>,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.tasks {
        if pack.source.tier == ConfigTier::TrustedWorkspace
            && !trusted
            && destination.contains_key(&item.value.id)
        {
            continue;
        }
        destination.insert(
            item.value.id.clone(),
            Stamped {
                tier: pack.source.tier,
                order: order.to_owned(),
                workspace_trusted: trusted,
                value: item.value.clone(),
            },
        );
    }
}

/// Applies the same trust rule to language servers and formatter process descriptors.
fn resolve_executables(
    destination: &mut std::collections::BTreeMap<
        (ExecutableKind, String),
        Stamped<ExecutableDescriptor>,
    >,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.executables {
        let identity = (item.value.kind(), item.value.id().to_owned());
        if pack.source.tier == ConfigTier::TrustedWorkspace
            && !trusted
            && destination.contains_key(&identity)
        {
            continue;
        }
        destination.insert(
            identity,
            Stamped {
                tier: pack.source.tier,
                order: order.to_owned(),
                workspace_trusted: trusted,
                value: item.value.clone(),
            },
        );
    }
}

/// Resolves dock preset ids with deterministic precedence after schema validation.
fn resolve_dock_presets(
    destination: &mut std::collections::BTreeMap<String, Stamped<DockPreset>>,
    pack: &WorkbenchPack,
    order: &str,
    trusted: bool,
) {
    for item in &pack.dock_presets {
        destination.insert(
            item.value.id().to_owned(),
            Stamped {
                tier: pack.source.tier,
                order: order.to_owned(),
                workspace_trusted: trusted,
                value: item.value.clone(),
            },
        );
    }
}
