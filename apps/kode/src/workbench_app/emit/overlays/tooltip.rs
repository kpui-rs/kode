// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking icon tooltip catalog, dwell/fencing state machine, and floating emitter.

use std::time::{Duration, Instant};

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, LayoutOverride, LayoutOverrideFlags, PaintStyle, Px, Rect, Size,
    Sizing, SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState,
};
use kpui::style::AlignItems;
use kpui::types::Corners;

use super::super::common::{RenderContext, key};
use super::context_menu::solve_anchor_point;
use crate::workbench_app::chrome::row;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::ThemeColors;

/// Hover dwell delay before a tooltip materializes over an icon button.
pub(crate) const TOOLTIP_DWELL_DURATION: Duration = Duration::from_millis(350);

/// Stable identifier for every pure-icon button across the workbench chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TooltipTargetId {
    // Topbar
    TopbarMenu,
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

/// Returns `(chinese_label, optional_shortcut_chord)` for any workbench pure-icon control.
#[must_use]
pub(crate) const fn tooltip_spec(target: TooltipTargetId) -> (&'static str, Option<&'static str>) {
    match target {
        TooltipTargetId::TopbarMenu => ("主菜单", None),
        TooltipTargetId::TopbarSearch => ("全局搜索", Some("Ctrl+Shift+F")),
        TooltipTargetId::TopbarSettings => ("打开设置", Some("Ctrl+,")),
        TooltipTargetId::WindowMinimize => ("最小化窗口", None),
        TooltipTargetId::WindowMaximize => ("最大化 / 还原窗口", None),
        TooltipTargetId::WindowClose => ("关闭窗口", Some("Alt+F4")),
        TooltipTargetId::StripePanel(panel) => stripe_panel_spec(panel),
        TooltipTargetId::ExplorerNewFile => ("新建文件", Some("Ctrl+N")),
        TooltipTargetId::ExplorerNewFolder => ("新建文件夹", None),
        TooltipTargetId::ExplorerRefresh => ("刷新资源管理器", None),
        TooltipTargetId::ExplorerCollapseAll => ("折叠全部目录", None),
        TooltipTargetId::ExplorerLocateActive => ("定位当前文件", None),
        TooltipTargetId::ExplorerMore => ("更多文件选项", None),
        TooltipTargetId::DiffPrevHunk => ("上一处差异块", Some("F7")),
        TooltipTargetId::DiffNextHunk => ("下一处差异块", Some("Shift+F7")),
        TooltipTargetId::DiffPrevFile => ("上一个差异文件", None),
        TooltipTargetId::DiffNextFile => ("下一个差异文件", None),
        TooltipTargetId::DiffLayoutSideBySide => ("并排对比视图", None),
        TooltipTargetId::DiffLayoutTopBottom => ("上下对比视图", None),
        TooltipTargetId::DiffLayoutUnified => ("统一对比视图", None),
        TooltipTargetId::DiffIgnoreWhitespace => ("忽略空白字符", None),
        TooltipTargetId::DiffJumpToSource => ("跳转到源码", Some("F4")),
        TooltipTargetId::DiffClose => ("关闭差异视图", Some("Esc")),
        TooltipTargetId::GitLogToggleTreeCollapse => ("折叠 / 展开分支树", None),
        TooltipTargetId::GitLogBranchPopup => ("新建 / 切换分支", None),
        TooltipTargetId::GitLogFetch => ("拉取远程引用 (Fetch)", None),
        TooltipTargetId::GitLogClearFilters => ("清除全部筛选条件", None),
        TooltipTargetId::GitLogLocateHead => ("定位当前 HEAD 提交", None),
        TooltipTargetId::GitLogToggleOptions => ("分支视图选项", None),
        TooltipTargetId::GitLogExpandAll => ("展开全部变更目录", None),
        TooltipTargetId::GitLogCollapseAll => ("折叠全部变更目录", None),
        TooltipTargetId::EditorNewTab => ("新建标签页", Some("Ctrl+N")),
        TooltipTargetId::EditorSplit => ("拆分编辑器", None),
        TooltipTargetId::DockMore => ("面板更多选项", None),
        TooltipTargetId::TerminalNew => ("新建终端", None),
        TooltipTargetId::TerminalClose => ("关闭当前终端", None),
    }
}

