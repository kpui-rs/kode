// @author kongweiguang
#![deny(unsafe_code)]

//! Hover card, completion popup, and language service status pill.

pub(crate) mod extra;

use crate::icons::KodeIcon;
use kode_core::i18n::ArgValue;
use kode_lsp::{CompletionPopupState, HoverBlock, LspPillKind, LspStatusPill};
use kpui::kernel::RegisterError;
use kpui::kit::Anchored;
use kpui::prelude::{AppSetup, BoundAction, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Point, Px, Rect, Route, Size, Sizing, SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::common::{RenderContext, command_action, key};
use super::context_menu::solve_anchor_point;
use crate::workbench_app::chrome::{column, grow, row, tokens};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered style bundle for LSP hover, completion, and status pill.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LspPopupStyles {
    pub(crate) card: StyleId,
    pub(crate) code_block: StyleId,
    pub(crate) diag_error_banner: StyleId,
    pub(crate) diag_warn_banner: StyleId,
    pub(crate) completion_list: StyleId,
    pub(crate) completion_row: StyleId,
    pub(crate) completion_row_selected: StyleId,
    pub(crate) row_ink: StyleId,
    pub(crate) path_box: StyleId,
    pub(crate) status_pill: StyleId,
    pub(crate) status_pill_error: StyleId,
    pub(crate) status_pill_warn: StyleId,
    pub(crate) status_pill_ready: StyleId,
    pub(crate) status_pill_ink: StyleId,
}

impl LspPopupStyles {
    /// Registers interactive LSP overlay and status pill styles using Wave 8.5 primitives.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let (fs, sp) = (tokens::font_scale(), tokens::spacing());
        let row_ink = intern_inherit_ink(setup, fs.sm())?;
        let status_pill_ink = intern_inherit_ink(setup, tokens::FONT_STATUS)?;
        Ok(Self {
            card: intern_card(setup, colors, 420.0, 260.0)?,
            code_block: intern_box(setup, colors.dock, colors.popup_border, sp.s8(), sp.s6())?,
            diag_error_banner: intern_box(
                setup,
                kpui::kit::with_alpha(colors.err, 36.0 / 255.0),
                colors.err,
                sp.s8(),
                tokens::CONTROL_GAP,
            )?,
            diag_warn_banner: intern_box(
                setup,
                kpui::kit::with_alpha(colors.warn, 36.0 / 255.0),
                colors.warn,
                sp.s8(),
                tokens::CONTROL_GAP,
            )?,
            completion_list: intern_card(setup, colors, 340.0, 240.0)?,
            completion_row: intern_completion_row(setup, colors, false)?,
            completion_row_selected: intern_completion_row(setup, colors, true)?,
            row_ink,
            path_box: intern_path_box(
                setup,
                colors,
                kpui::kit::with_alpha(colors.accent, 28.0 / 255.0),
            )?,
            status_pill: intern_pill(setup, colors.text_muted, colors.hover_row)?,
            status_pill_error: intern_pill(
                setup,
                colors.err,
                kpui::kit::with_alpha(colors.err, 34.0 / 255.0),
            )?,
            status_pill_warn: intern_pill(
                setup,
                colors.warn,
                kpui::kit::with_alpha(colors.warn, 34.0 / 255.0),
            )?,
            status_pill_ready: intern_pill(
                setup,
                colors.accent,
                kpui::kit::with_alpha(colors.accent, 28.0 / 255.0),
            )?,
            status_pill_ink,
        })
    }
}

/// Computes the edge-clamped hover card bounds used by emission and pointer retention.
#[must_use]
pub(crate) fn hover_card_rect(anchor: Point<Px>, viewport: Size<Px>, scale: f64) -> Rect<Px> {
    let origin = solve_anchor_point(
        Rect {
            origin: anchor,
            size: Size::new(Px(1.0), tokens::LSP_CARD_TRIGGER_H),
        },
        Size::new(tokens::LSP_HOVER_MAX_W, tokens::LSP_HOVER_MAX_H),
        viewport,
        scale,
    );
    Rect {
        origin,
        size: Size::new(tokens::LSP_HOVER_MAX_W, tokens::LSP_HOVER_MAX_H),
    }
}

