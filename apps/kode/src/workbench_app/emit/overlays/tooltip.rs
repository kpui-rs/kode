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

use super::super::common::{RenderContext, key};
use super::context_menu::solve_anchor_point;
use crate::workbench_app::chrome::{row, tokens};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::ThemeColors;

/// Hover dwell delay before a tooltip materializes over an icon button.
pub(crate) const TOOLTIP_DWELL_DURATION: Duration = Duration::from_millis(tokens::TOOLTIP_DELAY_MS);

/// Shorter dwell used when moving from one visible tooltip to an adjacent icon.
///
/// A user already reading a tooltip expects the neighbouring label to appear almost immediately;
/// re-running the full dwell would make scanning a toolbar feel sticky.
pub(crate) const TOOLTIP_TRANSFER_DWELL_DURATION: Duration = Duration::from_millis(60);

/// Extra anchor height keeps the floating card from visually touching its trigger.
const TOOLTIP_ANCHOR_GAP_PX: f32 = 4.0;

/// Stable identifier for every pure-icon button across the workbench chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TooltipTargetId {
    // Topbar
    TopbarMenu,
    TopbarProject,
    TopbarBranch,
    TopbarSearch,
    TopbarSettings,
    WindowMinimize,
    WindowMaximize,
    WindowClose,
    // Stripes
    StripePanel(PanelId),
    // Explorer header & panel
    ExplorerNewFile,
    ExplorerNewFolder,
    ExplorerRefresh,
    ExplorerCollapseAll,
    ExplorerLocateActive,
    ExplorerMore,
    // Diff toolbar
    DiffPrevHunk,
    DiffNextHunk,
    DiffPrevFile,
    DiffNextFile,
    DiffLayoutSideBySide,
    DiffLayoutTopBottom,
    DiffLayoutUnified,
    DiffIgnoreWhitespace,
    DiffJumpToSource,
    DiffClose,
    // Git Log rail
    GitLogToggleTreeCollapse,
    GitLogBranchPopup,
    GitLogFetch,
    GitLogClearFilters,
    GitLogLocateHead,
    GitLogToggleOptions,
    GitLogExpandAll,
    GitLogCollapseAll,
    // Editor tabs & dock header
    EditorNewTab,
    EditorSplit,
    DockMore,
    // Terminal header
    TerminalNew,
    TerminalClose,
}

/// Returns `(label_ftl_key, optional_shortcut_chord)` for any workbench pure-icon control.
#[must_use]
pub(crate) const fn tooltip_spec(target: TooltipTargetId) -> (&'static str, Option<&'static str>) {
    match target {
        TooltipTargetId::TopbarMenu => ("common-tooltip-main-menu", None),
        TooltipTargetId::TopbarProject => ("topbar-a11y-project", None),
        TooltipTargetId::TopbarBranch => ("topbar-a11y-branch", None),
        // E0-027: this button opens Quick Open (Ctrl+Shift+N), not Find in Files.
        TooltipTargetId::TopbarSearch => ("topbar-a11y-search", Some("Ctrl+Shift+N")),
        TooltipTargetId::TopbarSettings => ("topbar-a11y-settings", Some("Ctrl+Alt+S")),
        TooltipTargetId::WindowMinimize => ("common-tooltip-window-minimize", None),
        TooltipTargetId::WindowMaximize => ("common-tooltip-window-maximize", None),
        TooltipTargetId::WindowClose => ("common-tooltip-window-close", Some("Alt+F4")),
        TooltipTargetId::StripePanel(panel) => stripe_panel_spec(panel),
        TooltipTargetId::ExplorerNewFile => ("common-tooltip-explorer-new-file", Some("Ctrl+N")),
        TooltipTargetId::ExplorerNewFolder => ("common-tooltip-explorer-new-folder", None),
        TooltipTargetId::ExplorerRefresh => ("common-tooltip-explorer-refresh", None),
        TooltipTargetId::ExplorerCollapseAll => ("common-tooltip-explorer-collapse-all", None),
        TooltipTargetId::ExplorerLocateActive => ("common-tooltip-explorer-locate-active", None),
        TooltipTargetId::ExplorerMore => ("common-tooltip-explorer-more", None),
        TooltipTargetId::DiffPrevHunk => ("common-tooltip-diff-prev-hunk", Some("F7")),
        TooltipTargetId::DiffNextHunk => ("common-tooltip-diff-next-hunk", Some("Shift+F7")),
        TooltipTargetId::DiffPrevFile => ("common-tooltip-diff-prev-file", None),
        TooltipTargetId::DiffNextFile => ("common-tooltip-diff-next-file", None),
        TooltipTargetId::DiffLayoutSideBySide => ("common-tooltip-diff-side-by-side", None),
        TooltipTargetId::DiffLayoutTopBottom => ("common-tooltip-diff-top-bottom", None),
        TooltipTargetId::DiffLayoutUnified => ("common-tooltip-diff-unified", None),
        TooltipTargetId::DiffIgnoreWhitespace => ("common-tooltip-diff-ignore-ws", None),
        TooltipTargetId::DiffJumpToSource => ("common-tooltip-diff-jump-source", Some("F4")),
        TooltipTargetId::DiffClose => ("common-tooltip-diff-close", Some("Esc")),
        TooltipTargetId::GitLogToggleTreeCollapse => ("common-tooltip-git-toggle-tree", None),
        TooltipTargetId::GitLogBranchPopup => ("common-tooltip-git-branch-popup", None),
        TooltipTargetId::GitLogFetch => ("common-tooltip-git-fetch", None),
        TooltipTargetId::GitLogClearFilters => ("common-tooltip-git-clear-filters", None),
        TooltipTargetId::GitLogLocateHead => ("common-tooltip-git-locate-head", None),
        TooltipTargetId::GitLogToggleOptions => ("common-tooltip-git-toggle-options", None),
        TooltipTargetId::GitLogExpandAll => ("common-tooltip-git-expand-all", None),
        TooltipTargetId::GitLogCollapseAll => ("common-tooltip-git-collapse-all", None),
        TooltipTargetId::EditorNewTab => ("common-tooltip-editor-new-tab", Some("Ctrl+N")),
        TooltipTargetId::EditorSplit => ("common-tooltip-editor-split", None),
        TooltipTargetId::DockMore => ("common-tooltip-dock-more", None),
        TooltipTargetId::TerminalNew => ("common-tooltip-terminal-new", None),
        TooltipTargetId::TerminalClose => ("common-tooltip-terminal-close", None),
    }
}

