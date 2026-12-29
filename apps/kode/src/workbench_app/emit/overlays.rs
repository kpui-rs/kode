// @author kongweiguang

//! Native overflow, Settings, and close-negotiation overlay composition.

mod branch;
pub(crate) mod branch_actions;
mod close;
pub(crate) mod context_menu;
pub(crate) mod explorer_menu;
pub(crate) mod find_in_files_dialog;
pub(crate) mod floating_picker;
pub(crate) mod interactive_rebase;
pub(crate) mod keymap_settings;
pub(crate) mod lsp_popups;
mod menu;
pub(crate) mod modal_dialog;
pub(crate) mod mru_switcher;
pub(crate) mod perf_hud;
pub(crate) mod plugin_consent;
pub(crate) mod project_switcher;
mod prompt;
pub(crate) mod push_preview;
mod quick_open;
pub(crate) mod settings;
pub(crate) mod shortcuts_modal;
pub(crate) mod stripe_menu;
pub(crate) mod terminal_menu;
pub(crate) mod toasts;
pub(crate) mod tooltip;

use kpui::prelude::SlotWriter;

use super::common::RenderContext;
use super::editor::ime_preedit::display_row_offset;

/// Emits overlays after the base shell so their interactive nodes paint last.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let _emit_guard = crate::workbench_app::telemetry::EmitPhaseGuard::enter();
    menu::emit(writer, context);
    terminal_menu::emit(writer, context);
    explorer_menu::emit(writer, context);
    context_menu::emit_editor_menu(writer, context);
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
            close_to_left: Some(context.routes.tab_context_action.bind(8)),
            toggle_pin: Some(context.routes.tab_context_action.bind(9)),
            rename: Some(context.routes.tab_context_action.bind(10)),
            split_down: Some(context.routes.tab_context_action.bind(11)),
            move_to_new_window: Some(context.routes.tab_context_action.bind(12)),
            copy_relative_path: Some(context.routes.tab_context_action.bind(13)),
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
        keep_open_toggle: Some(
            context.routes.welcome_action.bind(
                crate::workbench_app::startup_view::WelcomeRouteAction::ToggleQuickOpenKeepOpen
                    .encode(),
            ),
        ),
        match_highlight_style: Some(context.styles.shell.editor.selection_bg),
    };
    quick_open::emit(writer, context, &context.shell.w6.quick_open, qo_actions);
    emit_picker_and_rebase_overlays(writer, context);
    emit_lsp_overlays(writer, context);
    super::bottom::git_log::emit_overlays(writer, context);
    settings::emit(writer, context);
    emit_after_settings(writer, context);
    emit_w10_overlays(writer, context);
    push_preview::emit(writer, context);
    mru_switcher::emit(writer, context);
    emit_feedback_overlays(writer, context);
    prompt::emit(writer, context);
    close::emit(writer, context);
    perf_hud::emit_perf_hud(writer, context, &context.shell.w6.telemetry);
}

/// Paints recorder and status pickers after Settings so their actions remain reachable.
fn emit_after_settings(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.shell.w6.floating_picker.recorder.active {
        keymap_settings::emit_key_chord_recorder_modal(
            writer,
            context,
            &context.shell.w6.floating_picker.recorder,
            Some(context.routes.w10.confirm_key_recorder.bind(0)),
            Some(context.routes.w10.cancel_key_recorder.bind(0)),
        );
    }
    super::statusbar::pickers::emit_open_picker(
        writer,
        context,
        &context.styles.statusbar,
        &context.shell.statusbar_picker,
    );
}

