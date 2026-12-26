// @author kongweiguang
#![deny(unsafe_code)]

//! Resolution of one immutable contribution snapshot into typed registries.

use std::sync::Arc;

use crate::services::ContributionSnapshot;
use crate::workbench::theme::Theme;

use super::{ConfigTier, Stamped, WorkbenchConfigSnapshot, WorkbenchPack};

/// Resolves the complete generation in deterministic tier and source order.
pub(in crate::workbench) fn resolve_packs(
    generation: u64,
    source: Arc<ContributionSnapshot<WorkbenchPack>>,
) -> WorkbenchConfigSnapshot {
    let mut resolved = super::ResolvedWorkbench::default();
    resolved.themes.insert(
        "kode.dark".to_owned(),
        stamp(ConfigTier::BuiltIn, "builtin", Theme::default_dark()),
    );
    let mut packs: Vec<_> = source.contributions().iter().collect();
    packs.sort_by(|left, right| {
        let left = &left.payload().source;
        let right = &right.payload().source;
        left.tier
            .cmp(&right.tier)
            .then_with(|| left.pack_id.cmp(&right.pack_id))
            .then_with(|| left.file_path.cmp(&right.file_path))
    });
    for contribution in packs {
        let pack = contribution.payload();
        let tier = pack.source.tier;
        let order = format!("{}\0{}", pack.source.pack_id, pack.source.file_path);
        for item in &pack.settings {
            resolved.settings.insert(
                item.value.0.clone(),
                stamp(tier, &order, item.value.1.clone()),
            );
        }
        for item in &pack.themes {
            resolved.themes.insert(
                item.value.id().to_owned(),
                stamp(tier, &order, item.value.clone()),
            );
        }
        for item in &pack.keymaps {
            let existing = resolved.keymaps.iter_mut().find(|existing| {
                existing.value.sequence() == item.value.sequence()
                    && existing.value.when() == item.value.when()
            });
            let next = stamp(tier, &order, item.value.clone());
            match existing {
                Some(existing) if tier >= existing.tier => *existing = next,
                Some(_) => {}
                None => resolved.keymaps.push(next),
            }
        }
        for item in &pack.tasks {
            resolved.tasks.insert(
                item.value.id.clone(),
                stamp(tier, &order, item.value.clone()),
            );
        }
        for item in &pack.executables {
            let identity = (item.value.kind(), item.value.id().to_owned());
            resolved
                .executables
                .insert(identity, stamp(tier, &order, item.value.clone()));
        }
        for item in &pack.dock_presets {
            resolved.dock_presets.insert(
                item.value.id().to_owned(),
                stamp(tier, &order, item.value.clone()),
            );
        }
    }
    WorkbenchConfigSnapshot {
        generation,
        resolved: Arc::new(resolved),
        source,
    }
}

/// Retains precedence provenance without coupling the resolved value to a workspace approval state.
fn stamp<T>(tier: ConfigTier, order: &str, value: T) -> Stamped<T> {
    Stamped {
        tier,
        order: order.to_owned(),
        value,
    }
}
