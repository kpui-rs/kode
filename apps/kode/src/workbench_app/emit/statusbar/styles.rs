// @author kongweiguang
#![deny(unsafe_code)]

//! Pre-registered Kode v5 `24px` statusbar, `20px` `tnum` pill, and `22px` breadcrumb styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, FontFeatures, StateMask};

use super::types::{
    BREADCRUMB_GAP_PX, CURSOR_RESERVED_PILL_W_PX, CURSOR_SELECTED_PILL_W_PX, STATUS_HEIGHT_PX,
    STATUS_PAD_X_PX, STATUS_PILL_GAP_PX, STATUS_PILL_HEIGHT_PX, STATUS_PILL_PAD_X_PX,
    STATUS_PILL_RADIUS_PX,
};
use crate::workbench_app::chrome::{fixed, grow_min_zero, intern};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Meta font size used by Kode v5 statusbar pills and breadcrumbs.
use crate::workbench_app::chrome::tokens::META_FONT as META_FONT_PX;

/// Style bundle registered once per appearance for the compact 26px statusbar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StatusbarStyles {
    pub(crate) bar: StyleId,
    pub(crate) left_group: StyleId,
    pub(crate) right_group: StyleId,
    pub(crate) breadcrumb_row: StyleId,
    pub(crate) breadcrumb_seg: StyleId,
    pub(crate) breadcrumb_sep: StyleId,
    pub(crate) diag_pill: StyleId,
    pub(crate) cursor_pill: StyleId,
    pub(crate) cursor_pill_selected: StyleId,
    pub(crate) indent_pill: StyleId,
    pub(crate) eol_pill: StyleId,
    pub(crate) encoding_pill: StyleId,
    pub(crate) language_pill: StyleId,
    pub(crate) font_size_pill: StyleId,
    pub(crate) lsp_pill: StyleId,
    pub(crate) notice_pill: StyleId,
    pub(crate) text_tnum: StyleId,
    pub(crate) text_tnum_dim: StyleId,
    pub(crate) text_tnum_error: StyleId,
    pub(crate) text_tnum_warn: StyleId,
    pub(crate) text_tnum_accent: StyleId,
    pub(crate) text_muted: StyleId,
    pub(crate) text_dim: StyleId,
    pub(crate) picker_card: StyleId,
    pub(crate) picker_row: StyleId,
    pub(crate) vim_pill_normal: StyleId,
    pub(crate) vim_pill_insert: StyleId,
    pub(crate) vim_pill_visual: StyleId,
    pub(crate) vim_pill_command: StyleId,
    pub(crate) vim_text_insert: StyleId,
    pub(crate) vim_text_command: StyleId,
    pub(crate) vim_ex_bar: StyleId,
}

impl StatusbarStyles {
    /// Registers every Kode v5 statusbar style with OpenType `tnum` enabled on numeric pills.
    #[allow(
        clippy::too_many_lines,
        reason = "Flat statusbar style table; one block keeps pill tokens auditable"
    )]
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let bar = intern_bar(setup, colors)?;
        let left_group = intern_row_group(setup, grow_min_zero(), 2.0)?;
        let right_group = intern_row_group(setup, Sizing::FitContent, STATUS_PILL_GAP_PX)?;
        let breadcrumb_row = intern_row_group(setup, grow_min_zero(), 0.0)?;
        let breadcrumb_seg = intern_pill(
            setup,
            colors,
            Sizing::FitContent,
            4.0,
            JustifyContent::Start,
        )?;
        let breadcrumb_sep = intern_breadcrumb_sep(setup, colors)?;
        let fit = |s: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, j| {
            intern_pill(s, colors, Sizing::FitContent, STATUS_PILL_PAD_X_PX, j)
        };
        let vim_bg = |c| kpui::kit::with_alpha(c, 0x26 as f32 / 255.0);
        Ok(Self {
            bar,
            left_group,
            right_group,
            breadcrumb_row,
            breadcrumb_seg,
            breadcrumb_sep,
            diag_pill: fit(setup, JustifyContent::Start)?,
            cursor_pill: intern_pill(
                setup,
                colors,
                Sizing::Fixed(Px(CURSOR_RESERVED_PILL_W_PX)),
                STATUS_PILL_PAD_X_PX,
                JustifyContent::End,
            )?,
            cursor_pill_selected: intern_pill(
                setup,
                colors,
                Sizing::Fixed(Px(CURSOR_SELECTED_PILL_W_PX)),
                STATUS_PILL_PAD_X_PX,
                JustifyContent::End,
            )?,
            indent_pill: fit(setup, JustifyContent::Center)?,
            eol_pill: fit(setup, JustifyContent::Center)?,
            encoding_pill: fit(setup, JustifyContent::Center)?,
            language_pill: fit(setup, JustifyContent::Center)?,
            font_size_pill: fit(setup, JustifyContent::Center)?,
            lsp_pill: fit(setup, JustifyContent::Center)?,
            notice_pill: fit(setup, JustifyContent::Start)?,
            text_tnum: intern_text(setup, colors.text_muted, true)?,
            text_tnum_dim: intern_text(setup, colors.text_dim, true)?,
            text_tnum_error: intern_text(setup, colors.err, true)?,
            text_tnum_warn: intern_text(setup, colors.warn, true)?,
            text_tnum_accent: intern_text(setup, colors.accent, true)?,
            text_muted: intern_text(setup, colors.text_muted, false)?,
            text_dim: intern_text(setup, colors.text_dim, false)?,
            picker_card: intern_picker_card(setup, colors)?,
            picker_row: intern_pill(
                setup,
                colors,
                Sizing::Percent(1.0),
                8.0,
                JustifyContent::Start,
            )?,
            vim_pill_normal: intern_vim_pill(
                setup,
                colors.accent,
                vim_bg(colors.accent),
                colors.accent,
            )?,
            vim_pill_insert: intern_vim_pill(
                setup,
                colors.git_a,
                vim_bg(colors.git_a),
                colors.git_a,
            )?,
            vim_pill_visual: intern_vim_pill(setup, colors.warn, vim_bg(colors.warn), colors.warn)?,
            vim_pill_command: intern_vim_pill(
                setup,
                colors.popup_border,
                colors.card_elevated,
                colors.text_body,
            )?,
            vim_text_insert: intern_text(setup, colors.git_a, true)?,
            vim_text_command: intern_text(setup, colors.text_body, true)?,
            vim_ex_bar: intern_vim_ex_bar(setup, colors)?,
        })
    }
}

