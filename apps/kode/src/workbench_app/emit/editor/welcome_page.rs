// @author kongweiguang
#![deny(unsafe_code)]

//! Minimalist centered Welcome page showing two clean columns (Start and Recent) plus a subtle
//! shortcut hint line.
//!
//! Layout positions the two columns comfortably inside the editor surface with generous
//! margins and collapses cleanly to a single column below `620px`. Only real wired actions
//! are emitted; brand-banner and setup-footer clutter are intentionally omitted.

#[cfg(test)]
mod tests;
mod welcome_sections;
mod welcome_styles;

use kpui::kernel::FocusSpec;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use self::welcome_sections::{
    MAX_NAME_CHARS, RECENT_ACTION_GAP_PX, RECENT_ACTION_SLOT_PX, apply_fixed_box,
    apply_fixed_height, apply_fixed_width, emit_icon_action, emit_more_link_row,
    emit_start_link_row, format_recent_parent_dir, horizontal_gap, truncate_chars, vertical_gap,
};
use self::welcome_styles::{COLUMN_GAP_PX, WelcomeStyles};
use super::super::common::{RenderContext, command_action, key};
use super::helpers::compute_editor_surface_width;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::{STATUS_HEIGHT, TAB_HEIGHT, TOP_BAR};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DrawerMode, split_bottom_height};
use crate::workbench_app::startup_view::WelcomeRouteAction;

/// Reports whether the center editor should display Kode's centered Welcome / Empty view.
///
/// Covers both the explicit synthetic Welcome tab and any empty zero-tab state (initial empty
/// workspace or right after closing the last tab) so stray top-left prompts can never appear.
pub(crate) fn is_active(context: &RenderContext<'_>) -> bool {
    if context.view.tabs.is_empty() {
        return true;
    }
    if !context.view.has_active_document && context.view.editor_error.is_none() {
        return true;
    }
    context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .is_some_and(|tab| tab.path == "Welcome")
}

/// Computes approximate visible editor surface height for vertical centering.
fn compute_editor_surface_height(context: &RenderContext<'_>) -> f32 {
    let vh = context.viewport.height.0;
    let bottom_h = if context.drawer == DrawerMode::Split {
        split_bottom_height(vh, context.diff_toolbar)
    } else {
        0.0
    };
    (vh - TOP_BAR - TAB_HEIGHT - STATUS_HEIGHT - bottom_h).max(160.0)
}

/// Emits the minimalist centered Welcome page with Start and Recent columns only.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let editor_w = compute_editor_surface_width(context);
    let editor_h = compute_editor_surface_height(context);
    emit_sized(writer, context, key("kode/welcome"), editor_w, editor_h);
}

/// Emits the centered Welcome / Empty view sized for an explicit surface (single or split pane).
pub(crate) fn emit_sized(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    root: NodeKey,
    editor_w: f32,
    editor_h: f32,
) {
    let styles = WelcomeStyles::new(
        context.styles,
        editor_w,
        editor_h,
        context.recent_workspaces.len(),
    );
    let metrics = styles.metrics;

    writer.begin_container(root, styles.page());
    writer.a11y(SemanticRole::Pane, &tr("welcome-pane-a11y"));
    // Center in normal flow via a spacer + FIXED_W instead of OVERLAY_OFFSET so Welcome
    // content never escapes into kpui's deferred overlay pass above modals/scrims.
    writer.container(root.child(1), styles.compact_row(), |writer| {
        horizontal_gap(
            writer,
            root.child(1).child(1),
            metrics.content_x,
            styles.spacer(),
        );
        let content = root.child(1).child(2);
        writer.begin_container(content, styles.content());
        apply_fixed_width(writer, metrics.content_w);
        vertical_gap(writer, content.child(1), metrics.top_gap, styles.spacer());
        if metrics.two_column {
            emit_two_columns(writer, context, content.child(2), &styles);
        } else {
            emit_start_section(writer, context, content.child(2), &styles, None);
            vertical_gap(
                writer,
                content.child(3),
                metrics.section_gap,
                styles.spacer(),
            );
            emit_recent_section(writer, context, content.child(4), &styles, None);
        }
        vertical_gap(writer, content.child(5), 24.0, styles.spacer());
        writer.text_styled(
            content.child(6),
            styles.dim(),
            "Double Shift  ·  Ctrl+Shift+N  ·  Ctrl+Alt+S",
        );
        writer.end();
    });
    writer.end();
}

/// Emits the side-by-side Start and Recent columns with equal height so headings top-align.
fn emit_two_columns(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    let metrics = styles.metrics;
    writer.begin_container(node, styles.compact_row());
    apply_fixed_box(writer, metrics.content_w, metrics.columns_h);
    emit_start_section(
        writer,
        context,
        node.child(1),
        styles,
        Some((metrics.start_w, metrics.columns_h)),
    );
    horizontal_gap(writer, node.child(2), COLUMN_GAP_PX, styles.spacer());
    emit_recent_section(
        writer,
        context,
        node.child(3),
        styles,
        Some((metrics.recent_w, metrics.columns_h)),
    );
    writer.end();
}

