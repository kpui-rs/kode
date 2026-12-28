// @author kongweiguang
#![deny(unsafe_code)]

//! Focused regression tests for icon semantics, snapping, themes, and edge cases.

use kpui::render::{
    AssetKey, AssetSource, IconAtlas, IconColorMode, IconError, LayeredPrimitive,
    rasterize_layered_icon, rasterize_svg_icon,
};

use super::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
use super::palette::{IconPalette, IconVariant};
use super::theme::{IconThemeId, resolve_themed_file_icon};
use super::{KodeAssetSource, KodeIcon};
use crate::workbench_app::shell_state::PanelId;

const DPI_SIDES: [u16; 3] = [16, 20, 24];

/// Every legacy framework `IconId` maps onto the matching first-party `KodeIcon`.
#[test]
fn legacy_icon_ids_map_to_unified_kode_geometry() {
    use kpui::prelude::IconId;
    let pairs = [
        (IconId::NewFile, KodeIcon::NewFile),
        (IconId::NewFolder, KodeIcon::NewFolder),
        (IconId::Refresh, KodeIcon::Refresh),
        (IconId::CollapseAll, KodeIcon::CollapseAll),
        (IconId::ExpandAll, KodeIcon::ExpandAll),
        (IconId::Locate, KodeIcon::Locate),
        (IconId::ListFlat, KodeIcon::ListFlat),
        (IconId::Trash, KodeIcon::Trash),
        (IconId::Settings, KodeIcon::Settings),
        (IconId::Search, KodeIcon::Search),
        (IconId::Project, KodeIcon::Project),
        (IconId::Output, KodeIcon::Output),
        (IconId::Plugins, KodeIcon::Plugins),
        (IconId::Notifications, KodeIcon::Notifications),
        (IconId::Menu, KodeIcon::Menu),
        (IconId::ChevronDown, KodeIcon::ChevronDown),
        (IconId::ChevronRight, KodeIcon::ChevronRight),
        (IconId::ChevronLeft, KodeIcon::ChevronLeft),
        (IconId::ArrowUp, KodeIcon::ArrowUp),
        (IconId::ArrowDown, KodeIcon::ArrowDown),
        (IconId::ArrowLeft, KodeIcon::ArrowLeft),
        (IconId::ArrowRight, KodeIcon::ArrowRight),
        (IconId::Close, KodeIcon::Close),
        (IconId::Plus, KodeIcon::Plus),
        (IconId::Minus, KodeIcon::Minus),
        (IconId::MoreHorizontal, KodeIcon::MoreHorizontal),
        (IconId::MoreVertical, KodeIcon::MoreVertical),
        (IconId::WindowMinimize, KodeIcon::WindowMinimize),
        (IconId::WindowMaximize, KodeIcon::WindowMaximize),
        (IconId::WindowClose, KodeIcon::WindowClose),
        (IconId::Folder, KodeIcon::Folder),
        (IconId::FolderOpen, KodeIcon::FolderOpen),
        (IconId::File, KodeIcon::File),
        (IconId::Preview, KodeIcon::Preview),
        (IconId::Tag, KodeIcon::Tag),
        (IconId::ErrorCircle, KodeIcon::ErrorCircle),
        (IconId::WarningTriangle, KodeIcon::WarningTriangle),
        (IconId::Palette, KodeIcon::Palette),
        (IconId::Code, KodeIcon::Code),
        (IconId::Keyboard, KodeIcon::Keyboard),
        (IconId::Info, KodeIcon::Info),
        (IconId::Sliders, KodeIcon::Sliders),
    ];
    assert_eq!(pairs.len(), IconId::ALL.len());
    for (legacy, unified) in pairs {
        assert_eq!(KodeIcon::from(legacy), unified, "legacy {legacy:?}");
        assert_eq!(KodeIcon::from(legacy).source(), unified.source());
    }
}

/// Paired and sibling actions carry distinct, recognisable path geometry.
#[test]
fn semantic_pairs_and_siblings_are_distinct() {
    let paths = [
        KodeIcon::CollapseAll,
        KodeIcon::ExpandAll,
        KodeIcon::GitCommit,
        KodeIcon::GitBranch,
        KodeIcon::GitPull,
        KodeIcon::GitPush,
        KodeIcon::DiffSideBySide,
        KodeIcon::DiffTopBottom,
        KodeIcon::DiffUnified,
        KodeIcon::ListFlat,
        KodeIcon::Project,
        KodeIcon::Folder,
        KodeIcon::FolderOpen,
    ];
    for (index, first) in paths.iter().enumerate() {
        for second in &paths[index + 1..] {
            assert_ne!(
                first.path_data(),
                second.path_data(),
                "semantic collision between {first:?} and {second:?}"
            );
        }
    }
    assert_eq!(KodeIcon::CollapseAll.path_data().matches('M').count(), 2);
    assert_eq!(KodeIcon::ExpandAll.path_data().matches('M').count(), 2);
    assert_eq!(PanelId::Project.icon_source(), KodeIcon::Project.source());
    assert_eq!(PanelId::Project.label_key(), "common-panel-project");
}

