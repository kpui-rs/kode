// @author kongweiguang
#![deny(unsafe_code)]

//! Floating Find/Replace overlay card (`512px`, `36px`/`72px`, `top: 8px, right: 20px`)
//! backed by real multiline `kpui::kit::TextInput` and `kode_editor::find::FindBarState`.

#[cfg(test)]
mod tests;

use kode_editor::find::{FindBarState, FindStatus};
use kpui::kit::MultilineTextInput;
use kpui::prelude::{
    BoundAction, ColorVal, CursorIcon, Edges, IconId, NodeKey, PaintStyle, Px, Sizing, SlotWriter,
    StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, FontFeatures};

use super::super::common::{RenderContext, command_action, icon_button, text_button};
use crate::theme::metrics::{META_FONT, RADIUS_PANEL, RADIUS_ROW, SCROLLBAR_HIT};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Default card width at standard editor widths.
pub(crate) const FIND_CARD_DEFAULT_W: f32 = 512.0;
/// Editor width threshold below which the card narrows to `editor_w - 28.0`.
pub(crate) const FIND_CARD_NARROW_THRESHOLD: f32 = 540.0;
/// Horizontal margin deducted when narrowing the card below `540px`.
pub(crate) const FIND_CARD_NARROW_MARGIN: f32 = 28.0;
/// Hard minimum card width.
pub(crate) const FIND_CARD_MIN_W: f32 = 280.0;
/// Top anchor offset from the editor card top edge.
pub(crate) const FIND_CARD_TOP_PX: f32 = 8.0;
/// Right clearance keeping the `12px` scrollbar/ruler hit lane unobstructed (`12 + 8 = 20px`).
pub(crate) const FIND_CARD_RIGHT_CLEARANCE_PX: f32 = SCROLLBAR_HIT + 8.0;
/// Single-row Find card height.
pub(crate) const FIND_CARD_SINGLE_H: f32 = 36.0;
/// Expanded two-row Find + Replace card height.
pub(crate) const FIND_CARD_EXPANDED_H: f32 = 72.0;
/// Maximum height of one multiline `TextInput` inside the card.
pub(crate) const FIND_INPUT_MAX_H: f32 = 96.0;
/// Single-line input slot height.
pub(crate) const FIND_INPUT_BASE_H: f32 = 24.0;
/// Option toggle chip dimension (`Aa`, `ab`, `.*`, `AB`).
#[allow(dead_code, reason = "Used by multiline FindCardStyles builder")]
pub(crate) const FIND_CHIP_PX: f32 = 22.0;

/// Stable semantic key for the floating Find & Replace card.
pub(crate) const FIND_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/find-card");

/// Resolved geometry for the floating Find & Replace overlay card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FindCardGeometry {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) query_input_h: f32,
    pub(crate) replace_input_h: f32,
    pub(crate) right_clearance: f32,
}

impl FindCardGeometry {
    /// Computes clamped floating card bounds that never cover the `12px` scrollbar hit lane.
    #[must_use]
    pub(crate) fn compute(
        editor_w: f32,
        replace_expanded: bool,
        query_lines: usize,
        replace_lines: usize,
    ) -> Self {
        let safe_w = if editor_w.is_finite() {
            editor_w.max(FIND_CARD_MIN_W + FIND_CARD_RIGHT_CLEARANCE_PX)
        } else {
            FIND_CARD_DEFAULT_W + FIND_CARD_RIGHT_CLEARANCE_PX
        };
        let width = if safe_w < FIND_CARD_NARROW_THRESHOLD {
            (safe_w - FIND_CARD_NARROW_MARGIN).max(FIND_CARD_MIN_W)
        } else {
            FIND_CARD_DEFAULT_W
        };
        let query_input_h = input_height_for_lines(query_lines);
        let replace_input_h = if replace_expanded {
            input_height_for_lines(replace_lines)
        } else {
            0.0
        };
        let height = if replace_expanded {
            FIND_CARD_EXPANDED_H + (query_input_h - FIND_INPUT_BASE_H)
                + (replace_input_h - FIND_INPUT_BASE_H)
        } else {
            FIND_CARD_SINGLE_H + (query_input_h - FIND_INPUT_BASE_H)
        };
        let right_clearance = FIND_CARD_RIGHT_CLEARANCE_PX;
        let x = (safe_w - right_clearance - width).max(8.0);
        Self {
            x,
            y: FIND_CARD_TOP_PX,
            width,
            height,
            query_input_h,
            replace_input_h,
            right_clearance,
        }
    }
}

fn input_height_for_lines(lines: usize) -> f32 {
    let count = lines.max(1) as f32;
    (FIND_INPUT_BASE_H + (count - 1.0) * 18.0).clamp(FIND_INPUT_BASE_H, FIND_INPUT_MAX_H)
}

