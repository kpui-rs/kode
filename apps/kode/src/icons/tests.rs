// @author kongweiguang
#![deny(unsafe_code)]

//! Coverage, validation, multi-color, classification, and headless Explorer tests for Kode icons.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
use kpui::render::{
    AssetKey, AssetSource, DEFAULT_ICON_ATLAS_BUDGET_BYTES, DEFAULT_POLYCHROME_ICON_BUDGET_BYTES,
    IconAtlas, IconColorMode, LayeredPrimitive, MAX_LAYERED_ICON_LAYERS,
    MAX_LAYERED_ICON_POLY_VERTS, VectorIconData, rasterize_layered_icon, rasterize_svg_icon,
};

use super::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
use super::palette::{IconPalette, IconVariant};
use super::theme::IconThemeId;
use super::{KodeAssetSource, KodeIcon};

const DPI_TARGETS: [(f32, u16); 4] = [(1.0, 16), (1.25, 20), (1.5, 24), (2.0, 32)];

/// Verifies layer geometry stays inside the bounded KPUI descriptor contract.
fn assert_valid_descriptor(kind: FileIconKind, data: &VectorIconData) {
    assert_eq!(
        data.color_mode(),
        IconColorMode::PolychromeRgba,
        "{kind:?} must resolve to a polychrome layered icon"
    );
    assert_eq!(data.viewbox(), [16.0, 16.0], "{kind:?} viewbox mismatch");
    let descriptor = data
        .layered_descriptor()
        .unwrap_or_else(|| panic!("{kind:?} must be a layered descriptor"));
    let layers = descriptor.layers();
    assert!(
        (1..=MAX_LAYERED_ICON_LAYERS).contains(&layers.len()),
        "{kind:?} has {} layers",
        layers.len()
    );
    assert!(
        layers.len() >= 2,
        "{kind:?} collapsed to the single-layer validation fallback"
    );
    for layer in layers {
        if let LayeredPrimitive::FillConvexPolygon { vertices } = layer.primitive() {
            assert!(
                (3..=MAX_LAYERED_ICON_POLY_VERTS).contains(&vertices.len()),
                "{kind:?} polygon has {} vertices",
                vertices.len()
            );
        }
    }
}

/// Verifies at least one visible pixel exists at the requested raster edge.
fn assert_rasterized_non_empty(kind: FileIconKind, data: &VectorIconData, side: u16) {
    let descriptor = data
        .layered_descriptor()
        .unwrap_or_else(|| panic!("{kind:?} missing descriptor"));
    let image = rasterize_layered_icon(descriptor, side)
        .unwrap_or_else(|error| panic!("{kind:?} failed at {side}px: {error}"));
    assert_eq!(image.width(), u32::from(side));
    assert_eq!(image.height(), u32::from(side));
    assert!(
        image.pixels().chunks_exact(4).any(|pixel| pixel[3] > 0),
        "{kind:?} rasterized blank at {side}px"
    );
}

/// Verifies one monochrome theme glyph resolves to a tintable non-empty vector outline.
fn assert_monochrome_vector(kind: FileIconKind, data: &VectorIconData, side: u16) {
    assert_eq!(
        data.color_mode(),
        IconColorMode::MonochromeTint,
        "{kind:?} must resolve to a monochrome tintable icon"
    );
    assert_eq!(data.viewbox(), [16.0, 16.0], "{kind:?} viewbox mismatch");
    assert!((1.25..=1.35).contains(&data.stroke_width()));
    assert!(!data.paths().is_empty() && data.paths()[0].starts_with('M'));
    let paths: Vec<&str> = data.paths().iter().map(String::as_str).collect();
    let alpha = rasterize_svg_icon(&paths, data.viewbox(), data.stroke_width(), side)
        .unwrap_or_else(|error| panic!("{kind:?} monochrome raster failed: {error}"));
    assert!(
        alpha.iter().any(|&value| value > 0),
        "{kind:?} monochrome icon rasterized blank at {side}px"
    );
}

