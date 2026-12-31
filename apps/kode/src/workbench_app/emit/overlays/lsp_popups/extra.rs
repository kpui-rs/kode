// @author kongweiguang
#![deny(unsafe_code)]

//! Caret-flip geometry, Signature Help, Peek Definition/References (`260px`), and Rename preview dialog.

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, Point, Px, Route, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key, text_button};
use super::LspPopupStyles;
use crate::workbench_app::lsp_bridge::intelligence::{
    CodeActionsPopupState, WorkspaceSymbolsState, split_signature_active_param,
};
use crate::workbench_app::lsp_bridge::{PeekPopupState, RenamePreviewState, SignatureHelpState};
use crate::workbench_app::messages::Command;

pub(crate) use crate::workbench_app::chrome::tokens::{
    LSP_COMPLETION_FLIP_THRESHOLD_PX as COMPLETION_FLIP_THRESHOLD_PX,
    LSP_PEEK_CARD_HEIGHT_PX as PEEK_CARD_HEIGHT_PX,
    LSP_POPUP_WINDOW_MARGIN_PX as POPUP_WINDOW_MARGIN_PX,
};

/// Solves a caret-anchored popup origin, flipping above the caret if `< 220px` remain below.
#[must_use]
pub(crate) fn compute_caret_popup_origin(
    caret: Point<Px>,
    caret_line_h: f32,
    popup_size: Size<Px>,
    viewport: Size<Px>,
) -> Point<Px> {
    kpui::kit::solve_caret_popover_origin(
        caret,
        Px(caret_line_h),
        popup_size,
        viewport,
        Px(COMPLETION_FLIP_THRESHOLD_PX),
        Px(POPUP_WINDOW_MARGIN_PX),
    )
    .origin
}

/// Maximum code actions displayed in one sliding window before scrolling.
const CODE_ACTIONS_VISIBLE_ROWS: usize = 10;

/// Computes the clamped signature-help origin so it never overflows the right viewport edge.
#[must_use]
pub(crate) fn compute_signature_origin(
    caret: Point<Px>,
    card_width: f32,
    card_height: f32,
    viewport: Size<Px>,
) -> Point<Px> {
    let max_x = (viewport.width.0 - card_width - POPUP_WINDOW_MARGIN_PX)
        .max(POPUP_WINDOW_MARGIN_PX);
    let x = caret.x.0.clamp(POPUP_WINDOW_MARGIN_PX, max_x);
    let y = (caret.y.0 - card_height - 6.0).max(POPUP_WINDOW_MARGIN_PX);
    Point::new(Px(x), Px(y))
}

/// Emits Signature Help anchored **above** the caret and clamped to the right viewport edge.
pub(crate) fn emit_signature_help(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &SignatureHelpState,
    caret: Point<Px>,
) {
    if !state.open || state.signatures.is_empty() {
        return;
    }
    let idx = state.active_signature.min(state.signatures.len() - 1);
    let text = &state.signatures[idx];
    let counter = if state.signatures.len() > 1 {
        format!("▲▼ {}/{}", idx + 1, state.signatures.len())
    } else {
        format!("{}/{}", idx + 1, state.signatures.len())
    };
    let sig_doc = state.active_signature_doc();
    let param_doc = state.active_parameter_doc();
    let est_h = 34.0
        + if sig_doc.is_some() { 18.0 } else { 0.0 }
        + if param_doc.is_some() { 18.0 } else { 0.0 };
    let origin = compute_signature_origin(caret, 420.0, est_h, context.viewport);
    let node = key("kode/lsp/signature");
    writer.begin_container(node, styles.card);
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    writer.text_styled(node.child(1), context.styles.text.dim, &counter);
    let (prefix, active, suffix) = split_signature_active_param(text, state.active_parameter);
    writer.container(
        node.child(2),
        context.styles.shell.frame.fit_row,
        |writer| {
            if !prefix.is_empty() {
                writer.text_styled(node.child(3), context.styles.text.muted, prefix);
            }
            if !active.is_empty() {
                writer.text_styled(node.child(4), context.styles.text.accent, active);
            }
            if !suffix.is_empty() {
                writer.text_styled(node.child(5), context.styles.text.muted, suffix);
            }
        },
    );
    if let Some((param_label, doc)) = param_doc {
        let line = format!("{param_label}: {}", elide_action_title(doc, 72));
        writer.text_styled(node.child(6), context.styles.text.body, &line);
    }
    if let Some(doc) = sig_doc {
        let short = elide_action_title(doc, 80);
        writer.text_styled(node.child(7), context.styles.text.dim, &short);
    }
    writer.end();
}