/// Uppercase extensions, compound suffixes, and unknown extensions classify deterministically.
#[test]
fn extension_edge_cases_classify_deterministically() {
    let cases = [
        ("MAIN.RS", FileIconKind::Rust),
        ("Photo.JPG", FileIconKind::Image),
        ("ARCHIVE.TAR.GZ", FileIconKind::Archive),
        ("archive.tar.bz2", FileIconKind::Archive),
        ("types.d.ts", FileIconKind::TypeScript),
        ("decl.D.TS", FileIconKind::TypeScript),
        ("component.test.TSX", FileIconKind::TypeScriptReact),
        ("vite.config.mts", FileIconKind::TypeScript),
        ("README.MD", FileIconKind::Markdown),
        ("Cargo.TOML", FileIconKind::Cargo),
        ("package-lock.JSON", FileIconKind::Lock),
        ("Dockerfile.PROD", FileIconKind::Docker),
        ("LICENSE.txt", FileIconKind::License),
        (".ENV.LOCAL", FileIconKind::Env),
        ("Makefile", FileIconKind::Config),
        ("mystery.unknown", FileIconKind::GenericFile),
        ("no_extension", FileIconKind::GenericFile),
    ];
    for (label, expected) in cases {
        assert_eq!(
            classify_entry_icon(label, EntryKind::File),
            expected,
            "misclassified {label}"
        );
    }
    assert_eq!(
        classify_entry_icon("SRC", EntryKind::FolderCollapsed),
        FileIconKind::FolderSrc
    );
    assert_eq!(
        classify_entry_icon("SRC", EntryKind::FolderExpanded),
        FileIconKind::FolderSrcOpen
    );
    let generic = KodeAssetSource
        .resolve_icon(IconThemeId::Seti.asset_key_for(FileIconKind::GenericFile, IconVariant::Dark))
        .unwrap_or_else(|| panic!("generic file icon must resolve"));
    let descriptor = generic
        .layered_descriptor()
        .unwrap_or_else(|| panic!("generic file icon must be layered"));
    let raster = rasterize_layered_icon(descriptor, 16)
        .unwrap_or_else(|error| panic!("generic file raster failed: {error}"));
    assert!(raster.pixels().chunks_exact(4).any(|px| px[3] > 0));
}

/// Monochrome line themes stay tintable, non-blank, and consistent across DPI sizes.
#[test]
fn monochrome_themes_resolve_across_dpi_without_blank() {
    let source = KodeAssetSource;
    let kinds = [
        FileIconKind::Rust,
        FileIconKind::Folder,
        FileIconKind::FolderOpen,
        FileIconKind::Git,
        FileIconKind::Image,
        FileIconKind::GenericFile,
    ];
    for theme in [IconThemeId::Minimal, IconThemeId::Lucide] {
        for kind in kinds {
            for variant in [IconVariant::Dark, IconVariant::Light] {
                let data = source
                    .resolve_icon(theme.asset_key_for(kind, variant))
                    .unwrap_or_else(|| panic!("missing {theme:?} {kind:?}"));
                assert_eq!(data.color_mode(), IconColorMode::MonochromeTint);
                assert_eq!(data.viewbox(), [16.0, 16.0]);
                assert!(!data.paths().is_empty());
                let paths: Vec<&str> = data.paths().iter().map(String::as_str).collect();
                for side in DPI_SIDES {
                    let alpha =
                        rasterize_svg_icon(&paths, data.viewbox(), data.stroke_width(), side)
                            .unwrap_or_else(|error| panic!("raster failed: {error}"));
                    assert!(alpha.iter().any(|&value| value > 0));
                }
            }
        }
    }
}

/// Missing icon themes and unknown kind ids fall back cleanly instead of rendering blank.
#[test]
fn missing_theme_and_unknown_kind_fall_back_cleanly() {
    assert_eq!(
        IconThemeId::from_config("custom-missing"),
        IconThemeId::Seti
    );
    let ns = IconThemeId::Seti.base_namespace().to_le_bytes();
    let id = 9999_u64.to_le_bytes();
    let mut key_bytes = [0_u8; 16];
    key_bytes[..8].copy_from_slice(&ns);
    key_bytes[8..].copy_from_slice(&id);
    let key = AssetKey::from_bytes(key_bytes);
    let fallback = resolve_themed_file_icon(key)
        .unwrap_or_else(|| panic!("unknown kind must fall back to GenericFile"));
    assert_eq!(fallback.color_mode(), IconColorMode::PolychromeRgba);
    assert!(fallback.layered_descriptor().is_some());
    assert!(
        resolve_themed_file_icon(AssetKey::from_bytes([99; 16])).is_none(),
        "unknown namespace should remain unresolvable"
    );
}

/// A tiny atlas budget reports exhaustion instead of panicking or rendering tofu.
#[test]
fn tiny_icon_atlas_budget_reports_exhaustion() {
    let mut atlas = IconAtlas::new(16, 16);
    let result = atlas.get_or_load(
        &KodeAssetSource,
        KodeIcon::Project.asset_key(),
        16,
        1.0,
        IconColorMode::MonochromeTint,
    );
    assert!(
        matches!(result, Err(IconError::BudgetExhausted { .. })),
        "expected graceful budget exhaustion, got {result:?}"
    );
}

