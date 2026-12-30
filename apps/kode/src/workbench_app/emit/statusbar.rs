// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `24px` Kode v5 statusbar: left diagnostics/breadcrumbs, right `tnum` fixed-width pills.
//!
//! Redlines strictly enforced: zero Branch/Worktree pills and zero Left/Bottom/Right dock toggles.

pub(crate) mod actions;
pub(crate) mod breadcrumbs;
mod language_picker;
mod lsp_badge;
pub(crate) mod pickers;
mod right_pills;
pub(crate) mod styles;
pub(crate) mod types;

#[cfg(test)]
mod tests;

use crate::icons::KodeIcon;
use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use self::actions::StatusbarMsg;
use self::breadcrumbs::{
    BREADCRUMB_ICON_PX, CollapsedSegment, collapse_breadcrumb_segments, parse_breadcrumb_segments,
    special_breadcrumb,
};
use self::types::{
    LspBadgeState, NoticeBadge, SegmentKind, StatusDataSource, StatusSnapshot,
    compute_statusbar_layout,
};
use super::common::{RenderContext, key};
use crate::workbench_app::i18n::{tr, tr_args};

/// Emits the Kode v5 `24px` statusbar without branch pills or dock collapse toggles.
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
                right_pills::emit_right_pill(writer, context, root, placement.item, &snapshot);
            }
            if let Some(plugin_snap) = context.plugin_snapshot {
                for (idx, item) in plugin_snap.contributions.status_bar_items.iter().enumerate() {
                    let a11y_label: std::borrow::Cow<'_, str> = if item.tooltip.is_empty() {
                        std::borrow::Cow::Borrowed(item.text.as_str())
                    } else {
                        std::borrow::Cow::Owned(format!("{} — {}", item.text, item.tooltip))
                    };
                    right_pills::emit_clickable_pill(
                        writer,
                        root.child(400 + idx as u64),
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
        writer.text_styled(
            node.child(4),
            styles.text_tnum_dim,
            &context.view.vim_pending,
        );
    }
}

/// Resolves breadcrumb, language, and active-document state across Settings, Diff, Welcome, and files.
fn resolve_document_readout(
    diff_path: Option<&str>,
    breadcrumb: &str,
    language: &'static str,
    has_active_document: bool,
    symbols: &[types::BreadcrumbSegment],
) -> (Vec<types::BreadcrumbSegment>, &'static str, bool) {
    if let Some(path) = diff_path {
        let cleaned = kode_core::format_display_path(std::path::Path::new(path));
        let name = std::path::Path::new(&cleaned)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(cleaned.as_str());
        let label = tr_args("editor-diff-tab-label", &[("name", ArgValue::Str(name))]);
        let lang = crate::workbench_app::syntax::language_label(&cleaned);
        (
            special_breadcrumb(label, KodeIcon::GitCommit, &[]),
            lang,
            true,
        )
    } else {
        (
            parse_breadcrumb_segments(breadcrumb, symbols),
            language,
            has_active_document,
        )
    }
}

/// Live statusbar data source extracting enclosing symbol chains from LSP or local Outline.
struct LiveStatusDataSource<'a> {
    lsp_symbols: &'a [kode_lsp::LspDocumentSymbol],
    local_outline: &'a [crate::workbench_app::model::OutlineRow],
    cursor_line: u64,
}

impl StatusDataSource for LiveStatusDataSource<'_> {
    fn symbol_tail(&self) -> Vec<types::BreadcrumbSegment> {
        actions::dd11::resolve_symbol_chain(self.lsp_symbols, self.local_outline, self.cursor_line)
    }
}

/// Builds a `StatusSnapshot` from the live `RenderContext` with real LSP/AST symbol breadcrumbs.
fn build_snapshot(context: &RenderContext<'_>) -> StatusSnapshot {
    let lsp_symbols = context
        .lsp_bridge
        .map_or(&[][..], |bridge| bridge.intel().document_symbols.as_slice());
    let source = LiveStatusDataSource {
        lsp_symbols,
        local_outline: &context.view.outline,
        cursor_line: context.view.cursor_line,
    };
    let symbols = source.symbol_tail();
    let (breadcrumbs, language, has_active_document) = if context.shell.settings_open {
        (
            special_breadcrumb(tr("settings-title"), KodeIcon::Settings, &[]),
            context.view.language,
            false,
        )
    } else {
        resolve_document_readout(
            context.view.diff_path.as_deref(),
            &context.view.breadcrumb,
            context.view.language,
            context.view.has_active_document,
            &symbols,
        )
    };
    // Derive the layout-facing LSP badge from the same bridge pill the emitter renders, so an idle
    // server reserves zero width and the right cluster stays aligned when the pill is suppressed.
    let lsp_state = if let Some(bridge) = context.lsp_bridge {
        let pill = bridge.status_pill(0, 0);
        match pill.kind {
            kode_lsp::LspPillKind::Idle => LspBadgeState::Hidden,
            kode_lsp::LspPillKind::Indexing => LspBadgeState::Indexing,
            kode_lsp::LspPillKind::Ready => LspBadgeState::Ready,
            _ => LspBadgeState::Error,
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
    writer.icon_source(node.child(1), KodeIcon::ErrorCircle.source(), err_style);
    writer.text_styled(node.child(2), err_style, &snapshot.errors.to_string());
    // Visual break between the error pair and warning pair (icon-to-count stays 3px via MICRO_GAP).
    writer.begin_container(node.child(5), context.styles.shell.frame.spacer);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        2.0,
        0.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.icon_source(node.child(3), KodeIcon::WarningTriangle.source(), warn_style);
    writer.text_styled(node.child(4), warn_style, &snapshot.warnings.to_string());
    writer.end();
}

/// Emits the interactive breadcrumb trail with icons, hover pills, `a11y` names, and leading `…` collapse.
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
        let last_pos = collapsed.len().saturating_sub(1);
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
                    writer.a11y(
                        SemanticRole::Button,
                        &tr("statusbar-a11y-breadcrumb-ellipsis"),
                    );
                    writer.text_static(seg_key.child(1), styles.text_dim, "…");
                    writer.end();
                }
                CollapsedSegment::Item {
                    original_index,
                    segment,
                } => {
                    emit_breadcrumb_item(
                        writer,
                        context,
                        seg_key,
                        *original_index,
                        segment,
                        pos == last_pos,
                    );
                }
            }
        }
    });
}

