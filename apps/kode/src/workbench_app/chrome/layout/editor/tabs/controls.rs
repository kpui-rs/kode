// @author kongweiguang
#![deny(unsafe_code)]

//! Tab bar nav buttons, 3-icon segmented preview toggle, inline rename, and MRU overlay styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::super::{column, container, fixed, grow, intern, no_padding, row};
use super::with_alpha_factor;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Bundled trailing control, rename input, and MRU overlay styles.
pub(super) struct ControlMruStyles {
    pub(super) tab_nav_btn: StyleId,
    pub(super) tab_nav_btn_disabled: StyleId,
    pub(super) tab_actions: StyleId,
    pub(super) seg_track: StyleId,
    pub(super) seg_btn: StyleId,
    pub(super) seg_btn_active: StyleId,
    pub(super) seg_btn_disabled: StyleId,
    pub(super) rename_input: StyleId,
    pub(super) mru_card: StyleId,
    pub(super) mru_row: StyleId,
    pub(super) mru_row_selected: StyleId,
}

/// Registers nav buttons, segmented preview toggle, inline rename input, and MRU switcher styles.
#[allow(
    clippy::too_many_lines,
    reason = "Flat style registration entries for tab bar trailing controls and MRU overlay"
)]
pub(super) fn register_controls_and_mru(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ControlMruStyles, RegisterError> {
    let nav_dim = with_alpha_factor(colors.text_muted, 0.35);
    let mru_sel = with_alpha_factor(colors.accent_fill, 0.24);
    let tab_nav_btn = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(24.0), fixed(24.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(Px(6.0))),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.hover_row))
                        .with_foreground(ColorVal::literal(colors.text_body)),
                ),
            )
            .with_cursor(CursorIcon::Pointer),
    )?;
    let tab_nav_btn_disabled = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(24.0), fixed(24.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(PaintStyle::new().with_foreground(ColorVal::literal(nav_dim))),
    )?;
    let tab_actions = container(
        setup,
        row(
            Sizing::FitContent,
            grow(),
            Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(4.0)),
            AlignItems::Center,
        )
        .with_gap(Px(2.0)),
        Color::TRANSPARENT,
        colors.text_muted,
        Px(12.0),
    )?;
    let seg_track = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(24.0),
                    Edges::all(Px(2.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(1.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(6.0))),
            ),
    )?;
    let seg_btn = seg_button(setup, Color::TRANSPARENT, colors.text_muted, true)?;
    let seg_btn_active = seg_button(
        setup,
        colors.accent_fill,
        Color::from_rgba8_unpremultiplied(255, 255, 255, 255),
        true,
    )?;
    let seg_btn_disabled = seg_button(setup, Color::TRANSPARENT, nav_dim, false)?;
    let rename_input = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(128.0),
                fixed(22.0),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(Px(12.5)),
            ),
    )?;
    let mru_card = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    fixed(420.0),
                    Sizing::FitContent,
                    Edges::all(Px(8.0)),
                    AlignItems::Stretch,
                )
                .with_gap(Px(2.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.popup))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(8.0)))
                    .with_font_size(Px(13.0)),
            ),
    )?;
    let mru_row = mru_item(setup, Color::TRANSPARENT, colors.text_body)?;
    let mru_row_selected = mru_item(setup, mru_sel, colors.text_body)?;
    Ok(ControlMruStyles {
        tab_nav_btn,
        tab_nav_btn_disabled,
        tab_actions,
        seg_track,
        seg_btn,
        seg_btn_active,
        seg_btn_disabled,
        rename_input,
        mru_card,
        mru_row,
        mru_row_selected,
    })
}

fn seg_button(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
    fg: Color,
    clickable: bool,
) -> Result<StyleId, RegisterError> {
    let mut entry = StyleEntry::new()
        .with_layout(
            row(fixed(24.0), fixed(20.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
        )
        .with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(bg))
                .with_foreground(ColorVal::literal(fg))
                .with_corner_radii(Corners::all(Px(4.0))),
        );
    if clickable {
        entry = entry.with_cursor(CursorIcon::Pointer);
    }
    intern(setup, entry)
}

fn mru_item(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
    fg: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(32.0),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(8.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_corner_radii(Corners::all(Px(6.0)))
                    .with_font_size(Px(13.0)),
            ),
    )
}