/// All 60 monochrome UI icons resolve, validate, and rasterize at every physical DPI.
#[test]
fn all_kode_icons_resolve_and_rasterize_across_dpi() {
    let source = KodeAssetSource;
    let mut atlas = IconAtlas::new(
        DEFAULT_ICON_ATLAS_BUDGET_BYTES,
        DEFAULT_POLYCHROME_ICON_BUDGET_BYTES,
    );
    for icon in KodeIcon::ALL {
        let key = icon.asset_key();
        assert_eq!(KodeIcon::from_asset_key(key), Some(icon));
        let data = source
            .resolve_icon(key)
            .unwrap_or_else(|| panic!("missing UI icon {icon:?}"));
        assert_eq!(data.color_mode(), IconColorMode::MonochromeTint);
        assert_eq!(data.viewbox(), [16.0, 16.0]);
        assert!((1.25..=1.35).contains(&data.stroke_width()));
        assert!(!data.paths().is_empty());
        assert!(data.paths()[0].starts_with('M'));
        for (scale, side) in DPI_TARGETS {
            let cached = atlas
                .get_or_load(&source, key, side, scale, IconColorMode::MonochromeTint)
                .unwrap_or_else(|error| panic!("{icon:?} raster failed: {error}"));
            assert_eq!((cached.width(), cached.height()), (side, side));
            assert!(
                cached.pixels().as_bytes().iter().any(|&byte| byte > 0),
                "{icon:?} rasterized blank at {side}px"
            );
        }
    }
    assert!(
        source
            .resolve_icon(AssetKey::from_bytes([99; 16]))
            .is_none()
    );
}

/// All 62 file/folder kinds validate under every theme and polarity variant across DPI sizes.
#[test]
fn all_file_and_folder_icons_validate_and_rasterize_across_themes_and_dpi() {
    let source = KodeAssetSource;
    for theme in IconThemeId::ALL {
        for variant in IconVariant::ALL {
            for kind in FileIconKind::ALL {
                let key = theme.asset_key_for(kind, variant);
                let data = source
                    .resolve_icon(key)
                    .unwrap_or_else(|| panic!("missing {theme:?}/{variant:?}/{kind:?}"));
                if theme == IconThemeId::Seti {
                    assert_valid_descriptor(kind, &data);
                    for (_, side) in DPI_TARGETS {
                        assert_rasterized_non_empty(kind, &data, side);
                    }
                } else {
                    assert_monochrome_vector(kind, &data, 16);
                }
            }
        }
    }
}

/// Representative language and folder icons produce genuine multi-color RGBA8 bitmaps.
#[test]
fn representative_icons_are_true_polychrome_with_multiple_rgb_colors() {
    let source = KodeAssetSource;
    let kinds = [
        FileIconKind::Rust,
        FileIconKind::Python,
        FileIconKind::TypeScript,
        FileIconKind::FolderSrc,
        FileIconKind::FolderTests,
        FileIconKind::Cargo,
        FileIconKind::Docker,
        FileIconKind::Git,
    ];
    for variant in [IconVariant::Dark, IconVariant::Light] {
        for kind in kinds {
            let key = IconThemeId::Seti.asset_key_for(kind, variant);
            let data = source
                .resolve_icon(key)
                .unwrap_or_else(|| panic!("missing {kind:?}"));
            assert_eq!(data.color_mode(), IconColorMode::PolychromeRgba);
            let descriptor = data
                .layered_descriptor()
                .unwrap_or_else(|| panic!("missing descriptor for {kind:?}"));
            let image = rasterize_layered_icon(descriptor, 32)
                .unwrap_or_else(|error| panic!("{kind:?} raster failed: {error}"));
            let mut colors = BTreeSet::new();
            for pixel in image.pixels().chunks_exact(4) {
                if pixel[3] > 32 {
                    colors.insert([pixel[0], pixel[1], pixel[2]]);
                }
            }
            assert!(
                colors.len() >= 2,
                "{kind:?} produced only {} distinct visible RGB colors",
                colors.len()
            );
        }
    }
}