/// Computes compact Peek card height capped at `PEEK_CARD_HEIGHT_PX` (260px).
#[must_use]
pub(crate) fn peek_card_height(location_count: usize) -> f32 {
    let rows = location_count.clamp(1, 7) as f32;
    (58.0 + rows * 28.0).min(PEEK_CARD_HEIGHT_PX)
}

/// Emits the caret-anchored `260.0px` Peek Definition / References card with clickable jumps.
pub(crate) fn emit_peek_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &PeekPopupState,
    origin: Point<Px>,
    jump_route: Route<u64>,
    dismiss: BoundAction,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/lsp/peek/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(dismiss);
    let node = key("kode/lsp/peek");
    writer.begin_container(node, styles.card);
    writer.a11y(kpui::prelude::SemanticRole::Dialog, &state.title);
    writer.on_click(command_action(context, Command::Noop));
    let card_h = peek_card_height(state.locations.len());
    let origin = state.anchor.map_or(origin, |(x, y)| {
        compute_caret_popup_origin(
            Point::new(Px(x as f32), Px(y as f32)),
            18.0,
            Size::new(
                crate::workbench_app::chrome::tokens::LSP_HOVER_MAX_W,
                Px(card_h),
            ),
            context.viewport,
        )
    });
    Anchored::apply_fixed_height(writer, origin.x.0, origin.y.0, card_h);
    writer.container(
        node.child(1),
        context.styles.shell.frame.fit_row,
        |writer| {
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.title,
                &state.title,
            );
            let close_label = crate::workbench_app::i18n::tr("common-close");
            text_button(
                writer,
                node.child(1).child(2),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&close_label, false),
                &close_label,
                context.styles.text.body,
                dismiss,
            );
        },
    );
    let first = state.selected.saturating_sub(6);
    for (idx, loc) in state.locations.iter().enumerate().skip(first).take(7) {
        let row = node.child(10 + idx as u64);
        let row_style = if idx == state.selected {
            styles.completion_row_selected
        } else {
            styles.completion_row
        };
        let path = format_rename_preview_path(&loc.path, context.workspace_root, 72);
        let preview = state.previews.get(idx).map_or("", String::as_str);
        let label = if preview.is_empty() {
            format!("{path}:{}:{}", loc.line, loc.col)
        } else {
            format!("{path}:{}:{}  {preview}", loc.line, loc.col)
        };
        writer.begin_container(row, row_style);
        writer.a11y(kpui::prelude::SemanticRole::ListItem, &label);
        writer.on_click(jump_route.bind(idx as u64));
        writer.text_styled(row.child(1), styles.row_ink, &label);
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Emits the multi-file Rename preview dialog with editable new name and atomic apply/cancel.
pub(crate) fn emit_rename_preview_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &RenamePreviewState,
    confirm: BoundAction,
    cancel: BoundAction,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/lsp/rename/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(cancel);
    let dialog = key("kode/lsp/rename/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let heading = crate::workbench_app::i18n::tr_args(
        "editor-lsp-rename-heading",
        &[
            ("symbol", kode_core::i18n::ArgValue::Str(&state.symbol)),
            ("new_name", kode_core::i18n::ArgValue::Str(&state.new_name)),
        ],
    );
    writer.a11y(kpui::prelude::SemanticRole::Dialog, &heading);
    writer.text_styled(dialog.child(1), context.styles.text.title, &heading);
    emit_rename_input_box(writer, context, styles, state, dialog.child(2));
    let ws_root = context.workspace_root;
    for (idx, (path, edits)) in state.files.iter().take(16).enumerate() {
        let short_path = format_rename_preview_path(path, ws_root, 38);
        let label = crate::workbench_app::i18n::tr_args(
            "editor-lsp-rename-file-edits",
            &[
                ("path", kode_core::i18n::ArgValue::Str(&short_path)),
                ("edits", kode_core::i18n::ArgValue::Int(*edits as i64)),
            ],
        );
        writer.container(dialog.child(10 + idx as u64), styles.path_box, |writer| {
            writer.text_styled(
                dialog.child(10 + idx as u64).child(1),
                context.styles.text.body,
                &label,
            );
        });
    }
    writer.container(
        dialog.child(100),
        context.styles.shell.frame.fit_row,
        |writer| {
            let apply_label = crate::workbench_app::i18n::tr("editor-lsp-rename-apply");
            text_button(
                writer,
                dialog.child(101),
                context.styles.shell.controls.button_for(&apply_label, true),
                &apply_label,
                context.styles.text.white,
                confirm,
            );
            let cancel_label = crate::workbench_app::i18n::tr("common-cancel");
            text_button(
                writer,
                dialog.child(102),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&cancel_label, false),
                &cancel_label,
                context.styles.text.body,
                cancel,
            );
        },
    );
    writer.end();
    writer.end();
}

