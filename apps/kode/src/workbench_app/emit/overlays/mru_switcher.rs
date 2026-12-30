// @author kongweiguang
#![deny(unsafe_code)]

//! Centered `Ctrl+Tab` / `Ctrl+Shift+Tab` MRU tab switcher overlay.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::common::{RenderContext, command_action, spacer};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::TabView;

/// Stable semantic keys for the MRU switcher overlay scrim and centered card.
pub(crate) const MRU_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/editor/mru/scrim");
pub(crate) const MRU_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/mru/card");

/// Emits the centered MRU tab switcher when `Ctrl+Tab` cycling is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let tab_ui = &context.shell.w6.tabs_ui;
    if !tab_ui.mru_overlay_open {
        return;
    }
    let ordered = build_mru_tab_list(&context.view.tabs, tab_ui.mru.ordered());
    if ordered.is_empty() {
        return;
    }
    let selected = tab_ui
        .mru
        .cycling_index()
        .unwrap_or(0)
        .min(ordered.len().saturating_sub(1));

    writer.begin_container(MRU_SCRIM_KEY, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(writer, 0.0, 0.0, context.viewport.width.0.max(1.0), context.viewport.height.0.max(1.0));
    writer.on_click(command_action(context, Command::CloseOverlays));
    writer.begin_container(MRU_CARD_KEY, context.styles.shell.editor.mru_card);
    writer.on_click(command_action(context, Command::Noop));
    for (idx, tab) in ordered.iter().enumerate() {
        let row_key = MRU_CARD_KEY.child(10 + idx as u64);
        let row_style = if idx == selected {
            context.styles.shell.editor.mru_row_selected
        } else {
            context.styles.shell.editor.mru_row
        };
        writer.begin_container(row_key, row_style);
        writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
        writer.icon_source(row_key.child(1), KodeIcon::File.source(), context.styles.text.muted);
        let tab_label = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
        writer.text_styled(row_key.child(2), context.styles.text.body, &tab_label);
        if !tab.path.is_empty() && tab.path != tab.label {
            writer.text_styled(row_key.child(3), context.styles.text.dim, &tab.path);
        }
        spacer(writer, context, row_key.child(4));
        if tab.dirty {
            writer.begin_container(row_key.child(5), context.styles.shell.editor.tab_dirty_dot);
            writer.end();
        }
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Orders live tabs according to `mru_scopes`, appending any untracked tabs at the end.
pub(crate) fn build_mru_tab_list<'a>(
    live_tabs: &'a [TabView],
    mru_scopes: &[kpui::types::ScopeId],
) -> Vec<&'a TabView> {
    let mut out = Vec::with_capacity(live_tabs.len());
    for scope in mru_scopes {
        let raw_view = scope.raw().saturating_sub(1);
        if let Some(tab) = live_tabs.iter().find(|t| t.view_id.raw() == raw_view) {
            out.push(tab);
        }
    }
    for tab in live_tabs {
        if !out.iter().any(|existing| existing.view_id == tab.view_id) {
            out.push(tab);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::services::ViewId;
    use kpui::types::ScopeId;

    #[test]
    fn mru_list_orders_tracked_first_and_appends_untracked() {
        let tabs = vec![
            TabView {
                view_id: ViewId::new(1),
                label: "a.rs".to_string(),
                path: "src/a.rs".to_string(),
                active: false,
                dirty: false,
                markdown: false,
            },
            TabView {
                view_id: ViewId::new(2),
                label: "b.rs".to_string(),
                path: "src/b.rs".to_string(),
                active: true,
                dirty: true,
                markdown: false,
            },
            TabView {
                view_id: ViewId::new(3),
                label: "c.rs".to_string(),
                path: "src/c.rs".to_string(),
                active: false,
                dirty: false,
                markdown: false,
            },
        ];
        let ordered = build_mru_tab_list(&tabs, &[ScopeId::from_raw(3), ScopeId::from_raw(4)]);
        let ids: Vec<u64> = ordered.iter().map(|t| t.view_id.raw()).collect();
        assert_eq!(ids, vec![2, 3, 1]);
    }
}