/// Maps each `PanelId` stripe icon to its Chinese title and toggle chord when available.
const fn stripe_panel_spec(panel: PanelId) -> (&'static str, Option<&'static str>) {
    match panel {
        PanelId::Project => ("项目", Some("Ctrl+B")),
        PanelId::Search => ("搜索", Some("Ctrl+Shift+F")),
        PanelId::Commit => ("提交", Some("Ctrl+K")),
        PanelId::Outline => ("大纲", Some("Ctrl+Shift+O")),
        PanelId::Git => ("Git 日志", None),
        PanelId::Terminal => ("终端", Some("Ctrl+J")),
        PanelId::Problems => ("问题", None),
        PanelId::Output => ("输出", None),
        PanelId::Plugins => ("插件", None),
        PanelId::Notifications => ("通知", None),
        PanelId::Preview => ("预览", None),
    }
}

/// Formats a tooltip specification as `"<label> · <shortcut>"` or plain `"<label>"`.
#[cfg(test)]
#[must_use]
pub(crate) fn format_tooltip_label(target: TooltipTargetId) -> String {
    let (label, shortcut) = tooltip_spec(target);
    match shortcut {
        Some(chord) => format!("{label} · {chord}"),
        None => label.to_owned(),
    }
}

/// Currently materialized tooltip descriptor ready for floating emission.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActiveTooltip {
    target: TooltipTargetId,
    anchor: Rect<Px>,
    label: &'static str,
    shortcut: Option<&'static str>,
    shown_gen: u64,
}

#[cfg(test)]
impl ActiveTooltip {
    /// Returns the hovered target identity.
    #[must_use]
    pub(crate) const fn target(&self) -> TooltipTargetId {
        self.target
    }

    /// Returns the generation token fenced when this tooltip was displayed.
    #[must_use]
    pub(crate) const fn shown_gen(&self) -> u64 {
        self.shown_gen
    }

    /// Formats the combined display text (`"<label> · <shortcut>"` when a chord exists).
    #[must_use]
    pub(crate) fn formatted_label(&self) -> String {
        match self.shortcut {
            Some(chord) => format!("{} · {chord}", self.label),
            None => self.label.to_owned(),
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
    pub(crate) fn on_hover_enter(
        &mut self,
        target: TooltipTargetId,
        anchor: Rect<Px>,
        now: Instant,
    ) -> u64 {
        self.tooltip_gen = self.tooltip_gen.wrapping_add(1);
        let generation = self.tooltip_gen;
        self.active = None;
        self.pending = Some(PendingTooltip {
            target,
            anchor,
            due: now + TOOLTIP_DWELL_DURATION,
            generation,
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
        let (label, shortcut) = tooltip_spec(pending.target);
        let active = ActiveTooltip {
            target: pending.target,
            anchor: pending.anchor,
            label,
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
        let pill = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(
                        row(
                            Sizing::FitContent,
                            Sizing::FitContent,
                            Edges::new(Px(4.0), Px(8.0), Px(4.0), Px(8.0)),
                            AlignItems::Center,
                        )
                        .with_gap(Px(4.0)),
                    )
                    .with_paint(
                        PaintStyle::new()
                            .with_background(ColorVal::literal(colors.popup))
                            .with_foreground(ColorVal::literal(colors.text_body))
                            .with_border_color(ColorVal::literal(colors.popup_border))
                            .with_border_widths(Edges::all(Px(1.0)))
                            .with_corner_radii(Corners::all(Px(5.0)))
                            .with_font_size(Px(11.5)),
                    )
                    .with_transition(TransitionSpec::micro()),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let label_ink = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(Px(11.5)),
                ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let chord_ink = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::literal(colors.text_dim))
                        .with_font_size(Px(11.0)),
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

/// Emits a non-blocking floating tooltip positioned via `OVERLAY_OFFSET` and `solve_anchor_point`.
///
/// Intentionally omits any scrim or click handler so underlying controls remain immediately clickable.
pub(crate) fn emit_tooltip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &TooltipStyles,
    active: &ActiveTooltip,
) {
    let est_size = estimate_tooltip_size(active.label, active.shortcut);
    let origin = solve_anchor_point(
        active.anchor,
        est_size,
        context.viewport,
        context.shell.scale_factor,
    );
    let node = key("kode/overlay/tooltip");
    writer.begin_container(node, styles.pill);
    if let Ok(ov) = LayoutOverride::new_checked(
        0.0,
        0.0,
        origin.x.0,
        origin.y.0,
        LayoutOverrideFlags::OVERLAY_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
    writer.text_static(node.child(1), styles.label_ink, active.label);
    if let Some(chord) = active.shortcut {
        let suffix = format!("· {chord}");
        writer.text_styled(node.child(2), styles.chord_ink, &suffix);
    }
    writer.end();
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
    Size::new(Px(width), Px(24.0))
}

#[cfg(test)]
mod tests;
