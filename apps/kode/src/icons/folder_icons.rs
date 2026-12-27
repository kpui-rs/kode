// @author kongweiguang
#![deny(unsafe_code)]

//! Original multi-color layered folder icons: generic plus 12 special-folder pairs.
//!
//! Every folder shares the same calm cool-slate shell so Explorer trees read as one
//! architectural family; special folders add only a tiny muted-jewel badge.

use kpui::prelude::Color;
use kpui::render::{IconLayer, LayeredIconDescriptor};

use super::builder::{descriptor, fcircle, frect, poly, seg, srect};
use super::file_icons::FileIconKind;
use super::palette::IconPalette;

/// Mini-badge glyphs placed on special folder fronts.
#[derive(Clone, Copy)]
enum FolderBadge {
    Src,
    Tests,
    GitHub,
    Docs,
    Crates,
    Apps,
    Scripts,
    Config,
    Assets,
    Components,
    Build,
    Deps,
}

/// Builds a folder descriptor for every closed/open folder variant.
pub(super) fn folder_descriptor(
    palette: &IconPalette,
    kind: FileIconKind,
) -> LayeredIconDescriptor {
    let (expanded, badge, accent) = match kind {
        FileIconKind::FolderOpen => (true, None, palette.folder_hi),
        FileIconKind::FolderSrc | FileIconKind::FolderSrcOpen => {
            folder_pair(kind, FolderBadge::Src, palette.src)
        }
        FileIconKind::FolderTests | FileIconKind::FolderTestsOpen => {
            folder_pair(kind, FolderBadge::Tests, palette.tests)
        }
        FileIconKind::FolderGitHub | FileIconKind::FolderGitHubOpen => {
            folder_pair(kind, FolderBadge::GitHub, palette.github)
        }
        FileIconKind::FolderDocs | FileIconKind::FolderDocsOpen => {
            folder_pair(kind, FolderBadge::Docs, palette.docs)
        }
        FileIconKind::FolderCrates | FileIconKind::FolderCratesOpen => {
            folder_pair(kind, FolderBadge::Crates, palette.crates)
        }
        FileIconKind::FolderApps | FileIconKind::FolderAppsOpen => {
            folder_pair(kind, FolderBadge::Apps, palette.apps)
        }
        FileIconKind::FolderScripts | FileIconKind::FolderScriptsOpen => {
            folder_pair(kind, FolderBadge::Scripts, palette.scripts)
        }
        FileIconKind::FolderConfig | FileIconKind::FolderConfigOpen => {
            folder_pair(kind, FolderBadge::Config, palette.config)
        }
        FileIconKind::FolderAssets | FileIconKind::FolderAssetsOpen => {
            folder_pair(kind, FolderBadge::Assets, palette.assets)
        }
        FileIconKind::FolderComponents | FileIconKind::FolderComponentsOpen => {
            folder_pair(kind, FolderBadge::Components, palette.components)
        }
        FileIconKind::FolderBuild | FileIconKind::FolderBuildOpen => {
            folder_pair(kind, FolderBadge::Build, palette.build)
        }
        FileIconKind::FolderDeps | FileIconKind::FolderDepsOpen => {
            folder_pair(kind, FolderBadge::Deps, palette.deps)
        }
        _ => (false, None, palette.folder_hi),
    };
    descriptor(build_layers(palette, expanded, badge, accent))
}

/// Resolves the expanded flag, badge variant, and accent color for one special folder pair.
fn folder_pair(
    kind: FileIconKind,
    badge: FolderBadge,
    accent: Color,
) -> (bool, Option<FolderBadge>, Color) {
    let expanded = matches!(
        kind,
        FileIconKind::FolderSrcOpen
            | FileIconKind::FolderTestsOpen
            | FileIconKind::FolderGitHubOpen
            | FileIconKind::FolderDocsOpen
            | FileIconKind::FolderCratesOpen
            | FileIconKind::FolderAppsOpen
            | FileIconKind::FolderScriptsOpen
            | FileIconKind::FolderConfigOpen
            | FileIconKind::FolderAssetsOpen
            | FileIconKind::FolderComponentsOpen
            | FileIconKind::FolderBuildOpen
            | FileIconKind::FolderDepsOpen
    );
    (expanded, Some(badge), accent)
}

/// Assembles the folder shell, optional micro-badge plate, and mini glyph in painter order.
fn build_layers(
    palette: &IconPalette,
    expanded: bool,
    badge: Option<FolderBadge>,
    accent: Color,
) -> Vec<IconLayer> {
    let mut layers = if expanded {
        open_folder_layers(palette)
    } else {
        closed_folder_layers(palette)
    };
    if let Some(badge) = badge {
        let cx = 11.45;
        let cy = 10.95;
        let half = 2.6;
        layers.push(frect(
            cx - half,
            cy - half,
            half * 2.0,
            half * 2.0,
            1.35,
            accent,
        ));
        push_badge_glyph(&mut layers, badge, cx, cy, palette.glyph_dark);
    }
    layers
}

/// Closed folder: rounded slate shell, raised tab, and one subtle interior lip line.
fn closed_folder_layers(palette: &IconPalette) -> Vec<IconLayer> {
    vec![
        frect(2.0, 2.5, 6.0, 3.5, 1.1, palette.folder_body),
        srect(2.0, 2.5, 6.0, 3.5, 1.1, 1.0, palette.folder_tab),
        frect(2.0, 4.3, 12.0, 8.8, 1.8, palette.folder_body),
        srect(2.0, 4.3, 12.0, 8.8, 1.8, 1.05, palette.folder_tab),
        seg(3.5, 5.9, 12.5, 5.9, 0.7, palette.folder_hi),
    ]
}

