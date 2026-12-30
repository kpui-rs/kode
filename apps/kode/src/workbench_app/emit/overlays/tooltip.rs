// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking icon tooltip catalog, dwell/fencing state machine, and floating emitter.

use std::time::{Duration, Instant};

use kode_core::i18n::ArgValue;
use kpui::kernel::RegisterError;
use kpui::kit::Anchored;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, PaintStyle, Px, Rect, Size, Sizing, SlotWriter, StyleEntry, StyleId,
    TransitionSpec, ValueState,
};
use kpui::style::AlignItems;
use kpui::types::Corners;

mod catalog;
pub(crate) use self::catalog::{TooltipTargetId, tooltip_spec};

use super::super::common::{RenderContext, key};
use super::context_menu::solve_anchor_point;
use crate::workbench_app::chrome::{row, tokens};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Hover dwell delay before a tooltip materializes over an icon button or Explorer row.
pub(crate) const TOOLTIP_DWELL_DURATION: Duration = Duration::from_millis(350);

/// Shorter dwell used when moving from one visible tooltip to an adjacent icon.
///
/// A user already reading a tooltip expects the neighbouring label to appear almost immediately;
/// re-running the full dwell would make scanning a toolbar feel sticky.
pub(crate) const TOOLTIP_TRANSFER_DWELL_DURATION: Duration = Duration::from_millis(60);

/// Extra anchor height keeps the floating card from visually touching its trigger.
const TOOLTIP_ANCHOR_GAP_PX: f32 = 4.0;

/// Formats a tooltip specification as `"<label> · <shortcut>"` or plain `"<label>"`.
#[cfg(test)]
#[must_use]
pub(crate) fn format_tooltip_label(target: TooltipTargetId) -> String {
    let (label_key, shortcut) = tooltip_spec(target);
    let label = crate::workbench_app::i18n::tr(label_key);
    match shortcut {
        Some(chord) => format!("{label} · {chord}"),
        None => label,
    }
}

/// Currently materialized tooltip descriptor ready for floating emission.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActiveTooltip {
    target: TooltipTargetId,
    anchor: Rect<Px>,
    label_key: &'static str,
    shortcut: Option<&'static str>,
    dynamic_text: Option<String>,
    shown_gen: u64,
}

impl ActiveTooltip {
    /// Returns the generation token fenced when this tooltip was displayed.
    #[must_use]
    pub(crate) const fn shown_gen(&self) -> u64 {
        self.shown_gen
    }

    /// Returns the localization key naming this tooltip's content.
    #[must_use]
    pub(crate) const fn label_key(&self) -> &'static str {
        self.label_key
    }

    /// Returns the hovered target identity.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn target(&self) -> TooltipTargetId {
        self.target
    }

    /// Returns the anchor rectangle for overlay invalidation hashing.
    #[must_use]
    pub(crate) const fn anchor(&self) -> Rect<Px> {
        self.anchor
    }

    /// Returns resolved dynamic text for Explorer rows when captured at hover time.
    #[must_use]
    pub(crate) fn dynamic_text(&self) -> Option<&str> {
        self.dynamic_text.as_deref()
    }
}

#[cfg(test)]
impl ActiveTooltip {
    /// Formats the combined display text (`"<label> · <shortcut>"` when a chord exists).
    #[must_use]
    pub(crate) fn formatted_label(&self) -> String {
        let label = self
            .dynamic_text
            .clone()
            .unwrap_or_else(|| crate::workbench_app::i18n::tr(self.label_key));
        match self.shortcut {
            Some(chord) => format!("{label} · {chord}"),
            None => label,
        }
    }
}

#[derive(Clone, Debug)]
struct PendingTooltip {
    target: TooltipTargetId,
    anchor: Rect<Px>,
    dynamic_text: Option<String>,
    due: Instant,
    generation: u64,
}

/// Generation-fenced dwell timer ensuring stale hover leaves never cancel newer tooltips.
#[derive(Clone, Debug, Default)]
pub(crate) struct TooltipTracker {
    tooltip_gen: u64,
    pending: Option<PendingTooltip>,
    active: Option<ActiveTooltip>,
}

impl TooltipTracker {
    /// Creates an idle tooltip tracker with generation `0`.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the latest monotonically wrapping hover generation.
    #[must_use]
    pub(crate) const fn current_gen(&self) -> u64 {
        self.tooltip_gen
    }

    /// Schedules a new hover dwell timer and returns its fencing generation token.
    ///
    /// While a tooltip is already visible, moving to another icon uses the short transfer delay and
    /// keeps the previous card until the new one is due, avoiding a flicker between neighbours.
    #[cfg(test)]
    pub(crate) fn on_hover_enter(
        &mut self,
        target: TooltipTargetId,
        anchor: Rect<Px>,
        now: Instant,
    ) -> u64 {
        self.on_hover_enter_with_text(target, anchor, None, now).0
    }

