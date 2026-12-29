// @author kongweiguang
#![deny(unsafe_code)]

//! Optical bounding-box balance checks across all file/folder and action icons.

use kpui::render::{AssetSource, IconColorMode, rasterize_layered_icon, rasterize_svg_icon};

use super::file_icons::FileIconKind;
use super::palette::IconVariant;
use super::theme::IconThemeId;
use super::{KodeAssetSource, KodeIcon};

/// Returns `(width_px, height_px, center_x, center_y)` in logical `16x16` units for visible pixels.
fn measure_rgba_bounds(pixels: &[u8], side: u32, alpha_min: u8) -> (f32, f32, f32, f32) {
    let mut min_x = side;
    let mut min_y = side;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut found = false;
    for y in 0..side {
        for x in 0..side {
            let idx = ((y * side + x) * 4 + 3) as usize;
            if pixels[idx] > alpha_min {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(found, "icon rasterized with zero visible pixels");
    let scale = 16.0 / side as f32;
    let w = (max_x - min_x + 1) as f32 * scale;
    let h = (max_y - min_y + 1) as f32 * scale;
    let cx = (min_x as f32 + max_x as f32 + 1.0) * 0.5 * scale;
    let cy = (min_y as f32 + max_y as f32 + 1.0) * 0.5 * scale;
    (w, h, cx, cy)
}

/// Returns `(width_px, height_px, center_x, center_y)` in logical `16x16` units for alpha icons.
fn measure_alpha_bounds(alpha: &[u8], side: u32, alpha_min: u8) -> (f32, f32, f32, f32) {
    let mut min_x = side;
    let mut min_y = side;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut found = false;
    for y in 0..side {
        for x in 0..side {
            if alpha[(y * side + x) as usize] > alpha_min {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(found, "monochrome icon rasterized with zero visible pixels");
    let scale = 16.0 / side as f32;
    let w = (max_x - min_x + 1) as f32 * scale;
    let h = (max_y - min_y + 1) as f32 * scale;
    let cx = (min_x as f32 + max_x as f32 + 1.0) * 0.5 * scale;
    let cy = (min_y as f32 + max_y as f32 + 1.0) * 0.5 * scale;
    (w, h, cx, cy)
}

/// Returns `(min_x, min_y, max_x, max_y, w, h, cx, cy, coverage)` in `16x16` logical units.
fn measure_alpha_rect(alpha: &[u8], side: u32, alpha_min: u8) -> [f32; 9] {
    let mut min_x = side;
    let mut min_y = side;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut lit = 0_u32;
    for y in 0..side {
        for x in 0..side {
            if alpha[(y * side + x) as usize] > alpha_min {
                lit += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(lit > 0, "monochrome icon rasterized with zero visible pixels");
    let scale = 16.0 / side as f32;
    let w = (max_x - min_x + 1) as f32 * scale;
    let h = (max_y - min_y + 1) as f32 * scale;
    let cx = (min_x as f32 + max_x as f32 + 1.0) * 0.5 * scale;
    let cy = (min_y as f32 + max_y as f32 + 1.0) * 0.5 * scale;
    let cov = lit as f32 / (side * side) as f32;
    [
        min_x as f32 * scale,
        min_y as f32 * scale,
        (max_x + 1) as f32 * scale,
        (max_y + 1) as f32 * scale,
        w,
        h,
        cx,
        cy,
        cov,
    ]
}

/// Returns whether a `KodeIcon` is intentionally a thin or compact micro-glyph.
const fn is_micro_glyph(icon: KodeIcon) -> bool {
    matches!(
        icon,
        KodeIcon::ChevronUp
            | KodeIcon::ChevronDown
            | KodeIcon::ChevronLeft
            | KodeIcon::ChevronRight
            | KodeIcon::Minus
            | KodeIcon::WindowMinimize
            | KodeIcon::MoreHorizontal
            | KodeIcon::MoreVertical
            | KodeIcon::Breakpoint
    )
}

/// Enforces uniform, centered optical bounds across all non-micro icons in `KodeIcon::ALL`.
///
/// Prevents regressions where a tool-window stripe or Git icon renders noticeably smaller
/// or off-center beside its `16x16` neighbors.
#[test]
fn all_ui_icons_have_uniform_optical_bounds() {
    let source = KodeAssetSource;
    let side = 32_u16;
    let mut failures = Vec::new();
    for icon in KodeIcon::ALL {
        let data = source
            .resolve_icon(icon.asset_key())
            .unwrap_or_else(|| panic!("missing {icon:?}"));
        let refs: Vec<&str> = data.paths().iter().map(String::as_str).collect();
        let alpha = rasterize_svg_icon(&refs, data.viewbox(), data.stroke_width(), side)
            .unwrap_or_else(|error| panic!("{icon:?} raster failed: {error}"));
        let m = measure_alpha_rect(&alpha, u32::from(side), 24);
        let (w, h, cx, cy) = (m[4], m[5], m[6], m[7]);
        let (major, minor) = (w.max(h), w.min(h));
        if is_micro_glyph(icon) {
            if !(8.0..=15.0).contains(&major) || (cx - 8.0).abs() > 1.2 || (cy - 8.0).abs() > 1.2 {
                failures.push(format!("{icon:?} (micro): w={w:.2} h={h:.2} cx={cx:.2} cy={cy:.2}"));
            }
            continue;
        }
        if !(10.0..=15.0).contains(&major)
            || minor < 9.5
            || (cx - 8.0).abs() > 1.1
            || (cy - 8.0).abs() > 1.1
        {
            failures.push(format!("{icon:?}: w={w:.2} h={h:.2} cx={cx:.2} cy={cy:.2}"));
        }
    }
    assert!(
        failures.is_empty(),
        "UI icon optical bounds out of balance:\n{}",
        failures.join("\n")
    );
}

/// Ensures left and right tool-window stripe icons share matching height, span, and centering.
#[test]
fn stripe_and_git_icons_share_uniform_optical_footprint() {
    let source = KodeAssetSource;
    let side = 32_u16;
    let icons = [
        KodeIcon::Project,
        KodeIcon::GitCommit,
        KodeIcon::Search,
        KodeIcon::GitBranch,
        KodeIcon::Terminal,
        KodeIcon::Problems,
        KodeIcon::Outline,
        KodeIcon::Notifications,
        KodeIcon::GitLog,
        KodeIcon::GitPull,
        KodeIcon::GitPush,
    ];
    let mut failures = Vec::new();
    for icon in icons {
        let data = source
            .resolve_icon(icon.asset_key())
            .unwrap_or_else(|| panic!("missing {icon:?}"));
        let refs: Vec<&str> = data.paths().iter().map(String::as_str).collect();
        let alpha = rasterize_svg_icon(&refs, data.viewbox(), data.stroke_width(), side)
            .unwrap_or_else(|error| panic!("{icon:?} raster failed: {error}"));
        let m = measure_alpha_rect(&alpha, u32::from(side), 24);
        let (w, h, cx, cy) = (m[4], m[5], m[6], m[7]);
        if w < 12.0 || h < 10.0 || w > 14.5 || h > 14.5 || (cx - 8.0).abs() > 1.0 || (cy - 8.0).abs() > 1.05 {
            failures.push(format!("{icon:?}: w={w:.2} h={h:.2} cx={cx:.2} cy={cy:.2}"));
        }
    }
    assert!(
        failures.is_empty(),
        "stripe/git icons optically unbalanced:\n{}",
        failures.join("\n")
    );
}

/// Verifies all 62 Seti file and folder icons sit inside balanced centered optical bounds.
#[test]
fn all_file_and_folder_icons_have_uniform_optical_bounds() {
    let source = KodeAssetSource;
    let side = 32_u16;
    let mut failures = Vec::new();
    for kind in FileIconKind::ALL {
        let key = IconThemeId::Seti.asset_key_for(kind, IconVariant::Dark);
        let data = source
            .resolve_icon(key)
            .unwrap_or_else(|| panic!("missing {kind:?}"));
        let descriptor = data
            .layered_descriptor()
            .unwrap_or_else(|| panic!("missing descriptor for {kind:?}"));
        let image = rasterize_layered_icon(descriptor, side)
            .unwrap_or_else(|error| panic!("{kind:?} raster failed: {error}"));
        let (w, h, cx, cy) = measure_rgba_bounds(image.pixels(), u32::from(side), 24);
        let major = w.max(h);
        let minor = w.min(h);
        let (min_major, max_major, min_minor, max_center_drift) = if kind.is_folder() {
            (12.0, 14.2, 10.0, 1.0)
        } else {
            (10.5, 14.5, 9.0, 1.0)
        };
        if major < min_major
            || major > max_major
            || minor < min_minor
            || (cx - 8.0).abs() > max_center_drift
            || (cy - 8.0).abs() > max_center_drift
        {
            failures.push(format!("{kind:?}: w={w:.2} h={h:.2} cx={cx:.2} cy={cy:.2}"));
        }
    }
    assert!(
        failures.is_empty(),
        "optical bounds out of balance:\n{}",
        failures.join("\n")
    );
}

/// Ensures new context-menu action icons are distinct monochrome symbols with centered bounds.
#[test]
fn context_menu_action_icons_are_distinct_and_balanced() {
    let source = KodeAssetSource;
    let action_icons = [
        KodeIcon::Cut,
        KodeIcon::Copy,
        KodeIcon::Paste,
        KodeIcon::Rename,
        KodeIcon::CopyPath,
    ];
    let mut paths = Vec::new();
    for icon in action_icons {
        let data = source
            .resolve_icon(icon.asset_key())
            .unwrap_or_else(|| panic!("missing {icon:?}"));
        assert_eq!(data.color_mode(), IconColorMode::MonochromeTint);
        let path = data.paths()[0].clone();
        assert!(!paths.contains(&path), "duplicate path for {icon:?}");
        paths.push(path);
        let refs: Vec<&str> = data.paths().iter().map(String::as_str).collect();
        let alpha = rasterize_svg_icon(&refs, data.viewbox(), data.stroke_width(), 32)
            .unwrap_or_else(|error| panic!("{icon:?} raster failed: {error}"));
        let (w, h, cx, cy) = measure_alpha_bounds(&alpha, 32, 24);
        assert!(
            w >= 8.5 && h >= 9.5 && w <= 14.5 && h <= 14.5,
            "{icon:?} bounds out of range: w={w:.2} h={h:.2}"
        );
        assert!(
            (cx - 8.0).abs() <= 1.2 && (cy - 8.0).abs() <= 1.2,
            "{icon:?} off-center: cx={cx:.2} cy={cy:.2}"
        );
    }
}

/// Verifies `FileIconKind::Image` uses a square frame with a sun dot and mountain polygons.
#[test]
fn image_icon_is_a_distinct_photo_frame_with_sun_and_mountains() {
    for file_kind in [
        FileIconKind::Xml,
        FileIconKind::Proto,
        FileIconKind::Graphql,
        FileIconKind::Image,
        FileIconKind::Archive,
        FileIconKind::Ruby,
        FileIconKind::Lua,
        FileIconKind::Vue,
    ] {
        assert!(
            !file_kind.is_folder(),
            "{file_kind:?} must never be classified as a folder"
        );
    }
    let source = KodeAssetSource;
    let img_key = IconThemeId::Seti.asset_key_for(FileIconKind::Image, IconVariant::Dark);
    let img = source
        .resolve_icon(img_key)
        .unwrap_or_else(|| panic!("missing Image icon"));
    let desc = img
        .layered_descriptor()
        .unwrap_or_else(|| panic!("Image icon missing layered descriptor"));
    let mut has_sun = false;
    let mut mountain_count = 0_usize;
    let mut has_frame = false;
    for layer in desc.layers() {
        match layer.primitive() {
            kpui::render::LayeredPrimitive::FillCircle { .. } => has_sun = true,
            kpui::render::LayeredPrimitive::FillConvexPolygon { .. } => mountain_count += 1,
            kpui::render::LayeredPrimitive::StrokeRoundRect { w, h, .. } => {
                // Distinct square-ish photo frame (not a wide short folder).
                has_frame = (*w - *h).abs() <= 1.5;
            }
            _ => {}
        }
    }
    assert!(
        has_frame,
        "Image icon must have a square-ish photo frame: {:?}",
        desc.layers()
    );
    assert!(has_sun, "Image icon must include a sun circle");
    assert!(
        mountain_count >= 2,
        "Image icon must include mountain peaks"
    );
}
