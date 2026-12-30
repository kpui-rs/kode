// @author kongweiguang
#![deny(unsafe_code)]

//! Calm top-of-editor recovery banner for documents deleted or moved on disk.
//!
//! Reuses `Command::SaveActive` (which recreates parent directories and clears `missing_on_disk`
//! inside `controller/documents.rs`) and `routes.close_tab` so no new message variants are needed.

use kpui::prelude::{SemanticRole, SlotWriter};

use super::super::common::{RenderContext, command_action, key, spacer, text_button};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

/// Stable semantic node key for the missing-on-disk recovery banner container.
pub(crate) const MISSING_BANNER_NODE_KEY: &str = "kode/editor/missing-on-disk-banner";

/// Emits the missing-on-disk recovery banner directly below the tab bar when the active tab's
/// backing file is missing on disk. Emits zero nodes for normal open files.
pub(super) fn emit_if_active(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.missing_on_disk_views.is_empty() {
        return;
    }
    let Some(active_tab) = context.view.tabs.iter().find(|tab| tab.active) else {
        return;
    };
    if !context
        .missing_on_disk_views
        .contains(&active_tab.view_id.raw())
    {
        return;
    }
    let banner = key(MISSING_BANNER_NODE_KEY);
    let notice = tr("editor-missing-on-disk-notice");
    let restore_label = tr("editor-missing-on-disk-restore");
    let close_label = tr("editor-missing-on-disk-close");
    let restore_style = context.styles.shell.controls.button_for(&restore_label, true);
    let close_style = context.styles.shell.controls.button_for(&close_label, false);

    writer.begin_container(banner, context.styles.shell.git_diff.diff_fold_bar);
    writer.a11y(SemanticRole::Pane, &notice);
    writer.icon_source(
        banner.child(1),
        KodeIcon::WarningTriangle.source(),
        context.styles.text.warn,
    );
    writer.text_styled(banner.child(2), context.styles.text.body, &notice);
    spacer(writer, context, banner.child(3));
    text_button(
        writer,
        banner.child(4),
        restore_style,
        &restore_label,
        context.styles.text.white,
        command_action(context, Command::SaveActive),
    );
    text_button(
        writer,
        banner.child(5),
        close_style,
        &close_label,
        context.styles.text.body,
        context.routes.close_tab.bind(active_tab.view_id.raw()),
    );
    writer.end();
}
