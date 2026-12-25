// @author kongweiguang

//! Native overflow, Settings, and close-negotiation overlay composition.

mod branch;
mod close;
pub(crate) mod context_menu;
mod explorer_menu;
mod menu;
pub(crate) mod project_switcher;
mod prompt;
mod quick_open;
mod settings;

use kpui::prelude::SlotWriter;

use super::common::RenderContext;

/// Emits overlays after the base shell so their interactive nodes paint last.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    menu::emit(writer, context);
    explorer_menu::emit(writer, context);
    if context.shell.w6.tab_menu.is_open() {
        let bindings = super::editor::tab_menu::TabContextMenuBindings {
            dismiss: Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::CloseOverlays,
            )),
            close: Some(context.routes.tab_context_action.bind(0)),
            close_others: Some(context.routes.tab_context_action.bind(1)),
            close_to_right: Some(context.routes.tab_context_action.bind(2)),
            close_saved: Some(context.routes.tab_context_action.bind(3)),
            close_all: Some(context.routes.tab_context_action.bind(4)),
            copy_path: Some(context.routes.tab_context_action.bind(5)),
            reveal_in_explorer: Some(context.routes.tab_context_action.bind(6)),
            open_in_secondary_split: Some(context.routes.tab_context_action.bind(7)),
        };
        super::editor::tab_menu::emit_tab_context_menu(
            writer,
            context,
            &context.shell.w6.tab_menu,
            bindings,
        );
    }
    let qo_actions = quick_open::QuickOpenActions {
        dismiss: Some(super::common::command_action(
            context,
            crate::workbench_app::messages::Command::CloseOverlays,
        )),
        mode_pills: [
            Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::OpenQuickOpenFiles,
            )),
            Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::OpenQuickOpenGoToLine,
            )),
            Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::OpenQuickOpenCommands,
            )),
            Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::OpenQuickOpenSymbols,
            )),
        ],
        accept_row: Some(context.routes.quick_open_accept),
        match_highlight_style: Some(context.styles.shell.editor.selection_bg),
    };
    quick_open::emit(writer, context, &context.shell.w6.quick_open, qo_actions);
    settings::emit(writer, context);
    prompt::emit(writer, context);
    close::emit(writer, context);
}
