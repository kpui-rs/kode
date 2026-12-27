// @author kongweiguang
#![deny(unsafe_code)]

//! Original multi-color layered folder icons: generic plus 12 special-folder pairs.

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

/// Assembles the folder shell, optional badge plate, and mini glyph in painter order.
fn build_layers(
    palette: &IconPalette,
    expanded: bool,
    badge: Option<FolderBadge>,
    accent: Color,
) -> Vec<IconLayer> {
    let mut layers = if expanded {
        vec![
            frect(1.4, 2.6, 7.2, 3.6, 1.2, palette.folder_tab),
            frect(1.4, 4.2, 13.2, 8.2, 1.8, palette.folder_body),
            poly(
                &[[3.4, 6.8], [15.0, 6.8], [13.4, 13.8], [1.8, 13.8]],
                palette.folder_front,
            ),
            poly(
                &[[3.4, 6.8], [15.0, 6.8], [14.7, 8.0], [3.1, 8.0]],
                palette.folder_hi,
            ),
        ]
    } else {
        vec![
            frect(1.4, 2.8, 7.6, 4.2, 1.3, palette.folder_tab),
            frect(1.4, 4.6, 13.2, 9.0, 2.0, palette.folder_body),
            srect(1.4, 4.6, 13.2, 9.0, 2.0, 0.75, palette.folder_tab),
            frect(2.6, 5.4, 10.8, 1.3, 0.65, palette.folder_hi),
        ]
    };
    if let Some(badge) = badge {
        let (cx, cy) = if expanded { (8.0, 10.5) } else { (8.0, 9.7) };
        layers.push(frect(cx - 3.4, cy - 2.35, 6.8, 4.7, 1.5, accent));
        push_badge_glyph(&mut layers, badge, cx, cy, palette.glyph_dark);
    }
    layers
}

/// Draws the compact inner glyph for one folder badge.
fn push_badge_glyph(layers: &mut Vec<IconLayer>, badge: FolderBadge, cx: f32, cy: f32, ink: Color) {
    match badge {
        FolderBadge::Src => {
            layers.push(seg(cx - 0.5, cy - 1.2, cx - 1.8, cy, 1.1, ink));
            layers.push(seg(cx - 1.8, cy, cx - 0.5, cy + 1.2, 1.1, ink));
            layers.push(seg(cx + 0.5, cy - 1.2, cx + 1.8, cy, 1.1, ink));
            layers.push(seg(cx + 1.8, cy, cx + 0.5, cy + 1.2, 1.1, ink));
        }
        FolderBadge::Tests => {
            layers.push(seg(cx - 1.8, cy + 0.1, cx - 0.5, cy + 1.4, 1.25, ink));
            layers.push(seg(cx - 0.5, cy + 1.4, cx + 1.9, cy - 1.3, 1.25, ink));
        }
        FolderBadge::GitHub => {
            layers.push(fcircle(cx - 1.2, cy + 0.9, 0.62, ink));
            layers.push(fcircle(cx - 1.2, cy - 0.9, 0.62, ink));
            layers.push(fcircle(cx + 1.2, cy - 0.8, 0.62, ink));
            layers.push(seg(cx - 1.2, cy - 0.9, cx - 1.2, cy + 0.9, 1.0, ink));
            layers.push(seg(cx - 1.2, cy + 0.1, cx - 0.2, cy - 0.7, 1.0, ink));
            layers.push(seg(cx - 0.2, cy - 0.7, cx + 1.2, cy - 0.8, 1.0, ink));
        }
        FolderBadge::Docs => {
            for (index, end) in [1.8_f32, 1.3, 0.7].into_iter().enumerate() {
                let y = cy - 0.9 + index as f32 * 0.9;
                layers.push(seg(cx - 1.8, y, cx + end, y, 1.0, ink));
            }
        }
        FolderBadge::Crates => {
            layers.push(srect(cx - 1.8, cy - 1.4, 3.6, 2.8, 0.45, 1.0, ink));
            layers.push(seg(cx, cy - 1.3, cx, cy + 1.3, 1.0, ink));
        }
        FolderBadge::Apps => {
            for (dx, dy) in [(-1.7_f32, -1.4_f32), (0.5, -1.4), (-1.7, 0.2), (0.5, 0.2)] {
                layers.push(frect(cx + dx, cy + dy, 1.2, 1.2, 0.35, ink));
            }
        }
        FolderBadge::Scripts => {
            layers.push(seg(cx - 1.8, cy - 0.8, cx - 0.5, cy, 1.1, ink));
            layers.push(seg(cx - 0.5, cy, cx - 1.8, cy + 0.8, 1.1, ink));
            layers.push(seg(cx - 0.1, cy + 0.9, cx + 1.8, cy + 0.9, 1.1, ink));
        }
        FolderBadge::Config => {
            layers.push(seg(cx - 1.8, cy - 0.7, cx + 1.8, cy - 0.7, 1.0, ink));
            layers.push(seg(cx - 1.8, cy + 0.7, cx + 1.8, cy + 0.7, 1.0, ink));
            layers.push(fcircle(cx - 0.7, cy - 0.7, 0.62, ink));
            layers.push(fcircle(cx + 0.8, cy + 0.7, 0.62, ink));
        }
        FolderBadge::Assets => {
            layers.push(fcircle(cx + 0.9, cy - 0.8, 0.55, ink));
            layers.push(poly(
                &[
                    [cx - 1.9, cy + 1.2],
                    [cx - 0.4, cy - 0.5],
                    [cx + 0.5, cy + 1.2],
                ],
                ink,
            ));
            layers.push(poly(
                &[
                    [cx - 0.1, cy + 1.2],
                    [cx + 0.8, cy + 0.1],
                    [cx + 1.9, cy + 1.2],
                ],
                ink,
            ));
        }
        FolderBadge::Components => {
            layers.push(frect(cx - 0.75, cy - 1.7, 1.5, 1.5, 0.4, ink));
            layers.push(frect(cx - 1.75, cy + 0.1, 1.6, 1.5, 0.4, ink));
            layers.push(frect(cx + 0.15, cy + 0.1, 1.6, 1.5, 0.4, ink));
        }
        FolderBadge::Build => {
            layers.push(srect(cx - 1.7, cy - 1.3, 3.4, 2.6, 0.45, 1.0, ink));
            layers.push(seg(cx - 1.6, cy - 0.35, cx + 1.6, cy - 0.35, 0.9, ink));
            layers.push(seg(cx - 0.5, cy + 0.35, cx + 0.5, cy + 0.35, 0.9, ink));
        }
        FolderBadge::Deps => {
            layers.push(fcircle(cx - 1.1, cy + 0.7, 0.6, ink));
            layers.push(fcircle(cx + 1.1, cy - 0.7, 0.6, ink));
            layers.push(seg(cx - 1.1, cy + 0.7, cx + 1.1, cy - 0.7, 1.0, ink));
        }
    }
}