/// Generic Dark folders must read as calm cool slate, never saturated yellow blocks.
#[test]
fn generic_dark_folder_pixels_stay_within_muted_cool_slate_bounds() {
    let palette = IconPalette::dark();
    for color in [
        palette.folder_tab,
        palette.folder_body,
        palette.folder_front,
        palette.folder_hi,
    ] {
        let [r, g, b, a] = color.to_rgba8_premul();
        assert_eq!(a, 255);
        assert!(b >= r, "folder token must stay cool: {r},{g},{b}");
        assert!(
            u16::from(b) - u16::from(r) <= 32,
            "folder token is too warm/saturated: {r},{g},{b}"
        );
        assert!(
            u16::from(r) <= u16::from(g) + 8,
            "folder token must not tilt yellow: {r},{g},{b}"
        );
    }
    let key = IconThemeId::Seti.asset_key_for(FileIconKind::Folder, IconVariant::Dark);
    let data = KodeAssetSource
        .resolve_icon(key)
        .unwrap_or_else(|| panic!("missing dark generic folder icon"));
    let descriptor = data
        .layered_descriptor()
        .unwrap_or_else(|| panic!("dark folder missing layered descriptor"));
    let image = rasterize_layered_icon(descriptor, 32)
        .unwrap_or_else(|error| panic!("dark folder raster failed: {error}"));
    let mut visible = 0_usize;
    for pixel in image.pixels().chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        if alpha < 220 {
            continue;
        }
        let r = u32::from(pixel[0]) * 255 / alpha;
        let g = u32::from(pixel[1]) * 255 / alpha;
        let b = u32::from(pixel[2]) * 255 / alpha;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        assert!(
            max - min <= 48,
            "dark folder pixel is too saturated: {r},{g},{b}"
        );
        assert!(
            r <= b + 12 && r <= g + 12,
            "dark folder pixel must not read yellow: {r},{g},{b}"
        );
        visible += 1;
    }
    assert!(
        visible > 100,
        "dark folder rasterized too few opaque pixels"
    );
}

/// Verifies all 12 special folder names classify to exact closed and open variants.
#[test]
fn classifies_special_folders_exactly() {
    let folders = [
        ("src", FileIconKind::FolderSrc, FileIconKind::FolderSrcOpen),
        (
            "tests",
            FileIconKind::FolderTests,
            FileIconKind::FolderTestsOpen,
        ),
        (
            ".github",
            FileIconKind::FolderGitHub,
            FileIconKind::FolderGitHubOpen,
        ),
        (
            "docs",
            FileIconKind::FolderDocs,
            FileIconKind::FolderDocsOpen,
        ),
        (
            "crates",
            FileIconKind::FolderCrates,
            FileIconKind::FolderCratesOpen,
        ),
        (
            "apps",
            FileIconKind::FolderApps,
            FileIconKind::FolderAppsOpen,
        ),
        (
            "scripts",
            FileIconKind::FolderScripts,
            FileIconKind::FolderScriptsOpen,
        ),
        (
            "config",
            FileIconKind::FolderConfig,
            FileIconKind::FolderConfigOpen,
        ),
        (
            "assets",
            FileIconKind::FolderAssets,
            FileIconKind::FolderAssetsOpen,
        ),
        (
            "components",
            FileIconKind::FolderComponents,
            FileIconKind::FolderComponentsOpen,
        ),
        (
            "dist",
            FileIconKind::FolderBuild,
            FileIconKind::FolderBuildOpen,
        ),
        (
            "node_modules",
            FileIconKind::FolderDeps,
            FileIconKind::FolderDepsOpen,
        ),
    ];
    for (name, closed, open) in folders {
        assert_eq!(
            classify_entry_icon(name, EntryKind::FolderCollapsed),
            closed,
            "collapsed folder {name}"
        );
        assert_eq!(
            classify_entry_icon(name, EntryKind::FolderExpanded),
            open,
            "expanded folder {name}"
        );
    }
    assert_eq!(
        classify_entry_icon("unmatched", EntryKind::FolderCollapsed),
        FileIconKind::Folder
    );
    assert_eq!(
        classify_entry_icon("unmatched", EntryKind::FolderExpanded),
        FileIconKind::FolderOpen
    );
}

