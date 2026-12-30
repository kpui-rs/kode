// @author kongweiguang
#![deny(unsafe_code)]

//! Floating Find/Replace overlay card (`512px`, `36px`/`72px`, `top: 8px, right: 20px`)
//! backed by real multiline `kpui::kit::TextInput` and `kode_editor::find::FindBarState`.

#[cfg(test)]
mod tests;

use crate::icons::KodeIcon;
use kode_editor::find::{FindBarState, FindStatus};
use kpui::kit::MultilineTextInput;
use kpui::prelude::{BoundAction, ColorVal, CursorIcon, Edges, NodeKey, PaintStyle, Px, Sizing, SlotWriter, StyleEntry, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, FontFeatures};

use super::super::common::{RenderContext, command_action, icon_button, text_button};
use crate::theme::metrics::{META_FONT, RADIUS_PANEL, RADIUS_ROW};
pub(crate) use crate::workbench_app::chrome::tokens::{
    FIND_CARD_DEFAULT_W, FIND_CARD_EXPANDED_H, FIND_CARD_MIN_W, FIND_CARD_NARROW_MARGIN,
    FIND_CARD_NARROW_THRESHOLD, FIND_CARD_RIGHT_CLEARANCE_PX, FIND_CARD_SINGLE_H, FIND_CARD_TOP_PX,
    FIND_INPUT_BASE_H, FIND_INPUT_MAX_H,
};
#[allow(dead_code, reason = "Used by multiline FindCardStyles builder")]
pub(crate) use crate::workbench_app::chrome::tokens::FIND_CHIP_PX;
use crate::workbench_app::chrome::tokens::{FIND_COUNTER_W, FIND_INPUT_MIN_W, FONT_TITLE, spacing};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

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
        let sp = spacing();
        let card = intern(
            StyleEntry::new()
                .with_layout(
                    kpui::prelude::LayoutStyle::new()
                        .with_display(kpui::style::DisplayMode::FlexCol)
                        .with_width(Sizing::Fixed(Px(FIND_CARD_DEFAULT_W)))
                        .with_padding(Edges::all(sp.s6()))
                        .with_gap(sp.s6()),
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
                    .with_gap(sp.s4()),
            ),
        )?;
        let input = input_style(&mut intern, colors.input_bg, colors.text_body, colors.divider)?;
        let input_error = input_style(&mut intern, colors.input_bg, colors.text_body, colors.err)?;
        let chip = chip_style(&mut intern, Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT)?;
        let chip_active = chip_style(&mut intern, colors.selection_bg, colors.accent, colors.accent)?;
        let filter_active = chip_style(
            &mut intern,
            colors.accent_fill,
            Color::WHITE,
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
    let sp = spacing();
    intern(
        StyleEntry::new()
            .with_layout(
                kpui::prelude::LayoutStyle::new()
                    .with_display(kpui::style::DisplayMode::FlexRow)
                    .with_width(Sizing::Grow {
                        weight: 1.0,
                        min: Some(FIND_INPUT_MIN_W),
                        max: None,
                    })
                    .with_height(Sizing::Fixed(Px(FIND_INPUT_BASE_H)))
                    .with_padding(Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()))
                    .with_align_items(AlignItems::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
                    .with_font_size(FONT_TITLE),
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
                    .with_width(Sizing::Fixed(FIND_COUNTER_W))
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
            KodeIcon::ChevronDown
        } else {
            KodeIcon::ChevronRight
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
        icon_button(writer, FIND_CARD_KEY.child(16), styles.chip, KodeIcon::ArrowUp, context.styles.text.muted, actions.prev_match.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(17), styles.chip, KodeIcon::ArrowDown, context.styles.text.muted, actions.next_match.unwrap_or(noop));
        let filter_style = if card_state.find.options.filter_lines { styles.filter_active } else { styles.chip };
        icon_button(writer, FIND_CARD_KEY.child(18), filter_style, KodeIcon::Search, context.styles.text.muted, actions.toggle_filter_lines.unwrap_or(noop));
        let sel_style = if card_state.find.options.in_selection { styles.chip_active } else { styles.chip };
        icon_button(writer, FIND_CARD_KEY.child(19), sel_style, KodeIcon::Code, context.styles.text.muted, actions.toggle_in_selection.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(20), styles.chip, KodeIcon::MoreHorizontal, context.styles.text.muted, actions.dock_results.unwrap_or(noop));
        icon_button(writer, FIND_CARD_KEY.child(21), styles.chip, KodeIcon::Close, context.styles.text.muted, actions.close.unwrap_or(noop));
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

/// Emits the docked full-width Find & Replace bar directly below the editor tab bar when open.
///
/// Hidden while top-level modals own focus so its chips never compete visually with Quick Open
/// or Settings. Also skipped on Welcome, Diff, and pure Preview surfaces.
pub(crate) fn emit_docked_find_bar_if_open(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.shell.w6.quick_open.open || context.shell.settings_open {
        return;
    }
    let inputs = crate::workbench_app::shell_state::CenterSurfaceInputs {
        diff_active: context.view.diff.is_some(),
        has_preview_snapshot: context.view.preview_snapshot.is_some(),
    };
    let surface = context.shell.active_center_surface(inputs);
    if surface != crate::workbench_app::shell_state::ActiveCenterSurface::Editor
        || super::welcome_page::is_active(context)
    {
        return;
    }
    let find_state = &context.shell.w6.find_replace;
    if !find_state.open && !context.shell.w6.find_open {
        return;
    }
    let editor_w = super::helpers::compute_editor_surface_width(context).max(FIND_CARD_MIN_W);
    if find_state.open {
        let active_view_raw = context
            .view
            .tabs
            .iter()
            .find(|tab| tab.active)
            .map_or(u64::MAX, |tab| tab.view_id.raw());
        let status = find_state.match_status.as_deref().filter(|_| {
            super::find_bar_layout::status_matches_active_view(
                find_state.match_view_raw,
                active_view_raw,
            )
        });
        let props = super::find_bar::FindBarProps {
            query: find_state.query.as_str(),
            replacement: find_state.replacement.as_str(),
            replace_open: find_state.replace_open,
            focus_replace: find_state.focus_replace,
            case_sensitive: find_state.case_sensitive,
            whole_word: find_state.whole_word,
            regex: find_state.regex,
            preserve_case: find_state.preserve_case,
            in_selection: find_state.in_selection,
            match_status: status,
            error: find_state.error.as_deref(),
            actions: super::find_bar::FindBarActions {
                focus_query: Some(command_action(context, Command::FindFocusQuery)),
                focus_replace: Some(command_action(context, Command::FindFocusReplace)),
                toggle_case: Some(command_action(context, Command::FindToggleCase)),
                toggle_whole_word: Some(command_action(context, Command::FindToggleWholeWord)),
                toggle_regex: Some(command_action(context, Command::FindToggleRegex)),
                toggle_preserve_case: Some(command_action(context, Command::FindTogglePreserveCase)),
                toggle_in_selection: Some(command_action(context, Command::FindToggleInSelection)),
                prev_match: Some(command_action(context, Command::FindPrev)),
                next_match: Some(command_action(context, Command::FindNext)),
                replace_one: Some(command_action(context, Command::FindReplaceOne)),
                replace_all: Some(command_action(context, Command::FindReplaceAll)),
                close: Some(command_action(context, Command::FindClose)),
            },
        };
        super::find_bar::emit_find_replace_bar_docked(writer, context, FIND_CARD_KEY, &props, editor_w);
    } else {
        let props = super::find_bar::FindBarProps::from_wave6_shell(context);
        super::find_bar::emit_find_replace_bar_docked(writer, context, FIND_CARD_KEY, &props, editor_w);
    }
}