/// File-type accents stay desaturated so Explorer and tabs remain calm on both themes.
#[test]
fn file_icon_palette_accents_stay_low_saturation() {
    fn assert_restrained(name: &str, palette: IconPalette) {
        let colors = [
            palette.src,
            palette.tests,
            palette.github,
            palette.docs,
            palette.crates,
            palette.apps,
            palette.scripts,
            palette.config,
            palette.assets,
            palette.components,
            palette.deps,
            palette.rust,
            palette.rust_hi,
            palette.typescript,
            palette.tsx,
            palette.javascript,
            palette.jsx,
            palette.python_blue,
            palette.python_yellow,
            palette.go,
            palette.jvm,
            palette.kotlin,
            palette.c_blue,
            palette.cpp_indigo,
            palette.html,
            palette.css,
            palette.scss,
            palette.json,
            palette.yaml,
            palette.toml_slate,
            palette.toml_blue,
            palette.markdown,
            palette.sql,
            palette.shell,
            palette.git,
            palette.docker,
            palette.lock,
            palette.license,
            palette.env,
            palette.xml,
            palette.proto,
            palette.graphql,
            palette.image,
            palette.archive,
            palette.binary,
            palette.generic,
            palette.ruby,
            palette.lua,
            palette.vue,
            palette.text,
        ];
        for (index, color) in colors.into_iter().enumerate() {
            let [r, g, b, a] = color.to_rgba8_premul();
            assert_eq!(a, 255, "{name} accent {index} must be opaque");
            let spread = u16::from(r.max(g).max(b)) - u16::from(r.min(g).min(b));
            assert!(
                spread <= 80,
                "{name} accent {index} is too saturated: {r},{g},{b} spread {spread}"
            );
        }
    }
    assert_restrained("dark", IconPalette::dark());
    assert_restrained("light", IconPalette::light());
}

/// Closed/open folder icon pairs share one bounding box so expansion never jitters rows.
#[test]
fn folder_pairs_keep_identical_bounds() {
    fn bounds(kind: FileIconKind) -> [f32; 4] {
        let source = KodeAssetSource;
        let data = source
            .resolve_icon(IconThemeId::Seti.asset_key_for(kind, IconVariant::Dark))
            .unwrap_or_else(|| panic!("missing {kind:?}"));
        let descriptor = data
            .layered_descriptor()
            .unwrap_or_else(|| panic!("missing descriptor for {kind:?}"));
        let mut out = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for layer in descriptor.layers() {
            let half = match layer.primitive() {
                LayeredPrimitive::Segment { stroke_width, .. }
                | LayeredPrimitive::StrokeCircle { stroke_width, .. }
                | LayeredPrimitive::StrokeRoundRect { stroke_width, .. } => stroke_width * 0.5,
                _ => 0.0,
            };
            let (x0, y0, x1, y1) = match layer.primitive() {
                LayeredPrimitive::Segment { x0, y0, x1, y1, .. } => {
                    (x0.min(*x1), y0.min(*y1), x0.max(*x1), y0.max(*y1))
                }
                LayeredPrimitive::StrokeCircle { cx, cy, r, .. }
                | LayeredPrimitive::FillCircle { cx, cy, r } => (cx - r, cy - r, cx + r, cy + r),
                LayeredPrimitive::StrokeRoundRect { x, y, w, h, .. }
                | LayeredPrimitive::FillRoundRect { x, y, w, h, .. } => (*x, *y, x + w, y + h),
                LayeredPrimitive::FillConvexPolygon { vertices } => {
                    let mut min = [f32::INFINITY, f32::INFINITY];
                    let mut max = [f32::NEG_INFINITY, f32::NEG_INFINITY];
                    for v in vertices {
                        min[0] = min[0].min(v[0]);
                        min[1] = min[1].min(v[1]);
                        max[0] = max[0].max(v[0]);
                        max[1] = max[1].max(v[1]);
                    }
                    (min[0], min[1], max[0], max[1])
                }
                _ => panic!("unsupported primitive in {kind:?}"),
            };
            out[0] = out[0].min(x0 - half);
            out[1] = out[1].min(y0 - half);
            out[2] = out[2].max(x1 + half);
            out[3] = out[3].max(y1 + half);
        }
        out
    }
    for kind in FileIconKind::ALL {
        if !kind.is_folder() || (kind as u16).is_multiple_of(2) {
            continue;
        }
        let open = FileIconKind::from_id(kind as u16 + 1)
            .unwrap_or_else(|| panic!("missing open pair for {kind:?}"));
        let closed_bounds = bounds(kind);
        let open_bounds = bounds(open);
        for axis in 0..4 {
            assert!(
                (closed_bounds[axis] - open_bounds[axis]).abs() <= 0.001,
                "{kind:?}/{open:?} bounds differ on axis {axis}: {closed_bounds:?} vs {open_bounds:?}"
            );
        }
    }
}