/// Interactive state wrapping `kode_editor::find::FindBarState` and real multiline `MultilineTextInput`s.
#[allow(dead_code, reason = "Alternate multiline FindCardState API tested directly")]
#[derive(Debug)]
pub(crate) struct FindCardState {
    pub(crate) find: FindBarState,
    pub(crate) query_input: MultilineTextInput,
    pub(crate) replace_input: MultilineTextInput,
    pub(crate) history_dropdown_open: bool,
}

impl Default for FindCardState {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code, reason = "Alternate multiline FindCardState API tested directly")]
impl FindCardState {
    /// Creates a closed floating Find/Replace card backed by real multiline `MultilineTextInput` widgets.
    pub(crate) fn new() -> Self {
        Self {
            find: FindBarState::new(),
            query_input: MultilineTextInput::new("")
                .with_min_height(FIND_INPUT_BASE_H)
                .with_placeholder(crate::workbench_app::i18n::tr("editor-find-input-label")),
            replace_input: MultilineTextInput::new("")
                .with_min_height(FIND_INPUT_BASE_H)
                .with_placeholder(crate::workbench_app::i18n::tr("editor-find-replace-input-label")),
            history_dropdown_open: false,
        }
    }

    /// Computes live card geometry using the current query and replacement line counts.
    pub(crate) fn geometry(&self, editor_w: f32) -> FindCardGeometry {
        let q_lines = self.find.query.split('\n').count();
        let r_lines = self.find.replacement.split('\n').count();
        FindCardGeometry::compute(editor_w, self.find.replace_expanded, q_lines, r_lines)
    }

    /// Returns opacity (`0.35` when overlapping an active match on lines 1-3).
    pub(crate) const fn opacity(&self) -> f32 {
        self.find.card_opacity()
    }
}

/// Pre-registered styles for the floating Find & Replace card.
#[allow(dead_code, reason = "Alternate multiline FindCardStyles API tested directly")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct FindCardStyles {
    pub(crate) card: StyleId,
    pub(crate) row: StyleId,
    pub(crate) input: StyleId,
    pub(crate) input_error: StyleId,
    pub(crate) chip: StyleId,
    pub(crate) chip_active: StyleId,
    pub(crate) filter_active: StyleId,
    pub(crate) counter: StyleId,
    pub(crate) counter_error: StyleId,
    pub(crate) error_bar: StyleId,
}

#[allow(dead_code, reason = "Alternate multiline FindCardStyles API tested directly")]
impl FindCardStyles {
    /// Registers every floating Find card style using approved Kode v5 design tokens.
    pub(crate) fn register(
        setup: &mut kpui::prelude::AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, kpui::kernel::RegisterError> {
        let mut intern = |entry: StyleEntry| {
            setup
                .intern_style(entry)
                .map_err(|_| kpui::kernel::RegisterError::RegistryFull)
        };
        let card = intern(
            StyleEntry::new()
                .with_layout(
                    kpui::prelude::LayoutStyle::new()
                        .with_display(kpui::style::DisplayMode::FlexCol)
                        .with_width(Sizing::Fixed(Px(FIND_CARD_DEFAULT_W)))
                        .with_padding(Edges::all(Px(6.0)))
                        .with_gap(Px(6.0)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.popup))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.popup_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(Px(RADIUS_PANEL)))
                        .with_elevation(kpui::style::Elevation::High),
                ),
        )?;
        let row = intern(
            StyleEntry::new().with_layout(
                kpui::prelude::LayoutStyle::new()
                    .with_display(kpui::style::DisplayMode::FlexRow)
                    .with_height(Sizing::Fixed(Px(FIND_INPUT_BASE_H)))
                    .with_align_items(AlignItems::Center)
                    .with_gap(Px(4.0)),
            ),
        )?;
        let input = input_style(&mut intern, colors.input_bg, colors.text_body, colors.divider)?;
        let input_error = input_style(&mut intern, colors.input_bg, colors.text_body, colors.err)?;
        let chip = chip_style(&mut intern, Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT)?;
        let chip_active = chip_style(&mut intern, colors.selection_bg, colors.accent, colors.accent)?;
        let filter_active = chip_style(
            &mut intern,
            colors.accent_fill,
            Color::from_rgba8_unpremultiplied(255, 255, 255, 255),
            colors.accent_fill,
        )?;
        let counter = counter_style(&mut intern, colors.text_muted)?;
        let counter_error = counter_style(&mut intern, colors.err)?;
        let error_bar = intern(
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.err))
                    .with_font_size(Px(META_FONT)),
            ),
        )?;
        Ok(Self {
            card,
            row,
            input,
            input_error,
            chip,
            chip_active,
            filter_active,
            counter,
            counter_error,
            error_bar,
        })
    }
}

