// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 8.5 hover card, completion popup, binary trust consent dialog, and LSP status pill.

pub(crate) mod extra;

use kode_core::i18n::ArgValue;
use kode_lsp::{CompletionPopupState, HoverBlock, LspPillKind, LspStatusPill, LspTrustPrompt};
use kpui::kernel::RegisterError;
use kpui::kit::Anchored;
use kpui::prelude::{
    AppSetup, BoundAction, ColorVal, CursorIcon, Edges, IconId, PaintOverride, PaintStyle, Point,
    Px, Rect, Route, Size, Sizing, SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState,
    VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::common::{RenderContext, command_action, key, text_button};
use super::context_menu::solve_anchor_point;
use crate::workbench_app::chrome::{column, grow, row, tokens};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered Wave 8.5 style bundle for LSP hover, completion, trust dialog, and status pill.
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
            diag_error_banner: intern_box(setup, kpui::kit::with_alpha(colors.err, 36.0 / 255.0), colors.err, sp.s8(), tokens::CONTROL_GAP)?,
            diag_warn_banner: intern_box(setup, kpui::kit::with_alpha(colors.warn, 36.0 / 255.0), colors.warn, sp.s8(), tokens::CONTROL_GAP)?,
            completion_list: intern_card(setup, colors, 340.0, 240.0)?,
            completion_row: intern_completion_row(setup, colors, false)?,
            completion_row_selected: intern_completion_row(setup, colors, true)?,
            row_ink,
            path_box: intern_path_box(setup, colors, kpui::kit::with_alpha(colors.accent, 28.0 / 255.0))?,
            status_pill: intern_pill(setup, colors.text_muted, colors.hover_row)?,
            status_pill_error: intern_pill(setup, colors.err, kpui::kit::with_alpha(colors.err, 34.0 / 255.0))?,
            status_pill_warn: intern_pill(setup, colors.warn, kpui::kit::with_alpha(colors.warn, 34.0 / 255.0))?,
            status_pill_ready: intern_pill(setup, colors.accent, kpui::kit::with_alpha(colors.accent, 28.0 / 255.0))?,
            status_pill_ink,
        })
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
    let scrim = key("kode/lsp/hover/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(dismiss);
    let card = key("kode/lsp/hover/card");
    writer.begin_container(card, styles.card);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);
    for (idx, block) in blocks.iter().enumerate() {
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
    writer.end();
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

/// Emits the trust-gated binary consent modal displaying the exact resolved executable path.
pub(crate) fn emit_trust_consent_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    prompt: &LspTrustPrompt,
    approve: BoundAction,
    deny: BoundAction,
) {
    let scrim = key("kode/lsp/trust/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.a11y(kpui::prelude::SemanticRole::Pane, "");
    writer.on_click(deny);
    let dialog = key("kode/lsp/trust/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    let heading = tr_args(
        "editor-lsp-trust-heading",
        &[("name", ArgValue::Str(&prompt.server_name))],
    );
    writer.a11y(kpui::prelude::SemanticRole::Dialog, &heading);
    writer.on_click(command_action(context, Command::Noop));
    writer.text_styled(dialog.child(1), context.styles.text.title, &heading);
    let trust_prompt = tr("editor-lsp-trust-prompt");
    writer.text_styled(dialog.child(2), context.styles.text.muted, &trust_prompt);
    let exe_path = prompt.resolved_path.to_string_lossy();
    writer.container(dialog.child(3), styles.path_box, |writer| {
        writer.text_styled(dialog.child(4), context.styles.text.body, &exe_path);
    });
    let raw_ws = prompt.workspace_root.to_string_lossy();
    let display_ws = raw_ws.strip_prefix(r"\\?\").unwrap_or(&raw_ws);
    let workspace_label = tr_args(
        "editor-lsp-trust-workspace",
        &[("path", ArgValue::Str(display_ws))],
    );
    writer.text_styled(dialog.child(5), context.styles.text.dim, &workspace_label);
    writer.container(
        dialog.child(6),
        context.styles.shell.frame.fit_row,
        |writer| {
            let approve_label = tr("editor-lsp-trust-approve");
            text_button(
                writer,
                dialog.child(7),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&approve_label, true),
                &approve_label,
                context.styles.text.white,
                approve,
            );
            let deny_label = tr("common-cancel");
            text_button(
                writer,
                dialog.child(8),
                context.styles.shell.controls.button_for(&deny_label, false),
                &deny_label,
                context.styles.text.body,
                deny,
            );
        },
    );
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
        LspPillKind::Fault => (styles.status_pill_error, IconId::ErrorCircle),
        LspPillKind::Untrusted => (styles.status_pill_warn, IconId::WarningTriangle),
        LspPillKind::Issues => {
            if pill.error_count > 0 {
                (styles.status_pill_error, IconId::ErrorCircle)
            } else {
                (styles.status_pill_warn, IconId::WarningTriangle)
            }
        }
        LspPillKind::Ready => (styles.status_pill_ready, IconId::Code),
        LspPillKind::Idle | LspPillKind::Indexing => (styles.status_pill, IconId::Info),
        _ => (styles.status_pill, IconId::Info),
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
    writer.icon(node.child(1), icon, styles.status_pill_ink);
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
                .with_paint(PaintStyle::new().with_background(ColorVal::literal(base_bg)).with_foreground(ColorVal::literal(base_fg)).with_corner_radii(Corners::all(rad.sm())).with_font_size(fs.sm()))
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
    let sp = tokens::spacing();
    let rad = tokens::radii();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    row(
                        Sizing::FitContent,
                        Sizing::Fixed(sp.s20()),
                        Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s4()),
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
