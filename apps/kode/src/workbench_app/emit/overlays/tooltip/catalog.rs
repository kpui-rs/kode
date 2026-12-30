// @author kongweiguang
#![deny(unsafe_code)]

//! Tooltip target catalog mapping workbench controls and Explorer rows to Fluent specs.

use crate::workbench_app::shell_state::PanelId;

/// Stable identifier for every pure-icon button and compacted Explorer row tooltip.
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
    /// Compacted or truncated Explorer row identified by its stable `RowKey` value.
    ExplorerRow(u64),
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
    /// Per-hunk center-gutter revert/unstage chevron arrow keyed by `HunkId` raw value.
    DiffRevertHunkArrow(u64),
    /// Per-hunk center-gutter stage/unstage checkbox keyed by `HunkId` raw value.
    DiffStageHunkCheckbox(u64),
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
    // Dynamic plugin status bar items
    PluginStatusItem(usize),
    /// Dynamic Git Blame annotation cell keyed by 1-based physical line number.
    BlameGutterLine(u64),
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
        // Dynamic path tooltips resolve directly from `context.view.explorer_rows`.
        TooltipTargetId::ExplorerRow(_) => ("", None),
        TooltipTargetId::DiffPrevHunk => ("common-tooltip-diff-prev-hunk", Some("Shift+F7")),
        TooltipTargetId::DiffNextHunk => ("common-tooltip-diff-next-hunk", Some("F7")),
        TooltipTargetId::DiffPrevFile => ("common-tooltip-diff-prev-file", None),
        TooltipTargetId::DiffNextFile => ("common-tooltip-diff-next-file", None),
        TooltipTargetId::DiffLayoutSideBySide => ("common-tooltip-diff-side-by-side", None),
        TooltipTargetId::DiffLayoutTopBottom => ("common-tooltip-diff-top-bottom", None),
        TooltipTargetId::DiffLayoutUnified => ("common-tooltip-diff-unified", None),
        TooltipTargetId::DiffIgnoreWhitespace => ("common-tooltip-diff-ignore-ws", None),
        TooltipTargetId::DiffJumpToSource => ("common-tooltip-diff-jump-source", Some("F4")),
        TooltipTargetId::DiffClose => ("common-tooltip-diff-close", Some("Esc")),
        TooltipTargetId::DiffRevertHunkArrow(_) => ("git-diff-revert-hunk", None),
        TooltipTargetId::DiffStageHunkCheckbox(_) => ("git-diff-stage-hunk", None),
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
        // Dynamic plugin tooltips resolve from the active contribution snapshot.
        TooltipTargetId::PluginStatusItem(_) => ("", None),
        // Dynamic blame tooltips resolve from committed line blame metadata.
        TooltipTargetId::BlameGutterLine(_) => ("", None),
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