/// Emits an edge-clamped hover card containing diagnostic banners, code blocks, and prose.
pub(crate) fn emit_hover_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    blocks: &[HoverBlock],
    anchor: Point<Px>,
    dismiss: BoundAction,
) {
    if blocks.is_empty() {
        return;
    }
    let clamped = solve_anchor_point(
        Rect {
            origin: anchor,
            size: Size::new(Px(1.0), tokens::LSP_CARD_TRIGGER_H),
        },
        Size::new(tokens::LSP_HOVER_MAX_W, tokens::LSP_HOVER_MAX_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let passive = context
        .lsp_bridge
        .is_some_and(|bridge| bridge.hover_card_is_passive());
    if !passive {
        let scrim = key("kode/lsp/hover/scrim");
        writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
        writer.on_click(dismiss);
    }
    let card = key("kode/lsp/hover/card");
    writer.begin_container(card, styles.card);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);
    let scroll = context
        .lsp_bridge
        .map_or(0, |bridge| bridge.hover_scroll_offset());
    for (idx, block) in blocks.iter().skip(scroll).enumerate() {
        let row = card.child(1 + idx as u64);
        match block {
            HoverBlock::DiagnosticBanner {
                is_error,
                code,
                message,
            } => {
                let banner_style = if *is_error {
                    styles.diag_error_banner
                } else {
                    styles.diag_warn_banner
                };
                let text_style = if *is_error {
                    context.styles.text.error
                } else {
                    context.styles.text.warn
                };
                let label = match code {
                    Some(code) => format!("[{code}] {message}"),
                    None => message.clone(),
                };
                writer.container(row, banner_style, |writer| {
                    writer.text_styled(row.child(1), text_style, &label);
                });
            }
            HoverBlock::CodeBlock { code, .. } => {
                writer.container(row, styles.code_block, |writer| {
                    writer.text_styled(row.child(1), context.styles.text.body, code);
                });
            }
            HoverBlock::TextLine(text) => {
                writer.text_styled(row, context.styles.text.muted, text);
            }
            _ => {}
        }
    }
    writer.end();
    if !passive {
        writer.end();
    }
}

/// Emits the edge-clamped `Ctrl+Space` completion popup list with active row selection.
pub(crate) fn emit_completion_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    popup: &CompletionPopupState,
    anchor: Point<Px>,
    accept_route: Route<u64>,
    dismiss: BoundAction,
) {
    if !popup.is_open() {
        return;
    }
    let clamped = solve_anchor_point(
        Rect {
            origin: anchor,
            size: Size::new(Px(1.0), tokens::LSP_CARD_TRIGGER_H),
        },
        Size::new(tokens::LSP_COMPLETION_MAX_W, tokens::LSP_COMPLETION_MAX_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let scrim = key("kode/lsp/completion/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(dismiss);
    let list = key("kode/lsp/completion/list");
    let visible = popup.visible_items();
    let selected = popup.selected_index();
    writer.begin_container(list, styles.completion_list);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);
    for (idx, item) in visible.iter().take(7).enumerate() {
        let row = list.child(1 + idx as u64);
        let row_style = if idx == selected {
            styles.completion_row_selected
        } else {
            styles.completion_row
        };
        writer.begin_container(row, row_style);
        writer.on_click(accept_route.bind(idx as u64));
        writer.text_styled(row.child(1), styles.row_ink, &item.label);
        if let Some(detail) = item.detail.as_deref() {
            writer.text_styled(row.child(2), context.styles.text.dim, detail);
        }
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Emits the clickable statusbar LSP status pill with Wave 8.5 hover transition and pointer cursor.
pub(crate) fn emit_lsp_status_pill(
    writer: &mut SlotWriter,
    styles: &LspPopupStyles,
    pill: &LspStatusPill,
    on_click: BoundAction,
) {
    let (pill_style, icon) = match pill.kind {
        LspPillKind::Fault => (styles.status_pill_error, KodeIcon::ErrorCircle),
        LspPillKind::Issues => {
            if pill.error_count > 0 {
                (styles.status_pill_error, KodeIcon::ErrorCircle)
            } else {
                (styles.status_pill_warn, KodeIcon::WarningTriangle)
            }
        }
        LspPillKind::Ready => (styles.status_pill_ready, KodeIcon::Code),
        LspPillKind::Idle | LspPillKind::Indexing => (styles.status_pill, KodeIcon::Info),
        _ => (styles.status_pill, KodeIcon::Info),
    };
    let label = if pill.kind == LspPillKind::Issues {
        tr_args(
            pill.label_key,
            &[
                ("errors", ArgValue::Int(pill.error_count as i64)),
                ("warnings", ArgValue::Int(pill.warning_count as i64)),
            ],
        )
    } else {
        tr(pill.label_key)
    };
    let node = key("kode/statusbar/lsp-pill");
    writer.begin_container(node, pill_style);
    writer.a11y(kpui::prelude::SemanticRole::Button, &label);
    writer.on_click(on_click);
    writer.icon_source(node.child(1), icon.source(), styles.status_pill_ink);
    writer.text_styled(node.child(2), styles.status_pill_ink, &label);
    writer.end();
}

/// Registers an elevated floating card container style for LSP popups.
fn intern_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    max_width: f32,
    max_height: f32,
) -> Result<StyleId, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    column(
                        Sizing::MinMax {
                            min: tokens::MENU_MIN_W,
                            max: Px(max_width),
                        },
                        Sizing::MinMax {
                            min: Px(0.0),
                            max: Px(max_height),
                        },
                        Edges::all(tokens::spacing().s8()),
                        AlignItems::Stretch,
                    )
                    .with_gap(tokens::CONTROL_GAP)
                    .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.popup))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.popup_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.lg()))
                        .with_font_size(fs.sm()),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a framed inset box for code signatures and diagnostic banners.
