// @author kongweiguang
#![deny(unsafe_code)]

//! Semantic style tokens for multi-layer editor highlights and Git gutter bars.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::types::Color;

use crate::workbench_app::chrome::ChromeStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

/// Pre-registered `StyleId` set driving layered editor highlights and Git gutter indicators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorHighlightStyles {
    pub(crate) find_all_bg: StyleId,
    pub(crate) find_active_bg: StyleId,
    pub(crate) bracket_match_bg: StyleId,
    pub(crate) selection_bg: StyleId,
    pub(crate) diagnostic_error: StyleId,
    pub(crate) diagnostic_warning: StyleId,
    pub(crate) git_added_bar: StyleId,
    pub(crate) git_modified_bar: StyleId,
    pub(crate) git_deleted_bar: StyleId,
}

impl EditorHighlightStyles {
    /// Registers dedicated highlight and Git gutter styles for one theme appearance.
    #[allow(
        dead_code,
        reason = "Called by chrome style registration once Integration Owner wires the shared table"
    )]
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let [ar, ag, ab, _] = colors.accent.to_rgba8_premul();
        let [sr, sg, sb, _] = colors.selection_bg.to_rgba8_premul();
        let find_all = rgba(0xe5, 0xbe, 0x6a, 62);
        let find_active = rgba(0xe5, 0x9b, 0x42, 118);
        let bracket_match = rgba(ar, ag, ab, 68);
        let selection = rgba(sr, sg, sb, 190);
        Ok(Self {
            find_all_bg: intern_bg(setup, find_all)?,
            find_active_bg: intern_bg(setup, find_active)?,
            bracket_match_bg: intern_bg(setup, bracket_match)?,
            selection_bg: intern_bg(setup, selection)?,
            diagnostic_error: intern_fg(setup, colors.err)?,
            diagnostic_warning: intern_fg(setup, colors.warn)?,
            git_added_bar: intern_gutter_bar(setup, colors.git_a)?,
            git_modified_bar: intern_gutter_bar(setup, colors.git_m)?,
            git_deleted_bar: intern_gutter_bar(setup, colors.git_d)?,
        })
    }

    /// Derives safe fallback styles from the currently registered `ChromeStyles`.
    ///
    /// Keeps selection, diagnostics, and Git bar styling operational before `chrome/layout.rs`
    /// registers dedicated translucent highlight entries.
    pub(crate) const fn fallback_from_chrome(styles: &ChromeStyles) -> Self {
        Self {
            find_all_bg: styles.shell.editor.selection_bg,
            find_active_bg: styles.shell.editor.tab_accent,
            bracket_match_bg: styles.shell.editor.selection_bg,
            selection_bg: styles.shell.editor.selection_bg,
            diagnostic_error: styles.text.error,
            diagnostic_warning: styles.text.warn,
            git_added_bar: styles.text.git_a,
            git_modified_bar: styles.text.git_m,
            git_deleted_bar: styles.text.git_d,
        }
    }
}

/// Registers a background-only highlight style so renderer resolves `background()`.
fn intern_bg(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_paint(PaintStyle::new().with_background(ColorVal::literal(background))),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a foreground-only decoration style so renderer resolves `foreground()`.
fn intern_fg(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_paint(PaintStyle::new().with_foreground(ColorVal::literal(foreground))),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a crisp 2px full-row-height Git gutter bar indicator style.
fn intern_gutter_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_width(Sizing::Fixed(Px(2.0)))
                        .with_height(Sizing::Fixed(Px(16.0))),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(color))
                        .with_foreground(ColorVal::literal(color)),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}