/// Emits the Floating Picker, Find in Files, and Interactive Rebase overlays.
#[cold]
#[inline(never)]
fn emit_picker_and_rebase_overlays(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let close = super::common::command_action(
        context,
        crate::workbench_app::messages::Command::CloseOverlays,
    );
    if context.shell.w6.floating_picker.open {
        floating_picker::emit_floating_picker(
            writer,
            context,
            &context.shell.w6.floating_picker,
            floating_picker::FloatingPickerActions {
                dismiss: Some(close),
                accept_row: Some(context.routes.quick_open_accept),
                rebind_gear: None,
            },
        );
    }
    emit_find_in_files_overlay(writer, context);
    if let Some(rebase) = context.shell.w6.rebase_dialog.as_ref() {
        let w10_routes = &context.routes.w10;
        interactive_rebase::emit_interactive_rebase_dialog(
            writer,
            context,
            super::common::key("kode/overlay/interactive_rebase"),
            rebase,
            interactive_rebase::InteractiveRebaseRoutes {
                select_row: Some(w10_routes.rebase_select_row),
                cycle_action: Some(w10_routes.rebase_cycle_action),
                move_up: Some(w10_routes.rebase_move_up),
                move_down: Some(w10_routes.rebase_move_down),
                confirm: Some(w10_routes.rebase_confirm),
                cancel: Some(close),
            },
        );
    }
}

/// Emits the IDEA-style floating `Find in Files` dialog inside a centered dismissible scrim.
#[cold]
#[inline(never)]
fn emit_find_in_files_overlay(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.w6.find_in_files_open {
        return;
    }
    let geom = find_in_files_dialog::FindDialogGeometry::default_for_viewport(
        context.viewport.width.0,
        context.viewport.height.0,
    );
    // Use `settings_card` (`grow_max(800x560)`, zero padding, `Overflow::Clip`, popup border)
    // instead of `controls.dialog` (`grow_max(420.0)`), which clamped the modal to 420px off-center.
    // `controls.scrim` applies `padding(12.0)`, so compensate when passing overlay offsets
    // relative to the scrim content box to land the modal dead-center in the viewport.
    use crate::workbench_app::chrome::tokens::SCRIM_PAD_PX;
    let card_w = geom.width.min(800.0);
    let card_h = geom.height.min(560.0);
    let x = ((context.viewport.width.0 - card_w) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let y = ((context.viewport.height.0 - card_h) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let dismiss = super::common::command_action(
        context,
        crate::workbench_app::messages::Command::CloseOverlays,
    );
    let noop =
        super::common::command_action(context, crate::workbench_app::messages::Command::Noop);
    let scrim = super::common::key("kode/overlay/find_in_files/scrim");
    let frame = super::common::key("kode/overlay/find_in_files/frame");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(dismiss);
    writer.begin_container(frame, context.styles.shell.controls.settings_card);
    writer.on_click(noop);
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, card_w, card_h);
    let projected_hits: Vec<kode_core::search::SearchHit> = context
        .view
        .search
        .hits
        .iter()
        .map(|h| kode_core::search::SearchHit {
            path: h.path.clone(),
            line: h.line,
            column: h.column,
            matched_text: h.matched_text.clone(),
            snippet: std::sync::Arc::clone(&h.snippet),
            snippet_match_bytes: h.snippet_match_bytes.clone(),
        })
        .collect();
    let dialog_state = find_in_files_dialog::FindInFilesDialogState {
        open: true,
        replace_mode: context.shell.w6.find_in_files_replace,
        query: context.shell.search_query.as_str(),
        selected_index: 0,
        hits: &projected_hits,
        view_state: &context.shell.w6.search_view,
        requested_size: (card_w, card_h),
    };
    find_in_files_dialog::emit(
        writer,
        context,
        &dialog_state,
        find_in_files_dialog::FindDialogActions {
            dismiss: Some(dismiss),
            open_in_dock: Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::FocusSearch,
            )),
            open_in_editor_tab: None,
            replace_all: Some(super::common::command_action(
                context,
                crate::workbench_app::messages::Command::SearchReplaceAll,
            )),
        },
    );
    writer.end();
    writer.end();
}

/// Emits live right-top Toast stack, Notifications drawer, and real `PluginHost` consent modal.
fn emit_feedback_overlays(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    use crate::workbench_app::messages::feedback::FeedbackMsg;
    toasts::emit_toasts(writer, context, &context.shell.notifications);
    toasts::emit_notifications_drawer(writer, context, &context.shell.notifications);
    let fb = &context.routes.feedback;
    plugin_consent::emit_consent_dialog(
        writer,
        context,
        &context.shell.plugin_gui,
        fb.bind(FeedbackMsg::ApprovePluginConsent.encode()),
        fb.bind(FeedbackMsg::DenyPluginConsent.encode()),
    );
}

