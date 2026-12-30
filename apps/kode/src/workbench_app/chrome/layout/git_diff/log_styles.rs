// @author kongweiguang

//! Registered layout and paint styles for the 1:1 Winc bottom Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, DisplayMode, Overflow, OverflowAxes, ScrollGutterPolicy, TextOverflow,
};
use kpui::types::{Color, Corners, StateMask, WhiteSpace};

use super::super::super::tokens::{self, FONT_STATUS};
use super::super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use super::pad_row;
use crate::workbench_app::emit::bottom::git_log::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Winc fixed widths and heights shared across the 3-segment header and rail.
const WINC_RAIL_W: f32 = 34.0;
const WINC_HEADER_H: f32 = 36.0;
const WINC_BRANCHES_W: f32 = 200.0;
const WINC_DETAILS_W: f32 = 340.0;
const WINC_RADIUS_ROW: f32 = 6.0;

/// Grouped style handles for the 3-pane Git Log panel.
pub(super) struct LogStyleGroup {
    pub(super) root: StyleId,
    pub(super) rail: StyleId,
    pub(super) refs_pane: StyleId,
    pub(super) center_pane: StyleId,
    pub(super) details_pane: StyleId,
    pub(super) details_scroll: StyleId,
    pub(super) filter_bar: StyleId,
    pub(super) filter_text: StyleId,
    pub(super) filter_placeholder: StyleId,
    pub(super) options_bar: StyleId,
    pub(super) row: StyleId,
    pub(super) row_selected: StyleId,
    pub(super) meta_box: StyleId,
    pub(super) details_subject: StyleId,
    pub(super) details_body: StyleId,
    pub(super) author_row: StyleId,
    pub(super) author_email: StyleId,
    pub(super) files_box: StyleId,
    pub(super) lane_colors: [StyleId; 6],
    pub(super) chip: StyleId,
    pub(super) chip_active: StyleId,
    pub(super) group_header: StyleId,
    pub(super) ref_pill_head: StyleId,
    pub(super) ref_pill_local: StyleId,
    pub(super) ref_pill_remote: StyleId,
    pub(super) ref_pill_tag: StyleId,
    pub(super) ref_pill_overflow: StyleId,
}

/// Registers every Winc-proportioned Git Log style token for the active Dark or Light palette.
#[allow(
    clippy::too_many_lines,
    reason = "Single flat table registering all Git Log style handles"
)]
pub(super) fn register_log_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<LogStyleGroup, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let lane_colors = register_lane_colors(setup, colors)?;
    let rail = pad_col(fixed(WINC_RAIL_W), grow_min_zero(), 6.0, 0.0, 4.0, true);
    let refs = pad_col(fixed(WINC_BRANCHES_W), grow_min_zero(), 0.0, 0.0, 0.0, false);
    let center = column(
        grow_min_zero(),
        grow_min_zero(),
        no_padding(),
        AlignItems::Stretch,
    )
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    let details = column(
        fixed(WINC_DETAILS_W),
        grow_min_zero(),
        no_padding(),
        AlignItems::Stretch,
    )
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    let details_scroll = column(
        grow(),
        grow_min_zero(),
        no_padding(),
        AlignItems::Stretch,
    )
    .with_display(DisplayMode::Scroll)
    .with_scroll_gutter(ScrollGutterPolicy::Overlay)
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    let filter = pad_row(grow_min_zero(), WINC_HEADER_H, 8.0, 10.0, 6.0)
        .with_overflow(OverflowAxes::all(Overflow::Clip));
    let filter_text = register_single_line_text(setup, colors.text_body, fs.base())?;
    let filter_placeholder = register_single_line_text(setup, colors.text_dim, fs.sm())?;
    let options = pad_col(grow(), Sizing::FitContent, 8.0, 10.0, 4.0, false);
    let meta = pad_col(
        grow_min_zero(),
        Sizing::FitContent,
        6.0,
        10.0,
        4.0,
        false,
    );
    let details_subject = register_wrapped_text(setup, colors.text_body, Px(12.5))?;
    let details_body = register_wrapped_text(setup, colors.text_muted, Px(11.5))?;
    let author_row = container(
        setup,
        row(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(Px(6.0))
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        Color::TRANSPARENT,
        colors.text_body,
        Px(11.5),
    )?;
    let author_email = register_single_line_text(setup, colors.text_muted, Px(11.5))?;
    let files = pad_col(grow(), Sizing::FitContent, 0.0, 10.0, 1.0, false);
    let root_l = row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let is_dark = u16::from(r) + u16::from(g) + u16::from(b) < 384;
    let (pill_bg, pill_border) = if is_dark {
        (
            Color::from_rgba8_unpremultiplied(0x2B, 0x2D, 0x30, 0xFF),
            Color::from_rgba8_unpremultiplied(0x4E, 0x51, 0x57, 0xFF),
        )
    } else {
        (colors.card_elevated, colors.divider)
    };
    let (pill_head_bg, pill_head_border) = if is_dark {
        (
            Color::from_rgba8_unpremultiplied(0x33, 0x35, 0x38, 0xFF),
            Color::from_rgba8_unpremultiplied(0x5E, 0x62, 0x69, 0xFF),
        )
    } else {
        (colors.card_elevated, colors.divider)
    };
    Ok(LogStyleGroup {
        root: container(setup, root_l, colors.card, colors.text_body, fs.sm())?,
        rail: container(setup, rail, colors.card, colors.text_muted, fs.sm())?,
        refs_pane: container(setup, refs, colors.card, colors.text_body, fs.sm())?,
        center_pane: container(setup, center, colors.card, colors.text_body, fs.sm())?,
        details_pane: container(setup, details, colors.card, colors.text_body, fs.sm())?,
        details_scroll: container(setup, details_scroll, colors.card, colors.text_body, fs.sm())?,
        filter_bar: container(setup, filter, colors.card, colors.text_muted, FONT_STATUS)?,
        filter_text,
        filter_placeholder,
        options_bar: card(
            setup,
            options,
            colors.card_elevated,
            colors.text_body,
            FONT_STATUS,
            colors.divider,
            rad.md(),
        )?,
        row: interactive_log_row(setup, colors, false)?,
        row_selected: interactive_log_row(setup, colors, true)?,
        meta_box: container(setup, meta, colors.card, colors.text_body, FONT_STATUS)?,
        details_subject,
        details_body,
        author_row,
        author_email,
        files_box: container(setup, files, colors.card, colors.text_body, FONT_STATUS)?,
        lane_colors,
        chip: chip_style(setup, colors, false)?,
        chip_active: chip_style(setup, colors, true)?,
        group_header: group_header_style(setup, colors)?,
        ref_pill_head: super::extra_styles::ref_pill_style(
            setup,
            pill_head_bg,
            pill_head_border,
            colors.text_body,
        )?,
        ref_pill_local: super::extra_styles::ref_pill_style(
            setup,
            pill_bg,
            pill_border,
            colors.text_body,
        )?,
        ref_pill_remote: super::extra_styles::ref_pill_style(
            setup,
            pill_bg,
            pill_border,
            colors.text_muted,
        )?,
        ref_pill_tag: super::extra_styles::ref_pill_style(
            setup,
            pill_bg,
            pill_border,
            colors.text_body,
        )?,
        ref_pill_overflow: super::extra_styles::ref_pill_style(
            setup,
            pill_bg,
            pill_border,
            colors.text_muted,
        )?,
    })
}

