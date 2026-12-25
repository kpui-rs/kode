// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar visibility bitmask and Kode v5 code font size quick-cycle preferences.

use kode_core::workbench::JsonValue;

/// Default editor code font size in logical pixels (`Kode v5` baseline).
pub(crate) const DEFAULT_CODE_FONT_SIZE_PX: u8 = 16;
/// Minimum editor code font size exposed by the statusbar picker.
pub(crate) const MIN_CODE_FONT_SIZE_PX: u8 = 12;
/// Maximum editor code font size exposed by the statusbar picker.
pub(crate) const MAX_CODE_FONT_SIZE_PX: u8 = 24;
/// Presets cycled by clicking the statusbar code font size pill.
pub(crate) const QUICK_CYCLE_FONT_SIZES: [u8; 5] = [14, 15, 16, 17, 18];

/// Identifies every configurable statusbar slot.
///
/// Intentionally excludes branch/worktree pills (owned exclusively by the topbar) and dock
/// collapse toggles (owned exclusively by the left/right 32px tool stripes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum StatusItemId {
    Diagnostics = 0,
    Breadcrumbs = 1,
    Notice = 2,
    Selection = 3,
    LspStatus = 4,
    CodeFontSize = 5,
    Language = 6,
    Encoding = 7,
    Eol = 8,
    Indent = 9,
    CursorPos = 10,
}

impl StatusItemId {
    /// Ordered list of every statusbar item for visibility menus and persistence.
    pub(crate) const ALL: [Self; 11] = [
        Self::Diagnostics,
        Self::Breadcrumbs,
        Self::Notice,
        Self::Selection,
        Self::LspStatus,
        Self::CodeFontSize,
        Self::Language,
        Self::Encoding,
        Self::Eol,
        Self::Indent,
        Self::CursorPos,
    ];

    /// Right-side items ordered from lowest retention priority (dropped first) to highest.
    pub(crate) const RIGHT_PRIORITY_ORDER: [Self; 9] = [
        Self::Notice,
        Self::Selection,
        Self::LspStatus,
        Self::CodeFontSize,
        Self::Language,
        Self::Encoding,
        Self::Eol,
        Self::Indent,
        Self::CursorPos,
    ];

    /// Returns the bit index inside `StatusbarVisibility`.
    #[inline]
    pub(crate) const fn bit(self) -> u16 {
        1_u16 << (self as u8)
    }

    /// Decodes a raw discriminant into a `StatusItemId`.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Diagnostics),
            1 => Some(Self::Breadcrumbs),
            2 => Some(Self::Notice),
            3 => Some(Self::Selection),
            4 => Some(Self::LspStatus),
            5 => Some(Self::CodeFontSize),
            6 => Some(Self::Language),
            7 => Some(Self::Encoding),
            8 => Some(Self::Eol),
            9 => Some(Self::Indent),
            10 => Some(Self::CursorPos),
            _ => None,
        }
    }

    /// Returns the concise UI label used inside the right-click visibility menu.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Diagnostics => "Diagnostics",
            Self::Breadcrumbs => "Breadcrumbs",
            Self::Notice => "Notice",
            Self::Selection => "Selection",
            Self::LspStatus => "LSP",
            Self::CodeFontSize => "Code Font Size",
            Self::Language => "Language",
            Self::Encoding => "Encoding",
            Self::Eol => "EOL",
            Self::Indent => "Indent",
            Self::CursorPos => "Ln/Col",
        }
    }

    /// Returns whether the user may hide this item via the statusbar context menu.
    ///
    /// Diagnostics and `CursorPos` remain pinned for baseline orientation down to 420px.
    pub(crate) const fn is_hideable(self) -> bool {
        !matches!(self, Self::Diagnostics | Self::CursorPos)
    }
}

/// Bitmask tracking user-hidden statusbar items, persisted under `workbench.statusBar.hidden`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusbarVisibility {
    hidden: u16,
}

impl StatusbarVisibility {
    /// Creates a visibility mask with every statusbar item shown.
    pub(crate) const fn all_visible() -> Self {
        Self { hidden: 0 }
    }

    /// Reconstructs a visibility mask from raw persisted bits, masking out pinned/unknown bits.
    pub(crate) const fn from_hidden_bits(bits: u16) -> Self {
        let mut allowed = 0_u16;
        let mut i = 0;
        while i < StatusItemId::ALL.len() {
            let item = StatusItemId::ALL[i];
            if item.is_hideable() {
                allowed |= item.bit();
            }
            i += 1;
        }
        Self {
            hidden: bits & allowed,
        }
    }

    /// Returns the raw hidden bitmask suitable for JSONC persistence.
    pub(crate) const fn hidden_bits(self) -> u16 {
        self.hidden
    }

    /// Returns whether `item` is currently enabled by the user.
    pub(crate) const fn is_visible(self, item: StatusItemId) -> bool {
        !item.is_hideable() || (self.hidden & item.bit()) == 0
    }

    /// Updates visibility for one hideable item.
    pub(crate) const fn set_visible(&mut self, item: StatusItemId, visible: bool) {
        if !item.is_hideable() {
            return;
        }
        if visible {
            self.hidden &= !item.bit();
        } else {
            self.hidden |= item.bit();
        }
    }

    /// Toggles visibility for one hideable item and returns the resulting visibility state.
    pub(crate) const fn toggle(&mut self, item: StatusItemId) -> bool {
        let next = !self.is_visible(item);
        self.set_visible(item, next);
        self.is_visible(item)
    }

    /// Restores every statusbar item to visible.
    pub(crate) const fn reset_defaults(&mut self) {
        self.hidden = 0;
    }
}

/// Returns the next code font size in the `16 -> 17 -> 18 -> 14 -> 15 -> 16` quick-cycle.
pub(crate) fn next_code_font_quick_cycle(current: u8) -> u8 {
    let Some(idx) = QUICK_CYCLE_FONT_SIZES.iter().position(|&sz| sz == current) else {
        return DEFAULT_CODE_FONT_SIZE_PX;
    };
    QUICK_CYCLE_FONT_SIZES[(idx + 1) % QUICK_CYCLE_FONT_SIZES.len()]
}

/// Maps an integer editor code font size (`12..=24` px) to its integer snapped line height.
///
/// Matches the exact Kode v5 presets (`14/22`, `15/23`, `16/25`, `17/26`, `18/28`) and scales
/// proportionally outside the quick-cycle range.
pub(crate) fn code_font_line_height_px(font_size_px: u8) -> u8 {
    match font_size_px {
        14 => 22,
        15 => 23,
        16 => 25,
        17 => 26,
        18 => 28,
        other => {
            let clamped = other.clamp(MIN_CODE_FONT_SIZE_PX, MAX_CODE_FONT_SIZE_PX);
            ((f32::from(clamped) * 25.0) / 16.0).round() as u8
        }
    }
}

/// Hydrates `StatusbarVisibility` from a parsed JSONC root object.
pub(crate) fn hydrate_statusbar_visibility(root: &JsonValue) -> StatusbarVisibility {
    let bits = root
        .get("workbench.statusBar.hidden")
        .and_then(JsonValue::as_u64)
        .unwrap_or(0) as u16;
    StatusbarVisibility::from_hidden_bits(bits)
}