/// Emits Wave 10 stripe context menu, searchable shortcuts modal, and 350ms hover tooltip.
fn emit_w10_overlays(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(w10) = context.w10 else {
        return;
    };
    if w10.stripe_menu.is_open() {
        stripe_menu::emit_stripe_context_menu(
            writer,
            context,
            &context.styles.stripe_menu,
            &w10.stripe_menu,
            stripe_menu::StripeMenuBindings {
                dismiss: context.routes.w10.close_stripe_menu.bind(0),
                action_route: context.routes.w10.stripe_menu_action,
            },
        );
    }
    if w10.shortcuts_modal.is_open() {
        shortcuts_modal::emit_shortcuts_modal(
            writer,
            context,
            &context.styles.shortcuts_modal,
            &w10.shortcuts_modal,
            context.routes.w10.close_shortcuts_modal.bind(0),
        );
    }
    if let Some(active) = w10.tooltip.active() {
        tooltip::emit_tooltip(writer, context, &context.styles.tooltip, active);
    }
}

/// Computes a coarse textual caret anchor for floating LSP cards.
///
/// The vertical offset comes from the shared `FoldingMap` display-row mapping (A7) so a caret
/// below a collapsed block anchors on its real display row.
fn editor_caret_anchor(context: &RenderContext<'_>) -> kpui::prelude::Point<kpui::prelude::Px> {
    use crate::theme::metrics::{LEFT_DOCK, PANEL_GAP, STRIPE_W, TAB_HEIGHT, TOP_BAR};
    let left_offset = if context.left_visible {
        STRIPE_W + PANEL_GAP + LEFT_DOCK + PANEL_GAP
    } else {
        STRIPE_W + PANEL_GAP
    };
    let font_px = f32::from(context.shell.settings.font_size.max(12));
    let line_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
        context.shell.settings.font_size,
    ));
    let char_adv = font_px * 0.6;
    let gutter = kode_editor::GutterColumns::compute(
        kode_editor::GutterLayoutConfig {
            show_line_numbers: context.shell.settings.line_numbers,
            ..kode_editor::GutterLayoutConfig::default()
        },
        context.view.editor_total_lines.max(1),
        char_adv,
    );
    let line_offset = display_row_offset(
        context.view.cursor_line,
        context.shell.editor_scroll_line,
        &context.view.folding,
    );
    let top_origin = TOP_BAR + PANEL_GAP + TAB_HEIGHT;
    let x = left_offset
        + gutter.total_width_px
        + 8.0
        + context.view.cursor_column.saturating_sub(1) as f32 * char_adv;
    let y = top_origin + (line_offset + 1) as f32 * line_h;
    kpui::prelude::Point::new(
        kpui::prelude::Px(x.clamp(
            left_offset + 16.0,
            (context.viewport.width.0 - 40.0).max(80.0),
        )),
        kpui::prelude::Px(y.clamp(top_origin, (context.viewport.height.0 - 40.0).max(90.0))),
    )
}

fn resolve_hover_anchor(
    hover: &crate::workbench_app::lsp_bridge::ActiveHoverPopup,
    caret: kpui::prelude::Point<kpui::prelude::Px>,
    line_h: f32,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
) -> kpui::prelude::Point<kpui::prelude::Px> {
    if hover.anchor_x < 100 && hover.anchor_y < 100 {
        let popup_size = kpui::prelude::Size::new(
            crate::workbench_app::chrome::tokens::LSP_HOVER_MAX_W,
            crate::workbench_app::chrome::tokens::LSP_HOVER_MAX_H,
        );
        lsp_popups::extra::compute_caret_popup_origin(caret, line_h, popup_size, viewport)
    } else {
        kpui::prelude::Point::new(
            kpui::prelude::Px(hover.anchor_x as f32),
            kpui::prelude::Px(hover.anchor_y as f32),
        )
    }
}