/// Registers the outer `24px` statusbar container with `FontFeatures::TNUM`.
fn intern_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::Percent(1.0))
                    .with_height(fixed(STATUS_HEIGHT_PX))
                    .with_padding(Edges::new(
                        Px(0.0),
                        Px(STATUS_PAD_X_PX),
                        Px(0.0),
                        Px(STATUS_PAD_X_PX),
                    ))
                    .with_align_items(AlignItems::Center)
                    .with_justify_content(JustifyContent::SpaceBetween),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.dock))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(1.0), Px(0.0), Px(0.0), Px(0.0)))
                    .with_font_size(Px(META_FONT_PX))
                    .with_font_features(FontFeatures::TNUM),
            ),
    )
}

use crate::workbench_app::chrome::tokens::{FONT_MICRO, MICRO_GAP, TIGHT_GAP};

/// Registers the centered `22px` breadcrumb chevron separator slot.
fn intern_breadcrumb_sep(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(fixed(BREADCRUMB_GAP_PX))
                    .with_height(fixed(STATUS_PILL_HEIGHT_PX))
                    .with_align_items(AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_dim))
                    .with_font_size(FONT_MICRO),
            ),
    )
}

/// Registers one unpadded flex row container used for statusbar groupings.
fn intern_row_group(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: Sizing,
    gap: f32,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(
            LayoutStyle::new()
                .with_width(width)
                .with_height(fixed(STATUS_PILL_HEIGHT_PX))
                .with_gap(Px(gap))
                .with_align_items(AlignItems::Center),
        ),
    )
}

/// Registers one hoverable `20px` `RADIUS_ROW = 6.0` pill with intrinsic content width.
fn intern_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    width: Sizing,
    pad_x: f32,
    justify: JustifyContent,
) -> Result<StyleId, RegisterError> {
    let layout = LayoutStyle::new()
        .with_width(width)
        .with_height(fixed(STATUS_PILL_HEIGHT_PX))
        .with_padding(Edges::new(Px(0.0), Px(pad_x), Px(0.0), Px(pad_x)))
        .with_gap(MICRO_GAP)
        .with_align_items(AlignItems::Center)
        .with_justify_content(justify);
    let variants = VariantSet::new()
        .with_rule(
            StateMask::HOVER,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.hover_row))
                .with_foreground(ColorVal::literal(colors.text_body)),
        )
        .with_rule(
            StateMask::ACTIVE,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.active_row))
                .with_foreground(ColorVal::literal(colors.text_body)),
        );
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_cursor(CursorIcon::Pointer)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(Px(STATUS_PILL_RADIUS_PX)))
                    .with_font_size(Px(META_FONT_PX))
                    .with_font_features(FontFeatures::TNUM),
            )
            .with_variants(variants),
    )
}

/// Registers one foreground text style, optionally enabling OpenType `tnum`.
fn intern_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
    tabular_nums: bool,
) -> Result<StyleId, RegisterError> {
    let features = if tabular_nums {
        FontFeatures::TNUM
    } else {
        FontFeatures::NONE
    };
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(color))
                .with_font_size(Px(META_FONT_PX))
                .with_font_features(features),
        ),
    )
}

/// Registers the floating `RADIUS_POPUP = 8.0` statusbar picker card container.
fn intern_picker_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = kpui::style::tokens::SpacingScale::default();
    let rad = kpui::style::tokens::RadiusScale::default();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_display(kpui::prelude::DisplayMode::FlexCol)
                    .with_width(fixed(200.0))
                    .with_padding(Edges::all(sp.s6()))
                    .with_gap(TIGHT_GAP),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card_elevated))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.lg()))
                    .with_font_size(Px(META_FONT_PX))
                    .with_font_features(FontFeatures::TNUM),
            ),
    )
}

/// Registers an `18px` tall, `RADIUS_ROW = 6.0` Vim mode pill matching `kode/15` §4.1.
fn intern_vim_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    border: Color,
    bg: Color,
    fg: Color,
) -> Result<StyleId, RegisterError> {
    let sp = kpui::style::tokens::SpacingScale::default();
    let fs = kpui::style::tokens::FontScale::default();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::FitContent)
                    .with_height(fixed(18.0))
                    .with_padding(Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()))
                    .with_align_items(AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(STATUS_PILL_RADIUS_PX)))
                    .with_font_size(fs.xs())
                    .with_font_features(FontFeatures::TNUM),
            ),
    )
}

/// Registers the compact inline Ex command input slot placed immediately beside the Vim pill.
fn intern_vim_ex_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = kpui::style::tokens::SpacingScale::default();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::FitContent)
                    .with_height(fixed(18.0))
                    .with_padding(Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()))
                    .with_align_items(AlignItems::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card_elevated))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(STATUS_PILL_RADIUS_PX)))
                    .with_font_size(Px(META_FONT_PX))
                    .with_font_features(FontFeatures::TNUM),
            ),
    )
}
