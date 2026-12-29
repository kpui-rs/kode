// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit `PlatformEvent` to `kpui::Invalidation` classification for D6.
//!
//! Avoids blanket `Invalidation::all()` fallbacks: every known `PlatformEvent` variant maps to
//! the narrowest regions justified by its snapshot delta and active input/pointer target.

use kpui::Invalidation;
use kpui::platform::PlatformEvent;

use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

/// Extra side-effect flags gathered during `WorkbenchApp::on_platform_event_with_ctx`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EventInvalidationExtras {
    pub(crate) rebuild: bool,
    pub(crate) heights_changed: bool,
    pub(crate) recovered: bool,
    pub(crate) notice_arrived: bool,
    pub(crate) toast_expired: bool,
    pub(crate) commit_applied: bool,
}

/// Classifies the narrowest `kpui::Invalidation` covering one platform event turn.
///
/// The wildcard arm handles future `#[non_exhaustive]` `PlatformEvent` variants conservatively
/// by returning the computed snapshot delta (or `Invalidation::none()` if state did not change).
pub(crate) fn classify_platform_invalidation(
    event: &PlatformEvent,
    before: &ImpactSnapshot,
    after: &ImpactSnapshot,
    extras: EventInvalidationExtras,
) -> Invalidation {
    let mut mask = diff_impact_snapshots(before, after);
    if mask.is_all() {
        return Invalidation::all();
    }
    mask = mask.union(extras_mask(before, after, extras));
    let event_mask = classify_event_variant(event, before, after, extras.rebuild, mask);
    mask.union(event_mask).to_invalidation()
}

/// Maps non-delta event side effects (`recovery`, `notice`, `toast`, `commit`, `heights`).
fn extras_mask(
    before: &ImpactSnapshot,
    after: &ImpactSnapshot,
    extras: EventInvalidationExtras,
) -> RegionMask {
    let mut mask = RegionMask::NONE;
    if extras.recovered || extras.notice_arrived || extras.toast_expired {
        mask = mask.union(RegionMask::OVERLAY);
    }
    if extras.commit_applied {
        mask = mask
            .union(RegionMask::TOPBAR)
            .union(RegionMask::LEFT)
            .union(RegionMask::EDITOR)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git));
        if before.branch_or_push_popup_open || after.branch_or_push_popup_open {
            mask = mask.union(RegionMask::OVERLAY);
        }
    }
    if extras.heights_changed {
        mask = mask.union(RegionMask::ROOT);
    }
    mask
}

/// Matches every known `PlatformEvent` variant explicitly; unknown future variants use delta only.
fn classify_event_variant(
    event: &PlatformEvent,
    before: &ImpactSnapshot,
    after: &ImpactSnapshot,
    rebuild: bool,
    delta_mask: RegionMask,
) -> RegionMask {
    let delta_empty = delta_mask.is_empty();
    match event {
        PlatformEvent::Resized { .. }
        | PlatformEvent::ScaleFactorChanged { .. }
        | PlatformEvent::RedrawRequested { .. }
        | PlatformEvent::CloseRequested { .. }
        | PlatformEvent::Minimized { .. }
        | PlatformEvent::Moved { .. }
        | PlatformEvent::WindowDestroyed { .. }
        | PlatformEvent::AccessibilityInvoke { .. }
        | PlatformEvent::WakeRequested
        | PlatformEvent::IdleTimeout => RegionMask::NONE,

        PlatformEvent::KeyInput { .. }
        | PlatformEvent::TextInput { .. }
        | PlatformEvent::ImeComposition { .. }
        | PlatformEvent::ImeCompositionUpdate { .. }
        | PlatformEvent::ImeTargetChanged { .. }
        | PlatformEvent::ClipboardText { .. }
        | PlatformEvent::ClipboardWriteResult { .. } => {
            if rebuild && delta_empty {
                active_input_mask(after)
            } else {
                RegionMask::NONE
            }
        }

        PlatformEvent::PointerWheel { .. } => {
            if rebuild && delta_empty {
                RegionMask::EDITOR
            } else {
                RegionMask::NONE
            }
        }

        PlatformEvent::PointerButton { .. }
        | PlatformEvent::PointerMoved { .. }
        | PlatformEvent::PointerLeft { .. }
        | PlatformEvent::PointerCaptureLost { .. } => {
            if before.layout_prefs_sig[..5] != after.layout_prefs_sig[..5] && !rebuild {
                RegionMask::ROOT
            } else if rebuild && delta_empty {
                active_input_mask(after)
            } else {
                RegionMask::NONE
            }
        }

        PlatformEvent::Focused { .. } => RegionMask::TOPBAR
            .union(RegionMask::LEFT)
            .union(RegionMask::EDITOR),

        PlatformEvent::OutsidePress => {
            if rebuild || before.overlay_sig != after.overlay_sig {
                RegionMask::OVERLAY
            } else {
                RegionMask::NONE
            }
        }

        PlatformEvent::FolderDialogResult { .. } => {
            if rebuild {
                RegionMask::OVERLAY
            } else {
                RegionMask::NONE
            }
        }

        PlatformEvent::HostActionError { .. } => RegionMask::OVERLAY,

        PlatformEvent::SurfaceLost { .. } | PlatformEvent::FontCollectionChanged => {
            RegionMask::ALL
        }

        // Explicit fallback for future `#[non_exhaustive]` `PlatformEvent` variants:
        // rely on the observed state delta rather than blanket invalidating all regions.
        _ => RegionMask::NONE,
    }
}

/// Maps the currently active input sink to its owning region when `rebuild` is true without a
/// narrower generation delta (for example cursor blink/selection or overlay typing).
fn active_input_mask(after: &ImpactSnapshot) -> RegionMask {
    if after.overlay_sig != 0 && after.find_in_files_open {
        return RegionMask::OVERLAY;
    }
    match after.active_input {
        ActiveInput::Editor => RegionMask::EDITOR.union(RegionMask::STATUS),
        ActiveInput::EditorFind => RegionMask::EDITOR,
        ActiveInput::Terminal => after.visible_dock_for(PanelId::Terminal),
        ActiveInput::Search => after.visible_dock_for(PanelId::Search),
        ActiveInput::Commit => after.visible_dock_for(PanelId::Commit),
        ActiveInput::GitLogFilter => after.visible_dock_for(PanelId::Git),
        ActiveInput::BranchFilter | ActiveInput::NewBranch => RegionMask::OVERLAY,
        ActiveInput::SearchInclude | ActiveInput::SearchExclude | ActiveInput::SearchReplace => {
            after.visible_dock_for(PanelId::Search)
        }
    }
}
