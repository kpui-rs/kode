// @author kongweiguang
#![deny(unsafe_code)]

//! Modern, airy Welcome start page (B14).
//!
//! The information architecture is a single bounded column (or two balanced columns on wide
//! surfaces): brand header, high-frequency Start actions with real keycap hints, a scannable
//! Recent Projects list, and a restrained Quick Setup / Shortcuts footer. Every size comes from
//! `chrome/tokens.rs` and every color from the active theme palette; this view never reuses the
//! Settings form container styles (`main_col`, `grid_row`, `section_card`, `setting_row`, ...).

mod brand_mark;
#[cfg(test)]
mod tests;
mod welcome_sections;
mod welcome_styles;

use kpui::kernel::FocusSpec;
use kpui::kit::Anchored;
use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};

use self::welcome_sections::{
    MAX_NAME_CHARS, RECENT_ACTION_GAP_PX, RECENT_ACTION_SLOT_PX, apply_fixed_box,
    apply_fixed_height, apply_fixed_width, badge_index, emit_action_row, emit_footer,
    emit_icon_action, format_recent_path, horizontal_gap, initial_for, truncate_chars,
    vertical_gap,
};
use self::welcome_styles::WelcomeStyles;
use super::super::common::{RenderContext, command_action, key};
use super::helpers::compute_editor_surface_width;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::startup_view::WelcomeRouteAction;

/// Reports whether the active center tab is Kode's dedicated non-text Welcome page.
pub(crate) fn is_active(context: &RenderContext<'_>) -> bool {
    context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .is_some_and(|tab| tab.path == "Welcome")
}

/// Emits the centered Welcome start page with responsive one/two-column composition.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let editor_w = compute_editor_surface_width(context);
    let theme_id = context.shell.settings.v5.selected_theme_id.as_str();
    let styles = WelcomeStyles::new(context.styles, theme_id, editor_w, context.viewport.width.0);
    let metrics = styles.metrics;
    let root = key("kode/welcome");

    writer.begin_container(root, styles.page());
    writer.a11y(SemanticRole::Pane, &tr("welcome-pane-a11y"));
    writer.container(root.child(1), styles.stage(), |writer| {
        let content = root.child(1).child(1);
        writer.begin_container(content, styles.content());
        // A fixed width plus an overlay offset centers the page without stretching edge-to-edge.
        let _ = Anchored::apply_fixed_width(writer, metrics.content_x, 0.0, metrics.content_w);
        vertical_gap(writer, content.child(1), metrics.top_gap, styles.spacer());
        emit_header(writer, content.child(2), &styles);
        vertical_gap(
            writer,
            content.child(3),
            metrics.section_gap,
            styles.spacer(),
        );
        if metrics.two_column {
            emit_wide_body(writer, context, content.child(4), &styles);
            vertical_gap(
                writer,
                content.child(5),
                metrics.section_gap,
                styles.spacer(),
            );
            emit_footer(writer, context, content.child(6), &styles);
            vertical_gap(writer, content.child(7), metrics.top_gap, styles.spacer());
        } else {
            emit_start_section(writer, context, content.child(4), &styles, None);
            vertical_gap(
                writer,
                content.child(5),
                metrics.section_gap,
                styles.spacer(),
            );
            emit_recent_section(writer, context, content.child(6), &styles, None);
            vertical_gap(
                writer,
                content.child(7),
                metrics.section_gap,
                styles.spacer(),
            );
            emit_footer(writer, context, content.child(8), &styles);
            vertical_gap(writer, content.child(9), metrics.top_gap, styles.spacer());
        }
        writer.end();
    });
    writer.end();
}

/// Emits the Obsidian Prism K mark plus the localized product name and tagline.
fn emit_header(writer: &mut SlotWriter, node: NodeKey, styles: &WelcomeStyles<'_>) {
    let metrics = styles.metrics;
    writer.begin_container(node, styles.compact_row());
    apply_fixed_box(writer, metrics.content_w, metrics.header_h);

    let mark = node.child(1);
    let commands = brand_mark::prism_k_commands(metrics.brand_mark, styles.palette);
    writer.canvas(mark, styles.spacer(), commands);
    apply_fixed_box(writer, metrics.brand_mark, metrics.brand_mark);
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s16().0,
        styles.spacer(),
    );

    let text_col = node.child(3);
    writer.begin_container(text_col, styles.column());
    writer.text_styled(
        text_col.child(1),
        styles.brand_title(),
        &tr("welcome-brand-title"),
    );
    writer.text_styled(
        text_col.child(2),
        styles.brand_subtitle(),
        &tr("welcome-brand-subtitle"),
    );
    writer.end();
    writer.end();
}

/// Emits the wide two-column body: Start on the left, Recent Projects on the right.
fn emit_wide_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    let metrics = styles.metrics;
    let start_w = (metrics.content_w * 0.42).max(tokens::EDITOR_MIN_W.min(metrics.content_w));
    writer.begin_container(node, styles.row());
    apply_fixed_height(writer, metrics.columns_h);
    emit_start_section(writer, context, node.child(1), styles, Some(start_w));
    horizontal_gap(writer, node.child(2), metrics.section_gap, styles.spacer());
    emit_recent_section(writer, context, node.child(3), styles, None);
    writer.end();
}