fn register_lane_colors(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[StyleId; 6], RegisterError> {
    Ok([
        super::extra_styles::lane_dot_style(setup, colors.accent)?,
        super::extra_styles::lane_dot_style(setup, colors.git_a)?,
        super::extra_styles::lane_dot_style(setup, colors.warn)?,
        super::extra_styles::lane_dot_style(setup, colors.git_d)?,
        super::extra_styles::lane_dot_style(setup, colors.syn_num)?,
        super::extra_styles::lane_dot_style(setup, colors.syn_type)?,
    ])
}

/// Registers a single-line ellipsized text style that stays clipped inside narrow input boxes.
fn register_single_line_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(grow_min_zero())
                    .with_height(Sizing::FitContent)
                    .with_overflow(OverflowAxes::all(Overflow::Clip))
                    .with_text_overflow(TextOverflow::Ellipsis),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(font_size)
                    .with_white_space(WhiteSpace::NoWrap),
            ),
    )
}

/// Registers a wrapping text style constrained to its parent width so details never clip.
fn register_wrapped_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(grow_min_zero())
                    .with_height(Sizing::FitContent),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(font_size)
                    .with_white_space(WhiteSpace::Normal),
            ),
    )
}

fn pad_col(width: Sizing, height: Sizing, v: f32, h: f32, gap: f32, center: bool) -> LayoutStyle {
    let align = if center {
        AlignItems::Center
    } else {
        AlignItems::Stretch
    };
    column(width, height, Edges::new(Px(v), Px(h), Px(v), Px(h)), align).with_gap(Px(gap))
}

/// Registers one Winc commit row with `r=6` rounded selection pill and crisp body contrast.
fn interactive_log_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let selected_bg = if u16::from(r) + u16::from(g) + u16::from(b) < 384 {
        Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF)
    } else {
        colors.active_row
    };
    let base_bg = if selected {
        selected_bg
    } else {
        Color::TRANSPARENT
    };
    let hover_bg = if selected {
        selected_bg
    } else {
        colors.hover_row
    };
    let active_bg = colors.active_row;
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 6.0, 8.0, 6.0)
                    .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(Px(WINC_RADIUS_ROW)))
                    .with_font_size(tokens::font_scale().sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new().with_background(ColorVal::literal(hover_bg)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new().with_background(ColorVal::literal(active_bg)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Registers Winc borderless filter pills (`accent.alpha(0.14)` fill when active, `r=6`).
fn chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg) = if active {
        (kpui::kit::with_alpha(colors.accent, 0.14), colors.accent)
    } else {
        (Color::TRANSPARENT, colors.text_muted)
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(24.0),
                    Edges::new(Px(0.0), Px(8.0), Px(0.0), Px(8.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(4.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_corner_radii(Corners::all(Px(WINC_RADIUS_ROW)))
                    .with_font_size(tokens::font_scale().xs()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(if active {
                                kpui::kit::with_alpha(colors.accent, 0.20)
                            } else {
                                colors.hover_row
                            }))
                            .with_foreground(ColorVal::literal(if active {
                                colors.accent
                            } else {
                                colors.text_body
                            })),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Registers the compact branch-group header matching Winc's chevron + dim label + count pill.
fn group_header_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 6.0, 6.0, 5.0))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_dim))
                    .with_corner_radii(Corners::all(Px(WINC_RADIUS_ROW)))
                    .with_font_size(tokens::font_scale().xs()),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_background(ColorVal::literal(colors.hover_row)),
            ))
            .with_cursor(CursorIcon::Pointer),
    )
}