#[allow(dead_code, reason = "Used by FindCardStyles::register")]
fn input_style(
    intern: &mut impl FnMut(StyleEntry) -> Result<StyleId, kpui::kernel::RegisterError>,
    bg: Color,
    fg: Color,
    border: Color,
) -> Result<StyleId, kpui::kernel::RegisterError> {
    intern(
        StyleEntry::new()
            .with_layout(
                kpui::prelude::LayoutStyle::new()
                    .with_display(kpui::style::DisplayMode::FlexRow)
                    .with_width(Sizing::Grow {
                        weight: 1.0,
                        min: Some(Px(80.0)),
                        max: None,
                    })
                    .with_height(Sizing::Fixed(Px(FIND_INPUT_BASE_H)))
                    .with_padding(Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)))
                    .with_align_items(AlignItems::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
                    .with_font_size(Px(13.0)),
            ),
    )
}

#[allow(dead_code, reason = "Used by FindCardStyles::register")]
fn chip_style(
    intern: &mut impl FnMut(StyleEntry) -> Result<StyleId, kpui::kernel::RegisterError>,
    bg: Color,
    fg: Color,
    border: Color,
) -> Result<StyleId, kpui::kernel::RegisterError> {
    intern(
        StyleEntry::new()
            .with_layout(
                kpui::prelude::LayoutStyle::new()
                    .with_display(kpui::style::DisplayMode::FlexRow)
                    .with_width(Sizing::Fixed(Px(FIND_CHIP_PX)))
                    .with_height(Sizing::Fixed(Px(FIND_CHIP_PX)))
                    .with_justify_content(JustifyContent::Center)
                    .with_align_items(AlignItems::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
                    .with_font_size(Px(META_FONT)),
            )
            .with_cursor(CursorIcon::Pointer),
    )
}

#[allow(dead_code, reason = "Used by FindCardStyles::register")]
fn counter_style(
    intern: &mut impl FnMut(StyleEntry) -> Result<StyleId, kpui::kernel::RegisterError>,
    fg: Color,
) -> Result<StyleId, kpui::kernel::RegisterError> {
    intern(
        StyleEntry::new()
            .with_layout(
                kpui::prelude::LayoutStyle::new()
                    .with_width(Sizing::Fixed(Px(56.0)))
                    .with_align_items(AlignItems::Center)
                    .with_justify_content(JustifyContent::End),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(fg))
                    .with_font_size(Px(META_FONT))
                    .with_font_features(FontFeatures::TNUM),
            ),
    )
}

/// Optional route bindings wired to each interactive control on the floating Find card.
#[allow(dead_code, reason = "Alternate multiline emit_find_card API")]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindCardActions {
    pub(crate) toggle_replace: Option<BoundAction>,
    pub(crate) toggle_case: Option<BoundAction>,
    pub(crate) toggle_whole_word: Option<BoundAction>,
    pub(crate) toggle_regex: Option<BoundAction>,
    pub(crate) prev_match: Option<BoundAction>,
    pub(crate) next_match: Option<BoundAction>,
    pub(crate) toggle_filter_lines: Option<BoundAction>,
    pub(crate) toggle_in_selection: Option<BoundAction>,
    pub(crate) dock_results: Option<BoundAction>,
    pub(crate) toggle_preserve_case: Option<BoundAction>,
    pub(crate) replace_one: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) close: Option<BoundAction>,
}