fn intern_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
    border: Color,
    pad_x: Px,
    pad_y: Px,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(column(
                    grow(),
                    Sizing::FitContent,
                    Edges::new(pad_y, pad_x, pad_y, pad_x),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_border_color(ColorVal::literal(border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(tokens::CONTROL_GAP)),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a selectable path display box using `CursorIcon::Text` for easy inspection.
fn intern_path_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    bg: Color,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        Sizing::FitContent,
                        Edges::new(sp.s6(), sp.s8(), sp.s6(), sp.s8()),
                        AlignItems::Center,
                    )
                    .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.popup_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md())),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers one completion list row with Wave 8.5 hover transition and pointer cursor.
fn intern_completion_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let base_bg = if selected {
        colors.accent_soft
    } else {
        Color::TRANSPARENT
    };
    let base_fg = if selected {
        colors.selection_fg
    } else {
        colors.text_body
    };
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new()
            .with_background(ColorVal::literal(colors.hover_row))
            .with_foreground(ColorVal::literal(colors.selection_fg)),
    );
    let (sp, rad, fs) = (tokens::spacing(), tokens::radii(), tokens::font_scale());
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        Sizing::Fixed(sp.s24()),
                        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s8())
                    .with_justify_content(JustifyContent::SpaceBetween)
                    .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(base_bg))
                        .with_foreground(ColorVal::literal(base_fg))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(fs.sm()),
                )
                .with_variants(variants)
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a clickable statusbar pill with `TransitionSpec::fast()` and `CursorIcon::Pointer`.
fn intern_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    hover_bg: Color,
) -> Result<StyleId, RegisterError> {
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new().with_background(ColorVal::literal(hover_bg)),
    );
    let rad = tokens::radii();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    row(
                        Sizing::FitContent,
                        Sizing::Fixed(Px(tokens::STATUS_PILL_HEIGHT_PX)),
                        Edges::new(
                            Px(0.0),
                            Px(tokens::STATUS_PILL_PAD_X_PX),
                            Px(0.0),
                            Px(tokens::STATUS_PILL_PAD_X_PX),
                        ),
                        AlignItems::Center,
                    )
                    .with_gap(Px(tokens::STATUS_PILL_GAP_PX)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(fg))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(tokens::FONT_STATUS),
                )
                .with_variants(variants)
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a foreground-inheriting text/icon style so parent transitions drive child ink.
fn intern_inherit_ink(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    let paint = PaintStyle::new()
        .with_foreground(ColorVal::INHERIT)
        .with_font_size(font_size);
    crate::workbench_app::chrome::intern(setup, StyleEntry::new().with_paint(paint))
}