    /// Schedules a hover dwell timer carrying pre-resolved dynamic text (for `REGION_OVERLAY`).
    pub(crate) fn on_hover_enter_with_text(
        &mut self,
        target: TooltipTargetId,
        anchor: Rect<Px>,
        dynamic_text: Option<String>,
        now: Instant,
    ) -> (u64, Duration) {
        self.tooltip_gen = self.tooltip_gen.wrapping_add(1);
        let generation = self.tooltip_gen;
        let delay = if self.active.is_some() {
            TOOLTIP_TRANSFER_DWELL_DURATION
        } else {
            TOOLTIP_DWELL_DURATION
        };
        self.pending = Some(PendingTooltip {
            target,
            anchor,
            dynamic_text,
            due: now + delay,
            generation,
        });
        (generation, delay)
    }

    /// Shows the tooltip for a keyboard-focused control immediately and returns its generation.
    ///
    /// Keyboard focus has no hover dwell, so a focused icon must reveal its label at once rather
    /// than after the pointer dwell delay.
    #[cfg(test)]
    pub(crate) fn on_keyboard_focus(&mut self, target: TooltipTargetId, anchor: Rect<Px>) -> u64 {
        self.tooltip_gen = self.tooltip_gen.wrapping_add(1);
        let generation = self.tooltip_gen;
        self.pending = None;
        let (label_key, shortcut) = tooltip_spec(target);
        self.active = Some(ActiveTooltip {
            target,
            anchor,
            label_key,
            shortcut,
            dynamic_text: None,
            shown_gen: generation,
        });
        generation
    }

    /// Cancels or hides the tooltip only when `generation` matches the current hover generation.
    pub(crate) fn on_hover_leave(&mut self, generation: u64) {
        if generation != self.tooltip_gen {
            return;
        }
        self.pending = None;
        self.active = None;
    }

    /// Promotes a due pending tooltip into `active`, returning it once on transition.
    pub(crate) fn poll_due(&mut self, now: Instant) -> Option<ActiveTooltip> {
        let pending = self.pending.take()?;
        if pending.generation != self.tooltip_gen {
            return None;
        }
        if now < pending.due {
            self.pending = Some(pending);
            return None;
        }
        let (label_key, shortcut) = tooltip_spec(pending.target);
        let active = ActiveTooltip {
            target: pending.target,
            anchor: pending.anchor,
            label_key,
            shortcut,
            dynamic_text: pending.dynamic_text,
            shown_gen: pending.generation,
        };
        self.active = Some(active.clone());
        Some(active)
    }

    /// Returns the currently visible tooltip, if any.
    #[must_use]
    pub(crate) const fn active(&self) -> Option<&ActiveTooltip> {
        self.active.as_ref()
    }

    /// Returns the active or pending hover target so intra-button moves do not reset dwell.
    #[must_use]
    pub(crate) const fn current_target(&self) -> Option<TooltipTargetId> {
        if let Some(active) = &self.active {
            Some(active.target)
        } else if let Some(pending) = &self.pending {
            Some(pending.target)
        } else {
            None
        }
    }

    /// Returns the active or pending dynamic text so content changes refresh the tooltip.
    #[must_use]
    pub(crate) fn current_dynamic_text(&self) -> Option<&str> {
        if let Some(active) = &self.active {
            active.dynamic_text.as_deref()
        } else if let Some(pending) = &self.pending {
            pending.dynamic_text.as_deref()
        } else {
            None
        }
    }

    /// Immediately hides any visible tooltip and fences all earlier hover tokens.
    pub(crate) fn dismiss(&mut self) {
        self.tooltip_gen = self.tooltip_gen.wrapping_add(1);
        self.pending = None;
        self.active = None;
    }
}

/// Pre-registered Wave 8.5 style bundle for crisp floating tooltips.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TooltipStyles {
    pub(crate) pill: StyleId,
    pub(crate) multiline_pill: StyleId,
    pub(crate) label_ink: StyleId,
    pub(crate) chord_ink: StyleId,
}

impl TooltipStyles {
    /// Registers tooltip surface and inheriting text styles using `TransitionSpec::micro()`.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let sp = tokens::spacing();
        let fs = tokens::font_scale();
        let pill_paint = PaintStyle::new()
            .with_background(ColorVal::literal(colors.popup))
            .with_foreground(ColorVal::literal(colors.text_body))
            .with_border_color(ColorVal::literal(colors.popup_border))
            .with_border_widths(Edges::all(Px(1.0)))
            .with_corner_radii(Corners::all(tokens::CONTROL_GAP))
            .with_font_size(tokens::FONT_STATUS)
            .with_elevation(kpui::style::Elevation::High);
        let pill = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(
                        row(
                            Sizing::FitContent,
                            Sizing::FitContent,
                            Edges::new(sp.s4(), sp.s8(), sp.s4(), sp.s8()),
                            AlignItems::Center,
                        )
                        .with_gap(sp.s4()),
                    )
                    .with_paint(pill_paint)
                    .with_transition(TransitionSpec::micro()),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let multiline_pill = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(
                        crate::workbench_app::chrome::column(
                            Sizing::FitContent,
                            Sizing::FitContent,
                            Edges::new(sp.s6(), sp.s8(), sp.s6(), sp.s8()),
                            AlignItems::Start,
                        )
                        .with_gap(Px(2.0)),
                    )
                    .with_paint(pill_paint)
                    .with_transition(TransitionSpec::micro()),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let label_ink = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(tokens::FONT_STATUS),
                ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let chord_ink = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::literal(colors.text_dim))
                        .with_font_size(fs.xs()),
                ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        Ok(Self {
            pill,
            multiline_pill,
            label_ink,
            chord_ink,
        })
    }
}