/// Open folder: raised tab plus an angled front flap outlined over the back shell.
fn open_folder_layers(palette: &IconPalette) -> Vec<IconLayer> {
    vec![
        frect(2.0, 2.5, 6.0, 3.5, 1.1, palette.folder_body),
        srect(2.0, 2.5, 6.0, 3.5, 1.1, 1.0, palette.folder_tab),
        frect(2.0, 4.3, 12.0, 8.8, 1.4, palette.folder_body),
        poly(
            &[[3.3, 6.4], [13.6, 6.4], [12.8, 13.0], [3.0, 13.0]],
            palette.folder_front,
        ),
        srect(2.0, 4.3, 12.0, 8.8, 1.4, 1.05, palette.folder_tab),
        seg(3.3, 6.4, 13.6, 6.4, 1.1, palette.folder_tab),
        seg(3.3, 6.4, 3.0, 13.0, 1.0, palette.folder_tab),
        seg(13.6, 6.4, 12.8, 13.0, 1.0, palette.folder_tab),
    ]
}

/// Draws the compact inner glyph for one folder micro-badge (at most three layers).
fn push_badge_glyph(layers: &mut Vec<IconLayer>, badge: FolderBadge, cx: f32, cy: f32, ink: Color) {
    match badge {
        FolderBadge::Src => {
            layers.push(seg(cx - 0.8, cy - 1.3, cx - 1.7, cy, 1.05, ink));
            layers.push(seg(cx - 1.7, cy, cx - 0.8, cy + 1.3, 1.05, ink));
            layers.push(seg(cx + 1.4, cy - 1.3, cx + 0.4, cy + 1.3, 1.05, ink));
        }
        FolderBadge::Tests => {
            layers.push(seg(cx - 1.5, cy + 0.1, cx - 0.4, cy + 1.2, 1.2, ink));
            layers.push(seg(cx - 0.4, cy + 1.2, cx + 1.6, cy - 1.1, 1.2, ink));
        }
        FolderBadge::GitHub => {
            layers.push(fcircle(cx + 0.8, cy - 0.8, 0.55, ink));
            layers.push(seg(cx - 0.9, cy - 1.2, cx - 0.9, cy + 1.3, 0.95, ink));
            layers.push(seg(cx - 0.9, cy + 0.1, cx + 0.8, cy - 0.8, 0.95, ink));
        }
        FolderBadge::Docs => {
            layers.push(seg(cx - 1.6, cy - 0.6, cx + 1.6, cy - 0.6, 1.0, ink));
            layers.push(seg(cx - 1.6, cy + 0.7, cx + 0.9, cy + 0.7, 1.0, ink));
        }
        FolderBadge::Crates => {
            layers.push(srect(cx - 1.5, cy - 1.2, 3.0, 2.4, 0.4, 1.0, ink));
            layers.push(seg(cx - 1.3, cy, cx + 1.3, cy, 0.9, ink));
        }
        FolderBadge::Apps => {
            layers.push(srect(cx - 1.4, cy - 1.4, 2.8, 2.8, 0.45, 0.95, ink));
            layers.push(seg(cx - 1.3, cy, cx + 1.3, cy, 0.85, ink));
            layers.push(seg(cx, cy - 1.3, cx, cy + 1.3, 0.85, ink));
        }
        FolderBadge::Scripts => {
            layers.push(seg(cx - 1.5, cy - 1.2, cx - 0.4, cy - 0.1, 1.05, ink));
            layers.push(seg(cx - 0.4, cy - 0.1, cx - 1.5, cy + 1.0, 1.05, ink));
            layers.push(seg(cx - 0.1, cy + 1.1, cx + 1.5, cy + 1.1, 1.05, ink));
        }
        FolderBadge::Config => {
            layers.push(seg(cx - 1.5, cy - 0.7, cx + 1.5, cy - 0.7, 0.95, ink));
            layers.push(seg(cx - 1.5, cy + 0.7, cx + 1.5, cy + 0.7, 0.95, ink));
            layers.push(fcircle(cx + 0.6, cy - 0.7, 0.55, ink));
        }
        FolderBadge::Assets => {
            layers.push(fcircle(cx + 0.9, cy - 0.8, 0.5, ink));
            layers.push(poly(
                &[
                    [cx - 1.7, cy + 1.1],
                    [cx - 0.4, cy - 0.4],
                    [cx + 0.4, cy + 1.1],
                ],
                ink,
            ));
            layers.push(poly(
                &[
                    [cx - 0.1, cy + 1.1],
                    [cx + 0.7, cy + 0.1],
                    [cx + 1.7, cy + 1.1],
                ],
                ink,
            ));
        }
        FolderBadge::Components => {
            layers.push(frect(cx - 0.65, cy - 1.55, 1.3, 1.3, 0.35, ink));
            layers.push(frect(cx - 1.55, cy + 0.1, 1.4, 1.3, 0.35, ink));
            layers.push(frect(cx + 0.15, cy + 0.1, 1.4, 1.3, 0.35, ink));
        }
        FolderBadge::Build => {
            layers.push(srect(cx - 1.5, cy - 1.2, 3.0, 2.4, 0.4, 0.95, ink));
            layers.push(seg(cx - 1.4, cy - 0.3, cx + 1.4, cy - 0.3, 0.8, ink));
            layers.push(seg(cx - 0.5, cy + 0.4, cx + 0.5, cy + 0.4, 0.8, ink));
        }
        FolderBadge::Deps => {
            layers.push(fcircle(cx - 0.9, cy + 0.6, 0.55, ink));
            layers.push(fcircle(cx + 0.9, cy - 0.6, 0.55, ink));
            layers.push(seg(cx - 0.9, cy + 0.6, cx + 0.9, cy - 0.6, 0.9, ink));
        }
    }
}