/// Emits the floating Find & Replace overlay card anchored `(top: 8px, right: 20px)`.
#[allow(dead_code, reason = "Alternate multiline FindCardState emitter")]
pub(crate) fn emit_find_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &FindCardStyles,
    card_state: &FindCardState,
    actions: FindCardActions,
) {
    if !card_state.find.visible {
        return;
    }
    let noop = command_action(context, Command::Noop);
    writer.begin_container(FIND_CARD_KEY, styles.card);
    // Row 1: chevron, multiline query TextInput, Aa/ab/.*, tnum counter, nav & actions.
    writer.container(FIND_CARD_KEY.child(1), styles.row, |writer| {
        let chev = if card_state.find.replace_expanded {
            IconId::ChevronDown
        } else {
            IconId::ChevronRight
        };
        icon_button(
            writer,
            FIND_CARD_KEY.child(10),
            styles.chip,
            chev,
            context.styles.text.muted,
            actions.toggle_replace.unwrap_or(noop),
        );
        let q_style = if card_state.find.regex_error.is_some() {
            styles.input_error
        } else {
            styles.input
        };
        card_state
            .query_input
            .emit_interactive(writer, FIND_CARD_KEY.child(11), q_style, kpui::kit::FocusSpec::default());
        emit_chip(writer, FIND_CARD_KEY.child(12), styles, "Aa", card_state.find.options.case_sensitive, actions.toggle_case.unwrap_or(noop), context.styles.text.muted);
        emit_chip(writer, FIND_CARD_KEY.child(13), styles, "ab", card_state.find.options.whole_word, actions.toggle_whole_word.unwrap_or(noop), context.styles.text.muted);
        emit_chip(writer, FIND_CARD_KEY.child(14), styles, ".*", card_state.find.options.use_regex, actions.toggle_regex.unwrap_or(noop), context.styles.text.muted);
        let label = card_state.find.counter_label();
        let cnt_style = if card_state.find.regex_error.is_some()
            || (card_state.find.status == FindStatus::Ready && card_state.find.total_count == 0)
        {
            styles.counter_error
        } else {
            styles.counter
        };
        writer.text_styled(FIND_CARD_KEY.child(15), cnt_style, &label);
        icon_button(writer, FIND_CARD_KEY.child(16), styles.chip, IconId::ArrowUp, context.styles.text.muted, actions.prev_match.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(17), styles.chip, IconId::ArrowDown, context.styles.text.muted, actions.next_match.unwrap_or(noop));
        let filter_style = if card_state.find.options.filter_lines { styles.filter_active } else { styles.chip };
        icon_button(writer, FIND_CARD_KEY.child(18), filter_style, IconId::Search, context.styles.text.muted, actions.toggle_filter_lines.unwrap_or(noop));
        let sel_style = if card_state.find.options.in_selection { styles.chip_active } else { styles.chip };
        icon_button(writer, FIND_CARD_KEY.child(19), sel_style, IconId::Code, context.styles.text.muted, actions.toggle_in_selection.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(20), styles.chip, IconId::MoreHorizontal, context.styles.text.muted, actions.dock_results.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(21), styles.chip, IconId::Close, context.styles.text.muted, actions.close.unwrap_or(noop));
    });
    // Row 2: optional Replace bar.
    if card_state.find.replace_expanded {
        writer.container(FIND_CARD_KEY.child(2), styles.row, |writer| {
            card_state
                .replace_input
                .emit_interactive(writer, FIND_CARD_KEY.child(30), styles.input, kpui::kit::FocusSpec::default());
            emit_chip(writer, FIND_CARD_KEY.child(31), styles, "AB", card_state.find.options.preserve_case, actions.toggle_preserve_case.unwrap_or(noop), context.styles.text.muted);
            let rep_lbl = crate::workbench_app::i18n::tr("editor-find-replace-short");
            let all_lbl = crate::workbench_app::i18n::tr("editor-find-replace-all-short");
            text_button(writer, FIND_CARD_KEY.child(32), styles.chip, &rep_lbl, context.styles.text.body, actions.replace_one.unwrap_or(noop));
            text_button(writer, FIND_CARD_KEY.child(33), styles.chip, &all_lbl, context.styles.text.body, actions.replace_all.unwrap_or(noop));
        });
    }
    if let Some(ref err) = card_state.find.regex_error {
        writer.text_styled(FIND_CARD_KEY.child(3), styles.error_bar, err);
    }
    writer.end();
}

#[allow(dead_code, reason = "Used by alternate emit_find_card")]
fn emit_chip(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &FindCardStyles,
    label: &str,
    active: bool,
    action: BoundAction,
    fg: StyleId,
) {
    let style = if active { styles.chip_active } else { styles.chip };
    text_button(writer, node, style, label, fg, action);
}

/// Emits the live floating Find & Replace card anchored strictly inside the editor pane
/// (`[editor_left + 8, editor_right - 16]`) using pre-registered chrome styles.
pub(crate) fn emit_find_card_live(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    props: &super::find_bar::FindBarProps<'_>,
    editor_width_override: Option<f32>,
) {
    let editor_w = editor_width_override
        .unwrap_or_else(|| super::helpers::compute_editor_surface_width(context))
        .max(FIND_CARD_MIN_W + FIND_CARD_RIGHT_CLEARANCE_PX);
    let q_lines = props.query.split('\n').count();
    let r_lines = props.replacement.split('\n').count();
    let geom = FindCardGeometry::compute(editor_w, props.replace_open, q_lines, r_lines);
    super::find_bar::emit_find_replace_bar_anchored(
        writer,
        context,
        FIND_CARD_KEY,
        props,
        (geom.x, geom.y, geom.width, geom.height),
    );
}