/// Emits a non-blocking floating tooltip positioned via `kpui::kit::Anchored`.
///
/// Intentionally omits any scrim or click handler so underlying controls remain immediately clickable.
pub(crate) fn emit_tooltip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &TooltipStyles,
    active: &ActiveTooltip,
) {
    let label = active_label(active, context);
    if label.is_empty() {
        return;
    }
    let max_width = match active.target {
        TooltipTargetId::ExplorerRow(_) => 520.0,
        TooltipTargetId::BlameGutterLine(_) => 480.0,
        _ => 320.0,
    };
    let est_size = estimate_tooltip_size(&label, active.shortcut, max_width);
    let anchor = Rect {
        origin: active.anchor.origin,
        size: Size::new(
            active.anchor.size.width,
            Px(active.anchor.size.height.0 + TOOLTIP_ANCHOR_GAP_PX),
        ),
    };
    let origin = solve_anchor_point(
        anchor,
        est_size,
        context.viewport,
        context.shell.scale_factor,
    );
    let node = key("kode/overlay/tooltip");
    if let Some((first, rest)) = label.split_once('\n') {
        writer.begin_container(node, styles.multiline_pill);
        Anchored::apply_offset(writer, origin.x.0, origin.y.0);
        writer.text_styled(node.child(1), styles.label_ink, first);
        if !rest.is_empty() {
            writer.text_styled(node.child(2), styles.chord_ink, rest);
        }
        writer.end();
        return;
    }
    writer.begin_container(node, styles.pill);
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    writer.text_styled(node.child(1), styles.label_ink, &label);
    if let Some(chord) = active.shortcut {
        let suffix = format!("· {chord}");
        writer.text_styled(node.child(2), styles.chord_ink, &suffix);
    }
    writer.end();
}

/// Resolves dynamic project/branch labels while keeping static specs declarative.
fn active_label(active: &ActiveTooltip, context: &RenderContext<'_>) -> String {
    match active.target {
        TooltipTargetId::TopbarProject => crate::workbench_app::i18n::tr_args(
            "topbar-a11y-project",
            &[("title", ArgValue::Str(&context.view.title))],
        ),
        TooltipTargetId::TopbarBranch => {
            let display = if context.view.branch == "detached" {
                crate::workbench_app::i18n::tr("git-branch-detached")
            } else {
                crate::workbench_app::i18n::display_branch_label(&context.view.branch)
            };
            crate::workbench_app::i18n::tr_args(
                "topbar-a11y-branch",
                &[("branch", ArgValue::Str(&display))],
            )
        }
        TooltipTargetId::ExplorerRow(raw_key) => active
            .dynamic_text
            .clone()
            .or_else(|| {
                context
                    .view
                    .explorer_rows
                    .iter()
                    .find(|row| row.key.get().get() == raw_key)
                    .and_then(|row| {
                        let dock_w = crate::workbench_app::emit::project::explorer::left_dock_width_px(context);
                        crate::workbench_app::emit::project::explorer::explorer_row_tooltip_for_width(dock_w, row)
                    })
            })
            .unwrap_or_default(),
        TooltipTargetId::PluginStatusItem(idx) => active
            .dynamic_text
            .clone()
            .or_else(|| {
                context
                    .plugin_snapshot
                    .and_then(|snap| snap.contributions.status_bar_items.get(idx))
                    .map(|item| item.tooltip.clone())
            })
            .unwrap_or_default(),
        TooltipTargetId::BlameGutterLine(_) => active.dynamic_text.clone().unwrap_or_default(),
        _ => crate::workbench_app::i18n::tr(active.label_key),
    }
}

/// Conservatively estimates tooltip logical dimensions for viewport-safe anchor placement.
fn estimate_tooltip_size(label: &str, shortcut: Option<&str>, max_width: f32) -> Size<Px> {
    let text_px = |text: &str| -> f32 {
        text.chars()
            .map(|ch| if ch.is_ascii() { 6.6 } else { 11.8 })
            .sum()
    };
    let line_count = label.lines().count().max(1);
    let widest = label.lines().map(text_px).fold(0.0_f32, f32::max);
    let chord_w = shortcut.map_or(0.0, |s| 14.0 + text_px(s));
    let width = (18.0 + widest + chord_w).clamp(44.0, max_width);
    let height = if line_count > 1 {
        Px((14.0 + line_count as f32 * 16.0).min(80.0))
    } else {
        tokens::spacing().s24()
    };
    Size::new(Px(width), height)
}

#[cfg(test)]
mod tests;