/// Emits the high-frequency Start action list with real shortcut keycaps.
fn emit_start_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    fixed_width: Option<f32>,
) {
    let actions: [(KodeIcon, &str, Command, Option<&str>); 6] = [
        (
            KodeIcon::NewFile,
            "welcome-action-new-file",
            Command::NewFile,
            Some("file.new"),
        ),
        (
            KodeIcon::FolderOpen,
            "welcome-action-open-folder",
            Command::OpenFolderDialog,
            None,
        ),
        (
            KodeIcon::File,
            "welcome-action-open-file",
            Command::OpenQuickOpenFiles,
            Some("quickopen.files"),
        ),
        (
            KodeIcon::GitBranch,
            "welcome-action-clone-repo",
            Command::OpenQuickOpenCommands,
            None,
        ),
        (
            KodeIcon::Search,
            "welcome-action-command-palette",
            Command::OpenQuickOpenCommands,
            Some("quickopen.actions"),
        ),
        (
            KodeIcon::Settings,
            "welcome-action-settings",
            Command::ToggleSettings,
            Some("view.settings"),
        ),
    ];

    writer.begin_container(node, styles.column());
    if let Some(width) = fixed_width {
        apply_fixed_width(writer, width);
    }
    writer.text_styled(
        node.child(1),
        styles.section_title(),
        &tr("welcome-section-start"),
    );
    vertical_gap(
        writer,
        node.child(2),
        tokens::spacing().s6().0,
        styles.spacer(),
    );
    for (idx, (icon, label_key, command, shortcut_id)) in actions.into_iter().enumerate() {
        let label = tr(label_key);
        emit_action_row(
            writer,
            node.child(10 + idx as u64),
            styles,
            icon,
            &label,
            shortcut_id,
            command_action(context, command),
        );
    }
    writer.end();
}

/// Emits the Recent Projects list with avatars, clean paths, and fixed Pin/Remove slots.
fn emit_recent_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    fixed_width: Option<f32>,
) {
    writer.begin_container(node, styles.column());
    if let Some(width) = fixed_width {
        apply_fixed_width(writer, width);
    }
    writer.text_styled(
        node.child(1),
        styles.section_title(),
        &tr("welcome-section-recent"),
    );
    vertical_gap(
        writer,
        node.child(2),
        tokens::spacing().s6().0,
        styles.spacer(),
    );

    let total = context.recent_workspaces.len();
    if total == 0 {
        writer.begin_container(node.child(3), styles.compact_row());
        writer.icon_source(
            node.child(3).child(1),
            KodeIcon::FolderOpen.source(),
            styles.muted(),
        );
        horizontal_gap(
            writer,
            node.child(3).child(2),
            tokens::spacing().s8().0,
            styles.spacer(),
        );
        writer.text_styled(
            node.child(3).child(3),
            styles.dim(),
            &tr("welcome-recent-empty"),
        );
        writer.end();
        writer.end();
        return;
    }

    let visible = styles.metrics.visible_recent_rows(total);
    for (idx, entry) in context.recent_workspaces.iter().take(visible).enumerate() {
        emit_recent_row(writer, context, node.child(10 + idx as u64), styles, entry);
    }
    if styles.metrics.recent_overflow(total) {
        vertical_gap(
            writer,
            node.child(90),
            tokens::spacing().s4().0,
            styles.spacer(),
        );
        emit_action_row(
            writer,
            node.child(91),
            styles,
            KodeIcon::MoreHorizontal,
            &tr("welcome-recent-more"),
            None,
            command_action(context, Command::ToggleProjectPopup),
        );
    }
    writer.end();
}

/// Emits one recent-project row; Pin and Remove keep equal fixed slots whether pinned or not.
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

    writer.begin_container(node, styles.recent_row());
    apply_fixed_height(writer, styles.metrics.recent_row_h);
    writer.on_click(open_action);
    writer.on_key_event(open_action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::Button, &entry.display_name);

    let badges = styles.project_badges();
    let badge = &badges[badge_index(&entry.path) % badges.len()];
    writer.container(node.child(1), badge.container, |writer| {
        writer.text_styled(
            node.child(1).child(1),
            badge.text,
            &initial_for(&entry.display_name),
        );
    });
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s8().0,
        styles.spacer(),
    );
    writer.container(node.child(3), styles.recent_text(), |writer| {
        writer.text_styled(
            node.child(3).child(1),
            styles.body(),
            &truncate_chars(&entry.display_name, MAX_NAME_CHARS),
        );
        writer.text_styled(
            node.child(3).child(2),
            styles.dim(),
            &format_recent_path(&entry.path),
        );
    });
    writer.begin_container(node.child(4), styles.spacer());
    writer.end();

    emit_recent_actions(
        writer,
        node.child(5),
        styles,
        pin_ink,
        pin_action,
        &pin_label,
        remove_action,
        &remove_label,
    );
    writer.end();
}

/// Emits the fixed-width Pin/Remove slot group shared by every recent row.
#[allow(
    clippy::too_many_arguments,
    reason = "Recent row actions pass the already-bound pin and remove routes explicitly"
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
        IconId::Tag,
        pin_ink,
        pin_action,
        SemanticRole::ToggleButton,
        pin_label,
    );
    emit_icon_action(
        writer,
        node.child(2),
        styles,
        IconId::Close,
        styles.dim(),
        remove_action,
        SemanticRole::Button,
        remove_label,
    );
    writer.end();
}