/// Emits the Start column containing only real, wired workspace actions.
fn emit_start_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    fixed_box: Option<(f32, f32)>,
) {
    let actions: [(KodeIcon, &str, Command); 3] = [
        (
            KodeIcon::NewFile,
            "welcome-action-new-file",
            Command::NewFile,
        ),
        (
            KodeIcon::File,
            "welcome-action-open-file",
            Command::OpenQuickOpenFiles,
        ),
        (
            KodeIcon::FolderOpen,
            "welcome-action-open-folder",
            Command::OpenFolderDialog,
        ),
    ];

    writer.begin_container(node, styles.column());
    if let Some((width, height)) = fixed_box {
        apply_fixed_box(writer, width, height);
    }
    writer.text_styled(
        node.child(1),
        styles.section_heading(),
        &tr("welcome-section-start"),
    );
    vertical_gap(
        writer,
        node.child(2),
        styles.metrics.heading_gap,
        styles.spacer(),
    );
    for (idx, (icon, label_key, command)) in actions.into_iter().enumerate() {
        let label = tr(label_key);
        emit_start_link_row(
            writer,
            node.child(10 + idx as u64),
            styles,
            icon,
            &label,
            command_action(context, command),
        );
    }
    writer.end();
}

/// Emits the Recent column with compact single-line project name + muted directory rows.
fn emit_recent_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    fixed_box: Option<(f32, f32)>,
) {
    writer.begin_container(node, styles.column());
    if let Some((width, height)) = fixed_box {
        apply_fixed_box(writer, width, height);
    }
    writer.text_styled(
        node.child(1),
        styles.section_heading(),
        &tr("welcome-section-recent"),
    );
    vertical_gap(
        writer,
        node.child(2),
        styles.metrics.heading_gap,
        styles.spacer(),
    );

    let total = context.recent_workspaces.len();
    if total == 0 {
        writer.text_styled(node.child(3), styles.dim(), &tr("welcome-recent-empty"));
        writer.end();
        return;
    }

    let visible = styles.metrics.visible_recent_rows(total);
    for (idx, entry) in context.recent_workspaces.iter().take(visible).enumerate() {
        emit_recent_row(writer, context, node.child(10 + idx as u64), styles, entry);
    }
    if styles.metrics.recent_overflow(total) {
        vertical_gap(writer, node.child(90), 4.0, styles.spacer());
        emit_more_link_row(
            writer,
            node.child(91),
            styles,
            &tr("welcome-recent-more"),
            command_action(context, Command::ToggleProjectPopup),
        );
    }
    writer.end();
}

/// Emits one compact single-line recent row: accent project name, muted directory, fixed actions.
fn emit_recent_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    entry: &kode_core::RecentWorkspaceEntry,
) {
    let path_id = context.intern(&entry.path);
    let open_action = context.routes.open_recent_project.bind(path_id);
    let pin_action = context
        .routes
        .welcome_action
        .bind(WelcomeRouteAction::TogglePinRecent(path_id).encode());
    let remove_action = context
        .routes
        .welcome_action
        .bind(WelcomeRouteAction::RemoveRecent(path_id).encode());
    let pin_label = tr(if entry.pinned {
        "common-recent-unpin"
    } else {
        "common-recent-pin"
    });
    let remove_label = tr("common-recent-remove");
    let pin_ink = if entry.pinned {
        styles.accent()
    } else {
        styles.dim()
    };

    writer.begin_container(node, styles.link_row());
    apply_fixed_height(writer, styles.metrics.recent_row_h);
    writer.on_click(open_action);
    writer.on_key_event(open_action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::Button, &entry.display_name);

    writer.text_styled(
        node.child(1),
        styles.accent(),
        &truncate_chars(&entry.display_name, MAX_NAME_CHARS),
    );
    writer.text_styled(
        node.child(2),
        styles.dim(),
        &format_recent_parent_dir(&entry.path),
    );
    writer.begin_container(node.child(3), styles.spacer());
    writer.end();

    emit_recent_actions(
        writer,
        node.child(4),
        styles,
        pin_ink,
        pin_action,
        &pin_label,
        remove_action,
        &remove_label,
    );
    writer.end();
}

/// Emits the fixed-width Pin/Remove slot group so row layout stays stable across states.
#[allow(
    clippy::too_many_arguments,
    reason = "Recent row actions pass already-bound pin and remove routes explicitly"
)]
fn emit_recent_actions(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    pin_ink: kpui::prelude::StyleId,
    pin_action: kpui::prelude::BoundAction,
    pin_label: &str,
    remove_action: kpui::prelude::BoundAction,
    remove_label: &str,
) {
    writer.begin_container(node, styles.compact_row());
    apply_fixed_width(writer, RECENT_ACTION_SLOT_PX * 2.0 + RECENT_ACTION_GAP_PX);
    emit_icon_action(
        writer,
        node.child(1),
        styles,
        KodeIcon::Tag,
        pin_ink,
        pin_action,
        SemanticRole::ToggleButton,
        pin_label,
    );
    emit_icon_action(
        writer,
        node.child(2),
        styles,
        KodeIcon::Close,
        styles.dim(),
        remove_action,
        SemanticRole::Button,
        remove_label,
    );
    writer.end();
}
