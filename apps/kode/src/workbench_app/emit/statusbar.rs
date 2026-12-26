// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `26px` Kode v5 statusbar: left diagnostics/breadcrumbs, right `tnum` fixed-width pills.
//!
//! Redlines strictly enforced: zero Branch/Worktree pills and zero Left/Bottom/Right dock toggles.

pub(crate) mod actions;
pub(crate) mod breadcrumbs;
pub(crate) mod pickers;
pub(crate) mod styles;
pub(crate) mod types;

#[cfg(test)]
mod tests;

use kode_core::i18n::ArgValue;
use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};

use self::actions::StatusbarMsg;
use self::breadcrumbs::{CollapsedSegment, collapse_breadcrumb_segments, parse_breadcrumb_segments};
use self::pickers::StatusbarPickerKind;
use self::types::{
    EmptyStatusDataSource, LspBadgeState, NoticeBadge, StatusDataSource, StatusSnapshot,
    compute_statusbar_layout,
};
use super::common::{RenderContext, key};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::StatusItemId;

/// Emits the Kode v5 `26px` statusbar without branch pills or dock collapse toggles.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let snapshot = build_snapshot(context);
    let layout = compute_statusbar_layout(
        context.viewport.width.0,
        context.shell.settings.statusbar_visibility,
        &snapshot,
    );
    let styles = &context.styles.statusbar;
    let root = key("kode/statusbar");
    writer.begin_container(root, styles.bar);
    writer.a11y(SemanticRole::StatusBar, &tr("statusbar-a11y-bar"));
    {
        writer.container(root.child(1), styles.left_group, |writer| {
            if let Some(mode) = context.view.vim_badge {
                emit_vim_indicator(writer, context, root.child(90), mode);
            }
            if layout.show_diagnostics {
                emit_diagnostics_pill(writer, context, root.child(2), &snapshot);
            }
            if layout.show_breadcrumbs && context.viewport.width.0 >= 560.0 {
                emit_breadcrumbs(
                    writer,
                    context,
                    root.child(3),
                    &snapshot,
                    layout.breadcrumb_width,
                );
            }
        });
        writer.container(root.child(4), styles.right_group, |writer| {
            for placement in &layout.right_pills {
                emit_right_pill(writer, context, root, placement.item, &snapshot);
            }
        });
    }
    writer.end();
}

/// Emits the left-side `18px` Vim mode pill, pending keyseq, and inline Ex bar (`kode/15` §4.1).
fn emit_vim_indicator(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    mode: &str,
) {
    let styles = &context.styles.statusbar;
    let (pill_style, text_style) = match mode {
        "INSERT" => (styles.vim_pill_insert, styles.vim_text_insert),
        "VISUAL" | "V-LINE" | "V-BLOCK" => (styles.vim_pill_visual, styles.text_tnum_warn),
        "COMMAND" => (styles.vim_pill_command, styles.vim_text_command),
        _ => (styles.vim_pill_normal, styles.text_tnum_accent),
    };
    writer.container(node, pill_style, |writer| {
        writer.text_styled(node.child(1), text_style, mode);
    });
    if let Some(ex_line) = &context.view.vim_ex_line {
        writer.container(node.child(2), styles.vim_ex_bar, |writer| {
            writer.text_styled(node.child(3), styles.text_tnum, ex_line);
        });
    } else if !context.view.vim_pending.is_empty() {
        writer.text_styled(node.child(4), styles.text_tnum_dim, &context.view.vim_pending);
    }
}

/// Resolves breadcrumb, language, and active-document state, preferring active Diff metadata.
fn resolve_document_readout(
    diff_path: Option<&str>,
    breadcrumb: &str,
    language: &'static str,
    has_active_document: bool,
    symbols: &[types::BreadcrumbSegment],
) -> (Vec<types::BreadcrumbSegment>, &'static str, bool) {
    if let Some(path) = diff_path {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(path);
        let label = tr_args("editor-diff-tab-label", &[("name", ArgValue::Str(name))]);
        let lang = crate::workbench_app::syntax::language_label(path);
        (parse_breadcrumb_segments(&label, &[]), lang, true)
    } else {
        (
            parse_breadcrumb_segments(breadcrumb, symbols),
            language,
            has_active_document,
        )
    }
}