/// Emits one clickable breadcrumb segment with role-specific icon, foreground emphasis, and action.
fn emit_breadcrumb_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    seg_key: NodeKey,
    original_index: usize,
    segment: &types::BreadcrumbSegment,
    is_last: bool,
) {
    let styles = &context.styles.statusbar;
    let raw_label = if matches!(segment.kind, SegmentKind::Symbol { .. }) {
        segment.label.clone()
    } else {
        crate::workbench_app::i18n::display_tab_label(&segment.label, &segment.label)
    };
    let (action, secondary, a11y_label, text_style) = match &segment.kind {
        SegmentKind::Dir(_) => (
            StatusbarMsg::BreadcrumbClick(original_index),
            Some(StatusbarMsg::BreadcrumbRevealFolder(original_index)),
            tr_args(
                "statusbar-a11y-breadcrumb-folder",
                &[("label", ArgValue::Str(&raw_label))],
            ),
            styles.text_muted,
        ),
        SegmentKind::File(_) => (
            StatusbarMsg::BreadcrumbClick(original_index),
            None,
            tr_args(
                "statusbar-a11y-breadcrumb-file",
                &[("label", ArgValue::Str(&raw_label))],
            ),
            styles.text_body,
        ),
        SegmentKind::Symbol { .. } => (
            StatusbarMsg::BreadcrumbOpenSymbols,
            None,
            tr_args(
                "statusbar-a11y-breadcrumb-symbol",
                &[("label", ArgValue::Str(&raw_label))],
            ),
            if is_last {
                styles.text_body
            } else {
                styles.text_muted
            },
        ),
        SegmentKind::Special => (
            StatusbarMsg::BreadcrumbFocusEditor,
            None,
            tr_args(
                "statusbar-a11y-breadcrumb-special",
                &[("label", ArgValue::Str(&raw_label))],
            ),
            styles.text_body,
        ),
    };
    writer.begin_container(seg_key, styles.breadcrumb_seg);
    writer.on_click(context.routes.statusbar.bind(action.encode()));
    if let Some(sec) = secondary {
        writer.on_secondary_click(context.routes.statusbar.bind(sec.encode()));
    }
    writer.a11y(SemanticRole::Button, &a11y_label);
    match &segment.kind {
        SegmentKind::File(_) => {
            let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
                context.shell.settings.v5.icon_theme.as_str(),
                context.styles,
                &segment.label,
                crate::icons::file_icons::EntryKind::File,
            );
            emit_uniform_breadcrumb_icon(writer, seg_key.child(1), icon_src, icon_style);
        }
        SegmentKind::Symbol { .. } | SegmentKind::Special => {
            let icon_style = if is_last {
                styles.text_muted
            } else {
                styles.text_dim
            };
            emit_uniform_breadcrumb_icon(writer, seg_key.child(1), segment.icon.source(), icon_style);
        }
        SegmentKind::Dir(_) => {}
    }
    writer.text_styled(seg_key.child(2), text_style, &raw_label);
    writer.end();
}

/// Emits a fixed `13x13` icon inside a breadcrumb pill so varied glyph metrics never stretch row height.
fn emit_uniform_breadcrumb_icon(
    writer: &mut SlotWriter,
    node: NodeKey,
    source: kpui::render::IconSource,
    style: kpui::prelude::StyleId,
) {
    writer.icon_source(node, source, style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        BREADCRUMB_ICON_PX,
        BREADCRUMB_ICON_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

#[cfg(test)]
mod diff_readout_tests {
    use super::resolve_document_readout;

    #[test]
    fn diff_tab_overrides_welcome_breadcrumb_and_language() {
        let (crumbs, lang, active) =
            resolve_document_readout(Some("src/app.rs"), "Welcome", "Plain Text", false, &[]);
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
