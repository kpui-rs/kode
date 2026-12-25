// @author kongweiguang
#![deny(unsafe_code)]

//! Shared design-token accessors and centralized non-ladder pixel constants for `chrome/`.
//!
//! Standard spacing (`4..=24`), font (`11..=24`), and radius (`0..=12`, `999`) steps come
//! directly from [`kpui::style::tokens`]. Values that sit between ladder steps for exact
//! pixel parity are declared once here instead of scattering literals across style modules.

use kpui::prelude::Px;
use kpui::style::tokens::{BaseTokens, FontScale, MotionScale, RadiusScale, SpacingScale};

/// Returns the default Layer-1 foundational token bundle (`BaseTokens::default()`).
#[allow(dead_code, reason = "Entry point for callers needing full Layer-1 token metadata")]
#[inline]
pub(crate) fn base_tokens() -> BaseTokens {
    BaseTokens::default()
}

/// Returns the canonical seven-step spacing scale (`4 / 6 / 8 / 12 / 16 / 20 / 24` px).
#[inline]
pub(crate) fn spacing() -> SpacingScale {
    SpacingScale::default()
}

/// Returns the canonical corner radius ladder (`0 / 4 / 6 / 8 / 12 / 999` px).
#[inline]
pub(crate) fn radii() -> RadiusScale {
    RadiusScale::default()
}

/// Returns the canonical UI typography scale (`11 / 12 / 13 / 14 / 16 / 20 / 24` px).
#[inline]
pub(crate) fn font_scale() -> FontScale {
    FontScale::default()
}

/// Returns the canonical motion preset ladder (`micro / fast / normal / slow`).
#[allow(dead_code, reason = "Shared motion helper matching the BaseTokens ladder")]
#[inline]
pub(crate) fn motion() -> MotionScale {
    MotionScale::default()
}

/// Sub-step spacing/radius token (`2px`) used for compact bars, dividers, and tight tracks.
pub(crate) const STEP_2: Px = Px(2.0); // TOKEN-ALLOW: sub-4px layout step for pixel parity
/// Sub-step spacing/radius token (`3px`) used for segmented shells and mini swatches.
pub(crate) const STEP_3: Px = Px(3.0); // TOKEN-ALLOW: sub-4px layout step for pixel parity
/// Intermediate spacing/radius token (`5px`) between `s4` and `s6`.
pub(crate) const STEP_5: Px = Px(5.0); // TOKEN-ALLOW: intermediate step between s4 and s6
/// Intermediate spacing token (`7px`) between `s6` and `s8`.
pub(crate) const STEP_7: Px = Px(7.0); // TOKEN-ALLOW: intermediate step between s6 and s8
/// Intermediate spacing/radius token (`10px`) between `s8` and `s12`.
pub(crate) const STEP_10: Px = Px(10.0); // TOKEN-ALLOW: intermediate step between s8 and s12

/// Compact badge font size (`9.5px`) for pill counter overlays.
pub(crate) const FONT_BADGE: Px = Px(9.5); // TOKEN-ALLOW: sub-xs counter badge typography
/// Micro utility font size (`10px`) for icons, hairlines, and switch tracks.
pub(crate) const FONT_MICRO: Px = Px(10.0); // TOKEN-ALLOW: sub-xs utility typography
/// Sub-xs caption font size (`10.5px`) for Settings group labels and trust badges.
pub(crate) const FONT_SUB_XS: Px = Px(10.5); // TOKEN-ALLOW: sub-xs settings label typography
/// Status and secondary header font size (`11.5px`) between `xs` and `sm`.
pub(crate) const FONT_STATUS: Px = Px(11.5); // TOKEN-ALLOW: compact statusbar typography
/// Title and tab label font size (`12.5px`) between `sm` and `base`.
pub(crate) const FONT_TITLE: Px = Px(12.5); // TOKEN-ALLOW: compact chrome title typography

/// Minimum and maximum width bounds for the Settings modal header title.
pub(crate) const HEADER_TITLE_MIN_W: Px = Px(32.0); // TOKEN-ALLOW: settings header bound
pub(crate) const HEADER_TITLE_MAX_W: Px = Px(58.0); // TOKEN-ALLOW: settings header bound
/// Minimum and maximum width bounds for Settings workspace trust badges.
pub(crate) const TRUST_BADGE_MIN_W: Px = Px(60.0); // TOKEN-ALLOW: trust badge width bound
pub(crate) const TRUST_BADGE_MAX_W: Px = Px(124.0); // TOKEN-ALLOW: trust badge width bound
/// Minimum and maximum width bounds for the Settings navigation sidebar.
pub(crate) const SETTINGS_SIDEBAR_MIN_W: Px = Px(148.0); // TOKEN-ALLOW: sidebar width bound
pub(crate) const SETTINGS_SIDEBAR_MAX_W: Px = Px(200.0); // TOKEN-ALLOW: sidebar width bound
/// Minimum and maximum width bounds for floating popup menus.
pub(crate) const MENU_MIN_W: Px = Px(180.0); // TOKEN-ALLOW: popup menu width bound
pub(crate) const MENU_MAX_W: Px = Px(296.0); // TOKEN-ALLOW: popup menu width bound
/// Maximum height bound for modal confirmation dialogs.
pub(crate) const DIALOG_MAX_H: Px = Px(600.0); // TOKEN-ALLOW: modal dialog height bound