/// Builds a `StatusSnapshot` from the live `RenderContext` with graceful Wave C fallbacks.
fn build_snapshot(context: &RenderContext<'_>) -> StatusSnapshot {
    let source = EmptyStatusDataSource;
    let symbols = source.symbol_tail();
    let (breadcrumbs, language, has_active_document) = resolve_document_readout(
        context.view.diff.as_ref().map(|diff| diff.path.as_str()),
        &context.view.breadcrumb,
        context.view.language,
        context.view.has_active_document,
        &symbols,
    );
    let lsp_state = if context.lsp_bridge.is_some() {
        if context.view.diagnostics.errors > 0 {
            LspBadgeState::Error
        } else {
            LspBadgeState::Ready
        }
    } else {
        LspBadgeState::Hidden
    };
    let _ = context.notice;
    let notice: Option<NoticeBadge> = None;
    let selection_summary = (context.view.selected_chars > 0).then(|| {
        tr_args(
            "statusbar-selection-chars",
            &[("count", ArgValue::Int(context.view.selected_chars as i64))],
        )
    });
    StatusSnapshot {
        errors: context.view.diagnostics.errors,
        warnings: context.view.diagnostics.warnings,
        breadcrumbs,
        selection_summary,
        cursor_line: context.view.cursor_line,
        cursor_col: context.view.cursor_column,
        indent_label: tr_args(
            "statusbar-indent-spaces",
            &[("count", ArgValue::Int(context.tab_spaces as i64))],
        ),
        eol: context.view.eol,
        encoding: context.view.encoding,
        language,
        code_font_size_px: context.shell.settings.font_size,
        lsp_state,
        notice,
        has_active_document,
    }
}

/// Emits the leftmost fixed `68px` `tnum` diagnostics badge (`● E ⚠ W`) opening Problems (`Alt+6`).
fn emit_diagnostics_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snapshot: &StatusSnapshot,
) {
    let styles = &context.styles.statusbar;
    let err_style = if snapshot.errors > 0 {
        styles.text_tnum_error
    } else {
        styles.text_tnum_dim
    };
    let warn_style = if snapshot.warnings > 0 {
        styles.text_tnum_warn
    } else {
        styles.text_tnum_dim
    };
    writer.begin_container(node, styles.diag_pill);
    writer.on_click(
        context
            .routes
            .statusbar
            .bind(StatusbarMsg::OpenProblems.encode()),
    );
    writer.a11y(
        SemanticRole::Button,
        &tr_args(
            "statusbar-a11y-diag",
            &[
                ("errors", ArgValue::Int(snapshot.errors as i64)),
                ("warnings", ArgValue::Int(snapshot.warnings as i64)),
            ],
        ),
    );
    writer.icon(node.child(1), IconId::ErrorCircle, err_style);
    writer.text_styled(node.child(2), err_style, &snapshot.errors.to_string());
    writer.icon(node.child(3), IconId::WarningTriangle, warn_style);
    writer.text_styled(node.child(4), warn_style, &snapshot.warnings.to_string());
    writer.end();
}

/// Emits the interactive breadcrumb trail with `22px` chevron gaps and middle collapse to `…`.
fn emit_breadcrumbs(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snapshot: &StatusSnapshot,
    available_width: f32,
) {
    let styles = &context.styles.statusbar;
    writer.container(node, styles.breadcrumb_row, |writer| {
        if snapshot.breadcrumbs.is_empty() {
            let empty = tr("statusbar-no-file");
            writer.text_styled(node.child(1), styles.text_dim, &empty);
            return;
        }
        let collapsed = collapse_breadcrumb_segments(&snapshot.breadcrumbs, available_width);
        for (pos, entry) in collapsed.iter().enumerate() {
            if pos > 0 {
                writer.container(node.child(200 + pos as u64), styles.breadcrumb_sep, |w| {
                    w.text_static(node.child(300 + pos as u64), styles.text_dim, "›");
                });
            }
            let seg_key = node.child(10 + pos as u64);
            match entry {
                CollapsedSegment::Ellipsis { .. } => {
                    writer.begin_container(seg_key, styles.breadcrumb_seg);
                    writer.on_click(
                        context
                            .routes
                            .statusbar
                            .bind(StatusbarMsg::BreadcrumbClick(0).encode()),
                    );
                    writer.text_static(seg_key.child(1), styles.text_dim, "…");
                    writer.end();
                }
                CollapsedSegment::Item {
                    original_index,
                    segment,
                } => {
                    writer.begin_container(seg_key, styles.breadcrumb_seg);
                    writer.on_click(
                        context
                            .routes
                            .statusbar
                            .bind(StatusbarMsg::BreadcrumbClick(*original_index).encode()),
                    );
                    let seg_label = crate::workbench_app::i18n::display_tab_label(&segment.label, &segment.label);
                    writer.text_styled(seg_key.child(1), styles.text_muted, &seg_label);
                    writer.end();
                }
            }
        }
    });
}

