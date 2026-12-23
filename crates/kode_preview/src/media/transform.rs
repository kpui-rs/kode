// @author kongweiguang

//! Finite, bounded pan and zoom state for a native canvas image viewport.

use super::MediaError;

const MIN_SCALE: f32 = 0.05;
const MAX_SCALE: f32 = 128.0;

/// Canvas-space scale and translation for an image preview viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewTransform {
    scale: f32,
    translate_x: f32,
    translate_y: f32,
}

impl Default for PreviewTransform {
    /// Creates an unshifted one-to-one preview transform.
    fn default() -> Self {
        Self {
            scale: 1.0,
            translate_x: 0.0,
            translate_y: 0.0,
        }
    }
}

impl PreviewTransform {
    /// Returns the current uniform zoom scale.
    #[must_use]
    pub const fn scale(self) -> f32 {
        self.scale
    }

    /// Returns the horizontal canvas translation.
    #[must_use]
    pub const fn translate_x(self) -> f32 {
        self.translate_x
    }

    /// Returns the vertical canvas translation.
    #[must_use]
    pub const fn translate_y(self) -> f32 {
        self.translate_y
    }

    /// Applies a finite viewport-space pan delta.
    pub fn pan(&mut self, delta_x: f32, delta_y: f32) -> Result<(), MediaError> {
        if !delta_x.is_finite() || !delta_y.is_finite() {
            return Err(MediaError::InvalidTransform);
        }
        let translate_x = self.translate_x + delta_x;
        let translate_y = self.translate_y + delta_y;
        if !translate_x.is_finite() || !translate_y.is_finite() {
            return Err(MediaError::InvalidTransform);
        }
        self.translate_x = translate_x;
        self.translate_y = translate_y;
        Ok(())
    }

    /// Zooms around one viewport point while keeping that point fixed over the same image location.
    pub fn zoom_at(&mut self, factor: f32, view_x: f32, view_y: f32) -> Result<(), MediaError> {
        if !factor.is_finite() || factor <= 0.0 || !view_x.is_finite() || !view_y.is_finite() {
            return Err(MediaError::InvalidTransform);
        }
        let next_scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let ratio = next_scale / self.scale;
        let next_x = view_x - (view_x - self.translate_x) * ratio;
        let next_y = view_y - (view_y - self.translate_y) * ratio;
        if !next_x.is_finite() || !next_y.is_finite() {
            return Err(MediaError::InvalidTransform);
        }
        self.scale = next_scale;
        self.translate_x = next_x;
        self.translate_y = next_y;
        Ok(())
    }
}