/// Verifies every supported filename/extension classifies to its exact file variant.
#[test]
fn classifies_file_extensions_exactly() {
    let files = [
        ("main.rs", FileIconKind::Rust),
        ("Cargo.toml", FileIconKind::Cargo),
        ("config.toml", FileIconKind::Toml),
        ("settings.json", FileIconKind::Json),
        ("ci.yaml", FileIconKind::Yaml),
        ("README.md", FileIconKind::Markdown),
        ("index.ts", FileIconKind::TypeScript),
        ("app.tsx", FileIconKind::TypeScriptReact),
        ("index.js", FileIconKind::JavaScript),
        ("app.jsx", FileIconKind::JavaScriptReact),
        ("main.py", FileIconKind::Python),
        ("main.c", FileIconKind::C),
        ("lib.cpp", FileIconKind::Cpp),
        ("run.sh", FileIconKind::Shell),
        ("index.html", FileIconKind::Html),
        ("app.css", FileIconKind::Css),
        ("styles.scss", FileIconKind::Css),
        ("query.sql", FileIconKind::Sql),
        ("main.go", FileIconKind::Go),
        ("App.java", FileIconKind::Jvm),
        ("Main.kt", FileIconKind::Jvm),
        ("notes.txt", FileIconKind::Text),
        ("diagram.xml", FileIconKind::Xml),
        ("pom.xml", FileIconKind::Html),
        ("message.proto", FileIconKind::Proto),
        ("schema.graphql", FileIconKind::Graphql),
        ("Cargo.lock", FileIconKind::Lock),
        ("package-lock.json", FileIconKind::Lock),
        (".env", FileIconKind::Env),
        (".env.local", FileIconKind::Env),
        ("app.conf", FileIconKind::Config),
        (".editorconfig", FileIconKind::Config),
        ("pixel.png", FileIconKind::Image),
        ("bundle.zip", FileIconKind::Archive),
        ("tool.exe", FileIconKind::Binary),
        ("script.rb", FileIconKind::Ruby),
        ("init.lua", FileIconKind::Lua),
        ("App.vue", FileIconKind::Vue),
        (".gitignore", FileIconKind::Git),
        ("Dockerfile.prod", FileIconKind::Docker),
        ("LICENSE", FileIconKind::License),
        ("mystery.unknown", FileIconKind::GenericFile),
    ];
    for (label, expected) in files {
        assert_eq!(
            classify_entry_icon(label, EntryKind::File),
            expected,
            "file {label}"
        );
    }
}

/// Builds an isolated test workspace containing representative multi-color file/folder rows.
fn write_e2e_workspace(root: &std::path::Path) {
    let _ = std::fs::create_dir_all(root.join("src"));
    let _ = std::fs::create_dir_all(root.join("tests"));
    for (name, body) in [
        ("main.rs", "fn main() {}\n"),
        ("Cargo.toml", "[package]\nname = \"demo\"\n"),
        ("README.md", "# Demo\n"),
        ("Dockerfile", "FROM scratch\n"),
    ] {
        let _ = std::fs::write(root.join(name), body);
    }
    let _ = std::fs::write(root.join("src/lib.rs"), "pub fn lib() {}\n");
    let _ = std::fs::write(root.join("tests/smoke.rs"), "#[test] fn ok() {}\n");
}

/// End-to-end headless runtime: Explorer emits multi-color `RetainedSprite` icons in `FramePlan`.
#[test]
fn headless_explorer_emits_multicolor_retained_sprite_icons() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-icons-e2e-{}-{nonce}", std::process::id()));
    write_e2e_workspace(&root);
    let session = crate::fixture::create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        &root,
        WindowId::INVALID,
    );
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&root);
            panic!("headless runtime creation failed: {error}");
        }
    };
    let frame = session.runtime.frame_plan();
    let color_sprites: Vec<_> = frame
        .retained_sprites()
        .iter()
        .filter(|sprite| sprite.flags & (1 << 31) != 0)
        .collect();
    assert!(
        color_sprites.len() >= 3,
        "expected Explorer multi-color retained sprites, got {}",
        color_sprites.len()
    );
    for sprite in &color_sprites {
        assert!(sprite.bounds[2] > 0.0 && sprite.bounds[3] > 0.0);
    }
    assert!(!frame.quads().is_empty());
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}
