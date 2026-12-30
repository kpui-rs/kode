// @author kongweiguang

//! Shared emission context and full-hit-target native button helpers.

use crate::icons::KodeIcon;
use std::cell::RefCell;

use kode_core::workspace::GitFileStatus;
use kpui::prelude::{BoundAction, NodeKey, Px, Size, SlotWriter, StyleId};

use crate::workbench_app::chrome::ChromeStyles;
use crate::workbench_app::messages::{Command, WorkbenchRoutes};
use crate::workbench_app::model::WorkbenchView;
use crate::workbench_app::shell_state::{DockArea, DrawerMode, PanelId, PathInterner, ShellState};

/// Short-lived read-only emission inputs; no application declaration inherits these lifetimes.
#[derive(Clone, Copy)]
pub(crate) struct RenderContext<'a> {
    pub(crate) styles: &'a ChromeStyles,
    pub(crate) editor_font_tier: &'a crate::workbench_app::chrome::EditorFontTier,
    pub(crate) routes: &'a WorkbenchRoutes,
    pub(crate) view: &'a WorkbenchView,
    pub(crate) shell: &'a ShellState,
    pub(crate) paths: &'a RefCell<PathInterner>,
    pub(crate) viewport: Size<Px>,
    pub(crate) drawer: DrawerMode,
    pub(crate) diff_toolbar: bool,
    pub(crate) left_visible: bool,
    pub(crate) right_visible: bool,
    pub(crate) has_commit_changes: bool,
    pub(crate) notice: Option<&'a str>,
    pub(crate) tab_spaces: u8,
    pub(crate) editor_selection: Option<(u64, u64)>,
    pub(crate) editor_bracket_pair: Option<(u64, u64)>,
    pub(crate) editor_find_matches: &'a [(u64, u64)],
    pub(crate) editor_active_find: Option<(u64, u64)>,
    pub(crate) terminal_selection: Option<&'a crate::workbench_app::terminal::TerminalSelection>,
    pub(crate) recent_workspaces: &'a [kode_core::RecentWorkspaceEntry],
    pub(crate) workspace_root: &'a str,
    pub(crate) split_secondary: Option<&'a crate::workbench_app::controller::SecondaryPaneView>,
    pub(crate) lsp_bridge: Option<&'a crate::workbench_app::lsp_bridge::LspBridge>,
    pub(crate) w10: Option<&'a crate::workbench_app::messages::chrome_layout::W10State>,
    pub(crate) ime_composition: Option<&'a kpui::types::ImeComposition>,
    pub(crate) diagnostics_fanout: Option<&'a crate::workbench_app::lsp::DiagnosticsFanoutSnapshot>,
    pub(crate) lsp_manager_snapshot:
        Option<&'a crate::workbench_app::services::lsp_manager::LspManagerSnapshot>,
    pub(crate) formatter_snapshot:
        Option<&'a crate::workbench_app::services::format_service::FormatServiceSnapshot>,
    pub(crate) plugin_snapshot:
        Option<&'a crate::workbench_app::services::plugin_service::PluginServiceSnapshot>,
    pub(crate) missing_on_disk_views: &'a [u64],
}

impl RenderContext<'_> {
    /// Interns dynamic path text without panicking on a reentrant host borrow.
    pub(crate) fn intern(&self, path: &str) -> u64 {
        self.paths
            .try_borrow_mut()
            .map(|mut paths| paths.intern(path))
            .unwrap_or(0)
    }

    /// Interns a `(path, line, col)` jump target for Search/Outline/Problems rows.
    pub(crate) fn intern_location(&self, path: &str, line: u64, col: u64) -> u64 {
        self.paths
            .try_borrow_mut()
            .map(|mut paths| paths.intern_location(path, line, col))
            .unwrap_or(0)
    }
}

/// Creates a stable semantic node identity for parent-local reconciliation.
pub(crate) const fn key(value: &'static str) -> NodeKey {
    NodeKey::from_str(value)
}

/// Binds a panel click through the route for its current dock destination.
pub(crate) fn panel_action(context: &RenderContext<'_>, panel: PanelId) -> BoundAction {
    match context.shell.placement(panel).zone.dock_area() {
        DockArea::Left => context.routes.toggle_left.bind(panel.raw()),
        DockArea::Right => context.routes.toggle_right.bind(panel.raw()),
        DockArea::Bottom => context.routes.toggle_bottom.bind(panel.raw()),
    }
}

/// Binds one shared command payload.
pub(crate) fn command_action(context: &RenderContext<'_>, command: Command) -> BoundAction {
    context.routes.command.bind(command.raw())
}

/// Binds one WP-G3 command payload strictly inside raw IDs `140..=179`.
pub(crate) fn g3_action(
    context: &RenderContext<'_>,
    command: crate::workbench_app::messages::G3Command,
) -> BoundAction {
    context.routes.command.bind(command.raw())
}

/// Emits an icon button whose full container, not only its glyph, owns the click binding.
pub(crate) fn icon_button(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: StyleId,
    icon: impl Into<KodeIcon>,
    icon_style: StyleId,
    action: BoundAction,
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.icon_source(node.child(1), icon.into().source(), icon_style);
    writer.end();
}

/// Emits an icon button with an explicit accessibility role and human-readable label.
pub(crate) fn icon_button_a11y(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: StyleId,
    icon: impl Into<KodeIcon>,
    icon_style: StyleId,
    action: BoundAction,
    a11y: (kpui::prelude::SemanticRole, &str),
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(a11y.0, a11y.1);
    writer.icon_source(node.child(1), icon.into().source(), icon_style);
    writer.end();
}

/// Emits an open `IconSource` button whose full container owns the click binding.
pub(crate) fn icon_source_button(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: StyleId,
    icon: kpui::render::IconSource,
    icon_style: StyleId,
    action: BoundAction,
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.icon_source(node.child(1), icon, icon_style);
    writer.end();
}

/// Emits an open `IconSource` button with an explicit accessibility role and label.
pub(crate) fn icon_source_button_a11y(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: StyleId,
    icon: kpui::render::IconSource,
    icon_style: StyleId,
    action: BoundAction,
    a11y: (kpui::prelude::SemanticRole, &str),
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(a11y.0, a11y.1);
    writer.icon_source(node.child(1), icon, icon_style);
    writer.end();
}

/// Emits a text button with the same full-container interaction contract.
pub(crate) fn text_button(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: StyleId,
    label: &str,
    label_style: StyleId,
    action: BoundAction,
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(kpui::prelude::SemanticRole::Button, label);
    writer.text_styled(node.child(1), label_style, label);
    writer.end();
}

/// Emits a flexible spacer between leading and trailing chrome groups.
pub(crate) fn spacer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.frame.spacer);
    writer.end();
}

/// Maps live Git status to its exact v7 badge foreground.
pub(crate) const fn git_style(context: &RenderContext<'_>, status: GitFileStatus) -> StyleId {
    let text = &context.styles.text;
    match status {
        GitFileStatus::Added | GitFileStatus::Untracked => text.git_a,
        GitFileStatus::Deleted => text.git_d,
        GitFileStatus::Conflict => text.error,
        _ => text.git_m,
    }
}

/// Returns a stable child key for a panel identity.
pub(crate) const fn panel_key(panel: PanelId) -> NodeKey {
    key("kode/panel").child(panel.raw())
}