/// Maps each `PanelId` stripe icon to its Fluent label key and toggle chord when available.
const fn stripe_panel_spec(panel: PanelId) -> (&'static str, Option<&'static str>) {
    match panel {
        PanelId::Project => ("common-panel-project", Some("Ctrl+B")),
        PanelId::Search => ("common-panel-search", Some("Ctrl+Shift+F")),
        PanelId::Commit => ("common-panel-commit", Some("Ctrl+K")),
        PanelId::Outline => ("common-panel-outline", Some("Ctrl+Shift+O")),
        PanelId::Git => ("common-tooltip-panel-git-log", None),
        PanelId::Terminal => ("common-panel-terminal", Some("Ctrl+J")),
        PanelId::Problems => ("common-panel-problems", None),
        PanelId::Output => ("common-panel-output", None),
        PanelId::Plugins => ("common-panel-plugins", None),
        PanelId::Notifications => ("common-panel-notifications", None),
        PanelId::Preview => ("common-panel-preview", None),
    }
}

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActiveTooltip {
    target: TooltipTargetId,
    anchor: Rect<Px>,
    label_key: &'static str,
    shortcut: Option<&'static str>,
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
}

#[cfg(test)]
impl ActiveTooltip {
    /// Returns the hovered target identity.
    #[must_use]
    pub(crate) const fn target(&self) -> TooltipTargetId {
        self.target
    }

    /// Formats the combined display text (`"<label> · <shortcut>"` when a chord exists).
    #[must_use]
    pub(crate) fn formatted_label(&self) -> String {
        let label = crate::workbench_app::i18n::tr(self.label_key);
        match self.shortcut {
            Some(chord) => format!("{label} · {chord}"),
            None => label,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingTooltip {
    target: TooltipTargetId,
    anchor: Rect<Px>,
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
    pub(crate) fn on_hover_enter(
        &mut self,
        target: TooltipTargetId,
        anchor: Rect<Px>,
        now: Instant,
    ) -> u64 {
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
            due: now + delay,
            generation,
        });
        generation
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
        let pending = self.pending?;
        if pending.generation != self.tooltip_gen {
            self.pending = None;
            return None;
        }
        if now < pending.due {
            return None;
        }
        self.pending = None;
        let (label_key, shortcut) = tooltip_spec(pending.target);
        let active = ActiveTooltip {
            target: pending.target,
            anchor: pending.anchor,
            label_key,
            shortcut,
            shown_gen: pending.generation,
        };
        self.active = Some(active);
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
                    .with_paint(
                        PaintStyle::new()
                            .with_background(ColorVal::literal(colors.popup))
                            .with_foreground(ColorVal::literal(colors.text_body))
                            .with_border_color(ColorVal::literal(colors.popup_border))
                            .with_border_widths(Edges::all(Px(1.0)))
                            .with_corner_radii(Corners::all(tokens::CONTROL_GAP))
                            .with_font_size(tokens::FONT_STATUS)
                            .with_elevation(kpui::style::Elevation::High),
                    )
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
    let est_size = estimate_tooltip_size(&label, active.shortcut);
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
        _ => crate::workbench_app::i18n::tr(active.label_key),
    }
}

/// Conservatively estimates tooltip logical dimensions for viewport-safe anchor placement.
fn estimate_tooltip_size(label: &str, shortcut: Option<&str>) -> Size<Px> {
    let text_px = |text: &str| -> f32 {
        text.chars()
            .map(|ch| if ch.is_ascii() { 6.6 } else { 11.8 })
            .sum()
    };
    let chord_w = shortcut.map_or(0.0, |s| 14.0 + text_px(s));
    let width = (18.0 + text_px(label) + chord_w).clamp(44.0, 320.0);
    Size::new(Px(width), tokens::spacing().s24())
}

#[cfg(test)]
mod tests;
