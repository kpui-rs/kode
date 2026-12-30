// @author kongweiguang
#![deny(unsafe_code)]

//! Right-side statusbar pills: memory-stable `tnum` pills, pickers, and language readout.

use kode_core::i18n::{ArgValue, LocaleId};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::actions::StatusbarMsg;
use super::pickers::StatusbarPickerKind;
use super::types::StatusSnapshot;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{app_locale, tr_args};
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
            // Editor font size is configured in Settings -> Editor and omitted from the status bar.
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
            let caret_count = 1 + context.shell.w6.editor_extra_carets.len();
            let label = format_cursor_label(
                snapshot.cursor_line,
                snapshot.cursor_col,
                context.view.selected_chars,
                caret_count,
            );
            let container = if context.view.selected_chars > 0 || caret_count > 1 {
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
    let engine_status = crate::workbench_app::syntax::syntax_engine_status(language);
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

/// First child index reserved for plugin-contributed status bar item nodes.
pub(crate) const PLUGIN_ITEM_KEY_BASE: u64 = 400;

/// Returns the deterministic `NodeKey` for the plugin status bar item at `idx`.
#[must_use]
pub(crate) const fn plugin_item_key(idx: usize) -> NodeKey {
    NodeKey::from_str("kode/statusbar").child(PLUGIN_ITEM_KEY_BASE + idx as u64)
}

/// Emits enabled plugin status bar items matching `alignment` while preserving snapshot indices.
pub(super) fn emit_plugin_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    alignment: kode_core::contributions::StatusbarAlignment,
) {
    let Some(plugin_snap) = context.plugin_snapshot else {
        return;
    };
    let styles = &context.styles.statusbar;
    for (idx, item) in plugin_snap.contributions.status_bar_items.iter().enumerate() {
        if item.alignment != alignment {
            continue;
        }
        let a11y_label: std::borrow::Cow<'_, str> = if item.tooltip.is_empty() {
            std::borrow::Cow::Borrowed(item.text.as_str())
        } else {
            std::borrow::Cow::Owned(format!("{} — {}", item.text, item.tooltip))
        };
        emit_clickable_pill(
            writer,
            plugin_item_key(idx),
            styles.encoding_pill,
            styles.text_tnum_accent,
            &item.text,
            &a11y_label,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::PluginItem(idx).encode()),
        );
    }
}

/// Formats the cursor pill label with localized multi-cursor caret count when `caret_count > 1`.
fn format_cursor_label(
    line: u64,
    col: u64,
    selected_chars: usize,
    caret_count: usize,
) -> String {
    let base = if selected_chars > 0 {
        tr_args(
            "statusbar-cursor-pos-selected",
            &[
                ("line", ArgValue::Int(line as i64)),
                ("col", ArgValue::Int(col as i64)),
                ("count", ArgValue::Int(selected_chars as i64)),
            ],
        )
    } else {
        tr_args(
            "statusbar-cursor-pos",
            &[
                ("line", ArgValue::Int(line as i64)),
                ("col", ArgValue::Int(col as i64)),
            ],
        )
    };
    if caret_count <= 1 {
        return base;
    }
    match app_locale() {
        LocaleId::ZhCn => format!("{base} ({caret_count} 个光标)"),
        LocaleId::EnUs => format!("{base} ({caret_count} carets)"),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::i18n::{set_app_locale, test_locale_guard};

    #[test]
    fn cursor_label_formats_multi_caret_count_in_en_and_zh() {
        let _guard = test_locale_guard();
        let prev = app_locale();

        set_app_locale(LocaleId::EnUs);
        assert_eq!(format_cursor_label(3, 5, 0, 1), "Ln 3, Col 5");
        assert_eq!(format_cursor_label(3, 5, 0, 3), "Ln 3, Col 5 (3 carets)");
        assert_eq!(
            format_cursor_label(3, 5, 4, 2),
            "Ln 3, Col 5 (4 selected) (2 carets)"
        );

        set_app_locale(LocaleId::ZhCn);
        assert_eq!(format_cursor_label(3, 5, 0, 1), "行 3, 列 5");
        assert_eq!(format_cursor_label(3, 5, 0, 3), "行 3, 列 5 (3 个光标)");
        assert_eq!(
            format_cursor_label(3, 5, 4, 2),
            "行 3, 列 5 (已选 4 个字符) (2 个光标)"
        );

        set_app_locale(prev);
    }
}
