// @author kongweiguang
#![deny(unsafe_code)]

//! Compact constructors for validated `LayeredPrimitive` icon layers on a `16x16` grid.

use kpui::prelude::Color;
use kpui::render::{IconLayer, LayeredIconDescriptor, LayeredPrimitive};

use super::palette::IconPalette;

/// Canonical layered icon viewbox edge length.
pub(crate) const ICON_VIEWBOX_PX: f32 = 16.0;

/// Builds a round-capped line segment layer.
pub(super) const fn seg(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    stroke_width: f32,
    color: Color,
) -> IconLayer {
    IconLayer::new(
        LayeredPrimitive::Segment {
            x0,
            y0,
            x1,
            y1,
            stroke_width,
        },
        color,
    )
}

/// Builds a circular outline layer.
pub(super) const fn scircle(
    cx: f32,
    cy: f32,
    r: f32,
    stroke_width: f32,
    color: Color,
) -> IconLayer {
    IconLayer::new(
        LayeredPrimitive::StrokeCircle {
            cx,
            cy,
            r,
            stroke_width,
        },
        color,
    )
}

/// Builds a filled circle layer.
pub(super) const fn fcircle(cx: f32, cy: f32, r: f32, color: Color) -> IconLayer {
    IconLayer::new(LayeredPrimitive::FillCircle { cx, cy, r }, color)
}

/// Builds a rounded-rectangle outline layer.
pub(super) const fn srect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    stroke_width: f32,
    color: Color,
) -> IconLayer {
    IconLayer::new(
        LayeredPrimitive::StrokeRoundRect {
            x,
            y,
            w,
            h,
            r,
            stroke_width,
        },
        color,
    )
}

/// Builds a filled rounded-rectangle layer.
pub(super) const fn frect(x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) -> IconLayer {
    IconLayer::new(LayeredPrimitive::FillRoundRect { x, y, w, h, r }, color)
}

/// Builds a convex polygon layer from borrowed vertices.
pub(super) fn poly(vertices: &[[f32; 2]], color: Color) -> IconLayer {
    IconLayer::new(
        LayeredPrimitive::FillConvexPolygon {
            vertices: vertices.to_vec(),
        },
        color,
    )
}

/// Wraps layers into a validated `16x16` descriptor with a guaranteed valid white fallback.
pub(super) fn descriptor(layers: Vec<IconLayer>) -> LayeredIconDescriptor {
    if let Ok(descriptor) =
        LayeredIconDescriptor::try_new([ICON_VIEWBOX_PX, ICON_VIEWBOX_PX], layers)
    {
        return descriptor;
    }
    let mut size = 4.0_f32;
    loop {
        let offset = 8.0 - size * 0.5;
        if let Ok(descriptor) = LayeredIconDescriptor::try_new(
            [ICON_VIEWBOX_PX, ICON_VIEWBOX_PX],
            vec![frect(offset, offset, size, size, 0.5, Color::WHITE)],
        ) {
            return descriptor;
        }
        size = (size * 0.5).max(0.25);
    }
}

/// Shared three-layer folded-corner document sheet used by language and repo file icons.
///
/// Geometry keeps a uniform `1.5px` optical margin on the vertical axis and a calmer
/// `2.6px` side margin so sheet icons never crowd the Explorer row bounds.
pub(super) fn sheet_base(palette: &IconPalette) -> Vec<IconLayer> {
    vec![
        frect(2.6, 1.5, 10.8, 13.0, 1.8, palette.sheet),
        srect(2.6, 1.5, 10.8, 13.0, 1.8, 0.75, palette.sheet_edge),
        poly(&[[9.5, 1.5], [13.4, 5.4], [9.5, 5.4]], palette.sheet_fold),
    ]
}