/// Emits one right-side `20px` `tnum` pill keyed cleanly by `StatusItemId`.
fn emit_right_pill(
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
                let action = super::common::command_action(
                    context,
                    crate::workbench_app::messages::Command::DismissNotice,
                );
                emit_clickable_pill(
                    writer,
                    node,
                    styles.notice_pill,
                    styles.text_tnum_accent,
                    &notice.label,
                    &tr_args("statusbar-a11y-dismiss-notice", &[("label", ArgValue::Str(&notice.label))]),
                    action,
                );
            }
        }
        StatusItemId::Selection => {
            // Selection character count is integrated directly into the CursorPos pill
            // using the localized `statusbar-cursor-pos-selected` format.
        }
        StatusItemId::LspStatus => emit_lsp_badge(writer, context, node, snapshot.lsp_state),
        StatusItemId::CodeFontSize => {
            let label = format!("{}px", snapshot.code_font_size_px);
            emit_clickable_pill(
                writer,
                node,
                styles.font_size_pill,
                styles.text_tnum,
                &label,
                &tr_args("statusbar-a11y-font-size", &[("label", ArgValue::Str(&label))]),
                sb.bind(StatusbarMsg::QuickCycleFontSize.encode()),
            );
        }
        StatusItemId::Language => emit_language_pill(writer, context, node, snapshot.language, sb),
        StatusItemId::Encoding => emit_picker_pill(writer, node, styles.encoding_pill, styles.text_tnum, snapshot.encoding, &tr_args("statusbar-a11y-encoding", &[("label", ArgValue::Str(snapshot.encoding))]), sb, StatusbarPickerKind::Encoding),
        StatusItemId::Eol => emit_picker_pill(writer, node, styles.eol_pill, styles.text_tnum, snapshot.eol, &tr_args("statusbar-a11y-eol", &[("label", ArgValue::Str(snapshot.eol))]), sb, StatusbarPickerKind::Eol),
        StatusItemId::Indent => emit_picker_pill(writer, node, styles.indent_pill, styles.text_tnum, &snapshot.indent_label, &tr_args("statusbar-a11y-indent", &[("label", ArgValue::Str(&snapshot.indent_label))]), sb, StatusbarPickerKind::Indent),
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
            emit_clickable_pill(
                writer,
                node,
                styles.cursor_pill,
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
#[allow(clippy::too_many_arguments, reason = "Explicit action a11y label avoids ambiguous statusbar names")]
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

/// Emits the compact LSP status pill, delegating to the Wave 9 bridge pill when attached.
fn emit_lsp_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    lsp_state: LspBadgeState,
) {
    if let Some(lsp_bridge) = context.lsp_bridge {
        let pill = lsp_bridge.status_pill(
            context.view.diagnostics.errors,
            context.view.diagnostics.warnings,
        );
        super::overlays::lsp_popups::emit_lsp_status_pill(
            writer,
            &context.styles.lsp_popups,
            &pill,
            context.routes.lsp_w9.pill_click.bind(0),
        );
        return;
    }
    let styles = &context.styles.statusbar;
    let text_style = match lsp_state {
        LspBadgeState::Hidden => return,
        LspBadgeState::Ready => styles.text_tnum_dim,
        LspBadgeState::Indexing => styles.text_tnum_accent,
        LspBadgeState::Error => styles.text_tnum_error,
    };
    emit_clickable_pill(
        writer,
        node,
        styles.lsp_pill,
        text_style,
        "LSP",
        &tr("statusbar-a11y-lsp"),
        context
            .routes
            .statusbar
            .bind(StatusbarMsg::TogglePicker(StatusbarPickerKind::LspStatus).encode()),
    );
}

/// Emits one clickable fixed/max-width pill carrying a single `tnum` text child.
fn emit_clickable_pill(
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
mod diff_readout_tests {
    use super::resolve_document_readout;

    #[test]
    fn diff_tab_overrides_welcome_breadcrumb_and_language() {
        let (crumbs, lang, active) = resolve_document_readout(
            Some("src/app.rs"),
            "Welcome",
            "Plain Text",
            false,
            &[],
        );
        assert!(active);
        assert_eq!(lang, "Rust");
        assert_eq!(crumbs.len(), 1);
        assert!(
            crumbs[0].label.ends_with("app.rs"),
            "expected diff filename in breadcrumb, got {:?}",
            crumbs[0].label
        );
        assert_ne!(crumbs[0].label, "Welcome");

        let (fallback_crumbs, fallback_lang, fallback_active) =
            resolve_document_readout(None, "Welcome", "Plain Text", false, &[]);
        assert!(!fallback_active);
        assert_eq!(fallback_lang, "Plain Text");
        assert_eq!(fallback_crumbs[0].label, "Welcome");
    }
}
