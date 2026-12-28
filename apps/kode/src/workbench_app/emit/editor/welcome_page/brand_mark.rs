// @author kongweiguang
#![deny(unsafe_code)]

//! The Obsidian Prism K brand mark, drawn as theme-colored vector canvas commands.
//!
//! The mark is a faceted obsidian prism with a crisp K monogram. Every color comes from
//! the active theme palette and every coordinate is derived from the requested logical size,
//! so it stays sharp at 100% and 150% DPI without embedding raster assets or literal colors.

use kpui::kit::with_alpha;
use kpui::prelude::{Color, Point, Px};
use kpui::types::VectorCommand;

use super::welcome_styles::WelcomePalette;

/// Builds one complete Obsidian Prism K command list for a square logical footprint.
///
/// Commands are intentionally ordered back-to-front: prism body, facet wash, rim, K spine,
/// K arms, then a small accent node. The caller owns the canvas style and footprint override.
pub(crate) fn prism_k_commands(size_px: f32, palette: WelcomePalette) -> Vec<VectorCommand> {
    let size = if size_px.is_finite() {
        size_px.clamp(1.0, 128.0)
    } else {
        48.0
    };
    let at = |x: f32, y: f32| Point::new(Px(x * size), Px(y * size));
    let line = |from: (f32, f32), to: (f32, f32), width: f32, color: Color| VectorCommand::Line {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
        stroke_width: Px(width * size),
        color,
    };
    let poly = |points: &[(f32, f32)], color: Color| VectorCommand::FillPolygon {
        points: points.iter().map(|&(x, y)| at(x, y)).collect(),
        color,
    };

    let outline = [
        (0.50, 0.04),
        (0.76, 0.13),
        (0.93, 0.34),
        (0.93, 0.66),
        (0.76, 0.87),
        (0.50, 0.96),
        (0.24, 0.87),
        (0.07, 0.66),
        (0.07, 0.34),
        (0.24, 0.13),
    ];
    let facet = [
        (0.50, 0.14),
        (0.80, 0.32),
        (0.80, 0.68),
        (0.50, 0.86),
        (0.20, 0.68),
        (0.20, 0.32),
    ];
    vec![
        poly(&outline, palette.frame),
        poly(&facet, with_alpha(palette.accent_soft, 0.22)),
        VectorCommand::StrokePolyline {
            points: outline.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke_width: Px(size * 0.035),
            color: with_alpha(palette.accent, 0.55),
        },
        line(
            (0.50, 0.14),
            (0.34, 0.50),
            0.045,
            with_alpha(palette.accent_fill, 0.55),
        ),
        line(
            (0.50, 0.86),
            (0.34, 0.50),
            0.045,
            with_alpha(palette.card_elevated, 0.55),
        ),
        line((0.34, 0.22), (0.34, 0.78), 0.105, palette.text_body),
        line((0.35, 0.50), (0.69, 0.23), 0.095, palette.accent),
        line((0.35, 0.50), (0.71, 0.76), 0.095, palette.accent_fill),
        VectorCommand::FillCircle {
            center: at(0.69, 0.23),
            radius: Px(size * 0.032),
            color: with_alpha(palette.text_muted, 0.95),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::KodeThemeId;
    use crate::workbench_app::theme::theme_colors_for_preset;

    #[test]
    fn prism_mark_is_finite_and_uses_theme_colors_without_literal_palette_values() {
        let palette = WelcomePalette::from_theme(theme_colors_for_preset(KodeThemeId::Dark));
        for size in [16.0_f32, 48.0, 64.0, 128.0] {
            let commands = prism_k_commands(size, palette);
            assert!(commands.len() >= 8);
            for command in commands {
                assert!(command.mix_digest(0) != 0);
                match command {
                    VectorCommand::Line { stroke_width, .. } => {
                        assert!(stroke_width.0 > 0.0 && stroke_width.0 <= size);
                    }
                    VectorCommand::FillCircle { radius, .. } => {
                        assert!(radius.0 > 0.0 && radius.0 <= size);
                    }
                    VectorCommand::FillPolygon { points, .. } => {
                        assert!(points.len() >= 3);
                        for point in points {
                            assert!(point.x.0 >= 0.0 && point.x.0 <= size);
                            assert!(point.y.0 >= 0.0 && point.y.0 <= size);
                        }
                    }
                    VectorCommand::StrokePolyline {
                        points,
                        stroke_width,
                        ..
                    } => {
                        assert!(points.len() >= 3);
                        assert!(stroke_width.0 > 0.0 && stroke_width.0 <= size);
                    }
                    _ => {}
                }
            }
        }
        let fallback = prism_k_commands(f32::NAN, palette);
        assert!(!fallback.is_empty());
    }

    #[test]
    fn mark_body_uses_active_frame_and_k_uses_active_accent() {
        let palette = WelcomePalette::from_theme(theme_colors_for_preset(KodeThemeId::Light));
        let commands = prism_k_commands(48.0, palette);
        assert!(commands.iter().any(|command| matches!(
            command,
            VectorCommand::FillPolygon { color, .. } if *color == palette.frame
        )));
        assert!(commands.iter().any(|command| matches!(
            command,
            VectorCommand::Line { color, .. } if *color == palette.accent
        )));
        assert!(commands.iter().any(|command| matches!(
            command,
            VectorCommand::Line { color, .. } if *color == palette.accent_fill
        )));
    }
}