/// Emits the accessible Rename symbol input box with live selection and caret display.
fn emit_rename_input_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &RenamePreviewState,
    node: kpui::prelude::NodeKey,
) {
    let input_a11y = crate::workbench_app::i18n::tr("editor-lsp-rename-input-a11y");
    let caret = state.clamped_cursor();
    let (name_display, input_style, text_style) = if state.select_all && !state.new_name.is_empty()
    {
        (state.new_name.clone(), styles.completion_row_selected, styles.row_ink)
    } else {
        (
            format!("{}|{}", &state.new_name[..caret], &state.new_name[caret..]),
            styles.path_box,
            context.styles.text.accent,
        )
    };
    writer.begin_container(node, input_style);
    writer.a11y(kpui::prelude::SemanticRole::TextBox, &input_a11y);
    writer.a11y_value(&state.new_name);
    writer.text_styled(node.child(1), text_style, &name_display);
    writer.end();
}

/// Shortens a file path to workspace-relative form and middle-elides long paths for modal rows.
pub(crate) fn format_rename_preview_path(
    path: &str,
    workspace_root: &str,
    max_chars: usize,
) -> String {
    let norm = |s: &str| {
        let stripped = kode_core::strip_verbatim_prefix(s);
        stripped
            .replace('\\', "/")
            .trim_start_matches("//./")
            .trim_end_matches('/')
            .to_owned()
    };
    let norm_path = norm(path);
    let norm_root = norm(workspace_root);
    let rel = if !norm_root.is_empty() {
        let prefix = format!("{norm_root}/");
        if norm_path.len() >= prefix.len()
            && norm_path.is_char_boundary(prefix.len())
            && norm_path[..prefix.len()].eq_ignore_ascii_case(&prefix)
        {
            &norm_path[prefix.len()..]
        } else {
            &norm_path
        }
    } else {
        &norm_path
    };
    let chars: Vec<char> = rel.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return rel.to_owned();
    }
    let tail_len = max_chars.saturating_sub(3);
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("...{tail}")
}

/// Returns the estimated outer height of the Quick Fix / Code Actions popover card.
#[must_use]
pub(crate) fn code_actions_popup_height(item_count: usize) -> f32 {
    let rows = item_count.clamp(1, CODE_ACTIONS_VISIBLE_ROWS);
    let has_indicator = item_count > CODE_ACTIONS_VISIBLE_ROWS;
    let total_children = rows + usize::from(has_indicator);
    let gaps = total_children.saturating_sub(1) as f32 * crate::workbench_app::chrome::tokens::CONTROL_GAP.0;
    let pad_v = crate::workbench_app::chrome::tokens::spacing().s8().0 * 2.0;
    let indicator_h = if has_indicator { 18.0 } else { 0.0 };
    rows as f32 * 24.0 + gaps + pad_v + 2.0 + indicator_h
}