/// Emits active LSP hover, completion, signature help, peek, and rename preview overlays.
#[cold]
#[inline(never)]
fn emit_lsp_overlays(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(lsp_bridge) = context.lsp_bridge else {
        return;
    };
    let lsp_styles = &context.styles.lsp_popups;
    let caret = editor_caret_anchor(context);
    let line_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
        context.shell.settings.font_size,
    ));
    if let Some(hover) = lsp_bridge.active_hover() {
        let anchor = resolve_hover_anchor(hover, caret, line_h, context.viewport);
        lsp_popups::emit_hover_card(
            writer,
            context,
            lsp_styles,
            &hover.card.blocks,
            anchor,
            context.routes.lsp_w9.close_popups.bind(0),
        );
    }
    if lsp_bridge.completion().is_open() {
        let popup_size = kpui::prelude::Size::new(
            crate::workbench_app::chrome::tokens::LSP_COMPLETION_MAX_W,
            crate::workbench_app::chrome::tokens::LSP_COMPLETION_MAX_H,
        );
        let origin = lsp_popups::extra::compute_caret_popup_origin(
            caret,
            line_h,
            popup_size,
            context.viewport,
        );
        lsp_popups::emit_completion_popup(
            writer,
            context,
            lsp_styles,
            lsp_bridge.completion(),
            origin,
            context.routes.lsp_w9.accept_completion,
            context.routes.lsp_w9.close_popups.bind(0),
        );
    }
    lsp_popups::extra::emit_signature_help(
        writer,
        context,
        lsp_styles,
        lsp_bridge.signature_help(),
        caret,
    );
    emit_extra_lsp_overlays(writer, context, lsp_bridge, lsp_styles, caret, line_h);
}

fn emit_extra_lsp_overlays(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    lsp_bridge: &crate::workbench_app::lsp_bridge::LspBridge,
    lsp_styles: &lsp_popups::LspPopupStyles,
    caret: kpui::prelude::Point<kpui::prelude::Px>,
    line_h: f32,
) {
    if lsp_bridge.peek().open {
        let peek_size = kpui::prelude::Size::new(
            crate::workbench_app::chrome::tokens::LSP_HOVER_MAX_W,
            kpui::prelude::Px(lsp_popups::extra::PEEK_CARD_HEIGHT_PX),
        );
        let peek_origin = lsp_popups::extra::compute_caret_popup_origin(
            caret,
            line_h,
            peek_size,
            context.viewport,
        );
        lsp_popups::extra::emit_peek_popup(
            writer,
            context,
            lsp_styles,
            lsp_bridge.peek(),
            peek_origin,
            context.routes.lsp_w9.jump_peek,
            context.routes.lsp_w9.close_popups.bind(0),
        );
    }
    lsp_popups::extra::emit_rename_preview_dialog(
        writer,
        context,
        lsp_styles,
        lsp_bridge.rename_preview(),
        context.routes.lsp_w9.confirm_rename.bind(0),
        context.routes.lsp_w9.close_popups.bind(0),
    );
    if lsp_bridge.intel().code_actions.open {
        let popup_size = kpui::prelude::Size::new(
            crate::workbench_app::chrome::tokens::LSP_COMPLETION_MAX_W,
            crate::workbench_app::chrome::tokens::LSP_COMPLETION_MAX_H,
        );
        let origin = lsp_popups::extra::compute_caret_popup_origin(
            caret,
            line_h,
            popup_size,
            context.viewport,
        );
        lsp_popups::extra::emit_code_actions_popup(
            writer,
            context,
            lsp_styles,
            &lsp_bridge.intel().code_actions,
            origin,
            context.routes.lsp_w9.apply_code_action,
            context.routes.lsp_w9.close_popups.bind(0),
        );
    }
    lsp_popups::extra::emit_workspace_symbols_popup(
        writer,
        context,
        lsp_styles,
        &lsp_bridge.intel().workspace_symbols,
        context.routes.lsp_w9.jump_workspace_symbol,
        context.routes.lsp_w9.close_popups.bind(0),
    );
}
