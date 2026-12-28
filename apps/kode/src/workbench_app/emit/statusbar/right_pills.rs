// @author kongweiguang
#![deny(unsafe_code)]

//! Right-side statusbar pills: memory-stable `tnum` pills, pickers, and language readout.

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::actions::StatusbarMsg;
use super::pickers::StatusbarPickerKind;
use super::types::StatusSnapshot;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::shell_state::StatusItemId;

/// Emits one right-side `20px` `tnum` pill keyed cleanly by `StatusItemId`.
#[allow(
    clippy::too_many_lines,
    reason = "Flat per-item status pill dispatch table; splitting hurts readability"
)]
pub(super) fn emit_right_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    root: NodeKey,
    item: StatusItemId,
    snapshot: &StatusSnapshot,
) {
    let styles = &context.styles.statusbar;
    let node = root.child(10 + item as u64);
    let sb = &context.routes.statusbar;
    match item {
        // Notices render in the floating bottom-right Toast card (`build_snapshot` leaves `notice: None`).
        StatusItemId::Notice => {
            if let Some(notice) = &snapshot.notice {
                let action = super::super::common::command_action(
                    context,
                    crate::workbench_app::messages::Command::DismissNotice,
                );
                emit_clickable_pill(
                    writer,
                    node,
                    styles.notice_pill,
                    styles.text_tnum_accent,
                    &notice.label,
                    &tr_args(
                        "statusbar-a11y-dismiss-notice",
                        &[("label", ArgValue::Str(&notice.label))],
                    ),
                    action,
                );
            }
        }
        StatusItemId::Selection => {
            // Selection character count is integrated directly into the CursorPos pill
            // using the localized `statusbar-cursor-pos-selected` format.
        }
        StatusItemId::LspStatus => {
            super::lsp_badge::emit_lsp_badge(writer, context, node, snapshot.lsp_state);
        }
        StatusItemId::CodeFontSize => {
            let label = format!("{}px", snapshot.code_font_size_px);
            // E0-022: clicking the font-size pill opens the full picker instead of silently
            // stepping the size (which previously jumped 13px -> 14px on a single click).
            emit_clickable_pill(
                writer,
                node,
                styles.font_size_pill,
                styles.text_tnum,
                &label,
                &tr_args(
                    "statusbar-a11y-font-size",
                    &[("label", ArgValue::Str(&label))],
                ),
                sb.bind(StatusbarMsg::TogglePicker(StatusbarPickerKind::CodeFontSize).encode()),
            );
        }
        StatusItemId::Language => emit_language_pill(writer, context, node, snapshot.language, sb),
        StatusItemId::Encoding => emit_picker_pill(
            writer,
            node,
            styles.encoding_pill,
            styles.text_tnum,
            snapshot.encoding,
            &tr_args(
                "statusbar-a11y-encoding",
                &[("label", ArgValue::Str(snapshot.encoding))],
            ),
            sb,
            StatusbarPickerKind::Encoding,
        ),
        StatusItemId::Eol => emit_picker_pill(
            writer,
            node,
            styles.eol_pill,
            styles.text_tnum,
            snapshot.eol,
            &tr_args(
                "statusbar-a11y-eol",
                &[("label", ArgValue::Str(snapshot.eol))],
            ),
            sb,
            StatusbarPickerKind::Eol,
        ),
        StatusItemId::Indent => emit_picker_pill(
            writer,
            node,
            styles.indent_pill,
            styles.text_tnum,
            &snapshot.indent_label,
            &tr_args(
                "statusbar-a11y-indent",
                &[("label", ArgValue::Str(&snapshot.indent_label))],
            ),
            sb,
            StatusbarPickerKind::Indent,
        ),
        StatusItemId::CursorPos => {
            let label = if context.view.selected_chars > 0 {
                tr_args(
                    "statusbar-cursor-pos-selected",
                    &[
                        ("line", ArgValue::Int(snapshot.cursor_line as i64)),
                        ("col", ArgValue::Int(snapshot.cursor_col as i64)),
                        ("count", ArgValue::Int(context.view.selected_chars as i64)),
                    ],
                )
            } else {
                tr_args(
                    "statusbar-cursor-pos",
                    &[
                        ("line", ArgValue::Int(snapshot.cursor_line as i64)),
                        ("col", ArgValue::Int(snapshot.cursor_col as i64)),
                    ],
                )
            };
            let container = if context.view.selected_chars > 0 {
                styles.cursor_pill_selected
            } else {
                styles.cursor_pill
            };
            emit_clickable_pill(
                writer,
                node,
                container,
                styles.text_tnum,
                &label,
                &tr_args("statusbar-a11y-goto", &[("label", ArgValue::Str(&label))]),
                sb.bind(StatusbarMsg::OpenGoToLine.encode()),
            );
        }
        StatusItemId::Diagnostics | StatusItemId::Breadcrumbs => {}
    }
}

/// Emits the Language pill displaying only the clean language name.
///
/// Both the visible pill and the UIA accessible name expose the clean language label (`Rust`,
/// `TOML`, `Markdown`) so automated tools and screen readers read a consistent concise name.
fn emit_language_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    language: &str,
    route: &kpui::prelude::Route<u64>,
) {
    let styles = &context.styles.statusbar;
    let lang_label = crate::workbench_app::i18n::display_language_name(language);
    let engine_status =
        crate::workbench_app::syntax::syntax_engine_status(&context.view.active_path);
    writer.begin_container(node, styles.language_pill);
    writer.on_click(route.bind(StatusbarMsg::TogglePicker(StatusbarPickerKind::Language).encode()));
    writer.a11y(SemanticRole::Button, &lang_label);
    writer.a11y_value(engine_status);
    writer.text_styled(node.child(1), styles.text_tnum, &lang_label);
    writer.end();
}

/// Emits a clickable pill that toggles the matching `StatusbarPickerKind` popover.
#[allow(
    clippy::too_many_arguments,
    reason = "Explicit action a11y label avoids ambiguous statusbar names"
)]
fn emit_picker_pill(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: kpui::prelude::StyleId,
    text_style: kpui::prelude::StyleId,
    label: &str,
    a11y_label: &str,
    route: &kpui::prelude::Route<u64>,
    kind: StatusbarPickerKind,
) {
    emit_clickable_pill(
        writer,
        node,
        container_style,
        text_style,
        label,
        a11y_label,
        route.bind(StatusbarMsg::TogglePicker(kind).encode()),
    );
}

/// Emits one clickable fixed/max-width pill carrying a single `tnum` text child.
pub(super) fn emit_clickable_pill(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: kpui::prelude::StyleId,
    text_style: kpui::prelude::StyleId,
    label: &str,
    a11y_label: &str,
    action: kpui::prelude::BoundAction,
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.text_styled(node.child(1), text_style, label);
    writer.end();
}