/// Emits the caret-anchored Code Actions / Quick Fix popover (`Ctrl+.` / `Alt+Enter`).
pub(crate) fn emit_code_actions_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &CodeActionsPopupState,
    origin: Point<Px>,
    apply_route: Route<u64>,
    dismiss: BoundAction,
) {
    if !state.open || state.items.is_empty() {
        return;
    }
    let scrim = key("kode/lsp/actions/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(dismiss);
    let card = key("kode/lsp/actions/card");
    writer.begin_container(card, styles.completion_list);
    let menu_label = crate::workbench_app::i18n::tr("editor-quick-fix-menu-a11y");
    writer.a11y(kpui::prelude::SemanticRole::Menu, &menu_label);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    let total = state.items.len();
    let window = crate::workbench_app::lsp_bridge::completion_edit::sliding_window(
        total,
        state.selected,
        CODE_ACTIONS_VISIBLE_ROWS,
    );
    for (slot_idx, idx) in window.enumerate() {
        let Some(item) = state.items.get(idx) else {
            continue;
        };
        let row = card.child(1 + slot_idx as u64);
        let row_style = if idx == state.selected {
            styles.action_row_selected
        } else {
            styles.action_row
        };
        writer.begin_container(row, row_style);
        writer.a11y(kpui::prelude::SemanticRole::MenuItem, &item.title);
        writer.on_click(apply_route.bind(idx as u64));
        let kind_chars = item.kind.as_deref().map_or(0, |k| k.chars().count() + 2);
        let max_title_chars = 48_usize.saturating_sub(kind_chars).max(16);
        let display_title = elide_action_title(&item.title, max_title_chars);
        writer.container(row.child(1), context.styles.shell.frame.fit_row, |w| {
            w.icon_source(
                row.child(1).child(1),
                crate::icons::KodeIcon::Lightbulb.source(),
                context.styles.text.warn,
            );
            w.text_styled(row.child(1).child(2), styles.row_ink, &display_title);
        });
        if let Some(kind) = item.kind.as_deref() {
            writer.text_styled(row.child(2), context.styles.text.dim, kind);
        }
        writer.end();
    }
    if total > CODE_ACTIONS_VISIBLE_ROWS {
        let indicator = format!("{}/{}", state.selected.saturating_add(1), total);
        writer.text_styled(card.child(900), context.styles.text.dim, &indicator);
    }
    writer.end();
    writer.end();
}

/// Elides long Code Action titles on scalar boundaries so the right-side kind badge never clips.
fn elide_action_title(title: &str, max_chars: usize) -> String {
    if title.chars().count() <= max_chars {
        return title.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = title.chars().take(keep).collect();
    out.push('…');
    out
}

/// Emits the centered Workspace Symbols picker (`Ctrl+T`) with live query and click-to-jump rows.
pub(crate) fn emit_workspace_symbols_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &WorkspaceSymbolsState,
    jump_route: Route<u64>,
    dismiss: BoundAction,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/lsp/ws_symbols/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(dismiss);
    let dialog = key("kode/lsp/ws_symbols/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let heading = crate::workbench_app::i18n::tr("dialog-lsp-ws-symbols-title");
    writer.text_styled(dialog.child(1), context.styles.text.title, &heading);
    let query_display = if state.query.is_empty() {
        "|".to_owned()
    } else {
        format!("{}|", state.query)
    };
    writer.container(dialog.child(2), styles.path_box, |writer| {
        writer.text_styled(
            dialog.child(2).child(1),
            context.styles.text.accent,
            &query_display,
        );
    });
    if state.items.is_empty() {
        let empty = crate::workbench_app::i18n::tr("dialog-lsp-ws-symbols-empty");
        writer.text_styled(dialog.child(3), context.styles.text.dim, &empty);
    } else {
        for (idx, sym) in state.items.iter().take(10).enumerate() {
            let row = dialog.child(10 + idx as u64);
            let row_style = if idx == state.selected {
                styles.completion_row_selected
            } else {
                styles.completion_row
            };
            let short = format_rename_preview_path(&sym.path, context.workspace_root, 30);
            let loc = format!("{}  {}:{}", sym.kind_label, short, sym.line);
            writer.begin_container(row, row_style);
            writer.on_click(jump_route.bind(idx as u64));
            writer.text_styled(row.child(1), styles.row_ink, &sym.name);
            writer.text_styled(row.child(2), context.styles.text.dim, &loc);
            writer.end();
        }
    }
    writer.end();
    writer.end();
}
