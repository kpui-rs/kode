// @author kongweiguang
#![deny(unsafe_code)]

//! Calm top-of-editor recovery banner for documents deleted or moved on disk.
//!
//! Renders via `kpui::kit::ActionBanner` while reusing `Command::SaveActive` (which recreates
//! parent directories and clears `missing_on_disk` inside `controller/documents.rs`) and
//! `routes.close_tab` so no new message variants are needed.

use kpui::kit::{
    ActionBanner, ActionBannerButton, ActionBannerConfig, ActionBannerStyles, ActionBannerTone,
};
use kpui::prelude::{BoundAction, IconId, SlotWriter};

use super::super::common::{RenderContext, command_action, key};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

/// Stable semantic node key for the missing-on-disk recovery banner container.
pub(crate) const MISSING_BANNER_NODE_KEY: &str = "kode/editor/missing-on-disk-banner";

/// Builds the declarative `ActionBannerConfig` for a missing-on-disk active document.
pub(super) fn build_banner_config(
    notice: String,
    restore_label: String,
    restore_action: BoundAction,
    close_label: String,
    close_action: BoundAction,
) -> ActionBannerConfig {
    let a11y_label = notice.clone();
    ActionBannerConfig::new(notice)
        .with_tone(ActionBannerTone::Warning)
        .with_a11y_label(a11y_label)
        .with_leading_icon(IconId::WarningTriangle)
        .with_primary(ActionBannerButton::new(restore_label, restore_action))
        .with_dismiss(ActionBannerButton::new(close_label, close_action))
}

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

    let config = build_banner_config(
        notice,
        restore_label,
        command_action(context, Command::SaveActive),
        close_label,
        context.routes.close_tab.bind(active_tab.view_id.raw()),
    );
    let styles = ActionBannerStyles::uniform(context.styles.shell.dock.banner_bar)
        .with_container(context.styles.shell.dock.banner_bar)
        .with_leading_icon(context.styles.text.warn)
        .with_message(context.styles.text.body)
        .with_actions_row(context.styles.shell.frame.fit_row)
        .with_primary_button(restore_style)
        .with_primary_label(context.styles.text.white)
        .with_secondary_button(close_style)
        .with_secondary_label(context.styles.text.body)
        .with_dismiss_button(close_style)
        .with_dismiss_label(context.styles.text.body);

    ActionBanner::new(config).emit(writer, banner, styles);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpui::kernel::{ReduceError, Reducer, Registry, Tx, ValueState};

    fn noop(_: &mut ValueState<u64>, _: u64, _: &mut Tx) -> Result<(), ReduceError> {
        Ok(())
    }

    #[test]
    fn missing_banner_config_preserves_tone_icon_and_actions() {
        let mut registry = Registry::new();
        let domain = registry
            .domain(ValueState(0_u64), noop as Reducer<ValueState<u64>, u64>)
            .unwrap_or_else(|e| panic!("domain: {e:?}"));
        let restore_route = registry
            .route(domain.mailbox(), |v: u64| v)
            .unwrap_or_else(|e| panic!("restore route: {e:?}"));
        let close_route = registry
            .route(domain.mailbox(), |v: u64| v)
            .unwrap_or_else(|e| panic!("close route: {e:?}"));
        let restore = restore_route.bind(42);
        let close = close_route.bind(7);
        let config = build_banner_config(
            "File missing".to_owned(),
            "Save to Restore".to_owned(),
            restore,
            "Close Tab".to_owned(),
            close,
        );
        assert_eq!(config.tone(), ActionBannerTone::Warning);
        assert_eq!(config.leading_icon(), Some(IconId::WarningTriangle));
        assert_eq!(config.effective_a11y_label(), "File missing");
        let primary = config
            .primary()
            .unwrap_or_else(|| panic!("expected primary restore action"));
        assert_eq!(primary.label(), "Save to Restore");
        assert_eq!(primary.action(), restore);
        let dismiss = config
            .dismiss()
            .unwrap_or_else(|| panic!("expected dismiss close action"));
        assert_eq!(dismiss.label(), "Close Tab");
        assert_eq!(dismiss.action(), close);
    }
}
