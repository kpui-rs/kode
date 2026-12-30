// @author kongweiguang
#![deny(unsafe_code)]

//! Row 7 bottom footer bar and reusable checkbox/button helpers for Find/Replace in Files.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use crate::search_panel::modal_state::FindModalScope;
use crate::workbench_app::emit::common::{RenderContext, command_action, spacer};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

use super::actions::FindModalAction;
use super::inputs::{apply_fixed_h, apply_fixed_size, apply_fixed_w};
use super::{FindDialogActions, FindInFilesDialogState, modal_action};

/// Emits Row 7: bottom footer bar (`Open results in new tab` + `Ctrl+Enter` + actions).
pub(super) fn emit_dialog_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let can_replace = state.replace_enabled
        && !state.results_stale
        && state.regex_error.is_none()
        && !state.hits.is_empty();
    let new_tab = state.view_state.modal.open_in_new_tab;
    writer.begin_container(node.child(30), context.styles.shell.dock.header);
    apply_fixed_h(writer, 40.0);
    emit_checkbox(
        writer,
        context,
        node.child(31),
        new_tab,
        &tr("search-open-in-new-tab"),
        modal_action(context, FindModalAction::ToggleOpenInNewTab),
        &tr("search-open-in-new-tab"),
    );
    spacer(writer, context, node.child(40));
    writer.container(node.child(41), context.styles.shell.frame.fit_row, |fw| {
        fw.text_styled(
            node.child(33),
            context.styles.text.dim,
            &tr("search-footer-ctrl-enter-hint"),
        );
        emit_gap(fw, context, node.child(42), 4.0);
        let open_action = if new_tab {
            actions.open_in_editor_tab
        } else {
            actions.open_in_dock
        };
        if let Some(act) = open_action {
            emit_footer_btn(
                fw,
                context,
                node.child(32),
                &tr("common-find-open-dock"),
                FooterBtnKind::Secondary,
                act,
            );
        }
        if state.replace_mode {
            emit_gap(fw, context, node.child(43), 4.0);
            if let Some(act) = actions.replace_all {
                emit_footer_btn(
                    fw,
                    context,
                    node.child(36),
                    &tr("common-find-replace-all"),
                    FooterBtnKind::Disabled.or_if(can_replace, FooterBtnKind::Secondary),
                    act,
                );
            }
            emit_gap(fw, context, node.child(45), 4.0);
            let one_enabled = can_replace && actions.replace_current.is_some();
            let one_action = actions
                .replace_current
                .unwrap_or_else(|| command_action(context, Command::Noop));
            emit_footer_btn(
                fw,
                context,
                node.child(35),
                &tr("search-replace-one"),
                FooterBtnKind::Disabled.or_if(one_enabled, FooterBtnKind::Primary),
                one_action,
            );
        }
    });
    writer.end();
}

/// Emits one crisp checkbox + label control using `KodeIcon::Check` inside a 14px box.
pub(super) fn emit_checkbox(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    checked: bool,
    label: &str,
    action: BoundAction,
    a11y_label: &str,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    writer.on_click(action);
    writer.a11y(SemanticRole::CheckBox, a11y_label);
    let box_node = node.child(1);
    let box_style = if checked {
        context.styles.search_panel.chip_active
    } else {
        context.styles.search_panel.chip_idle
    };
    writer.begin_container(box_node, box_style);
    apply_fixed_size(writer, 14.0, 14.0);
    if checked {
        writer.icon_source(
            box_node.child(1),
            KodeIcon::Check.source(),
            context.styles.text.white,
        );
    }
    writer.end();
    writer.text_styled(node.child(2), context.styles.text.muted, label);
    writer.end();
}

/// Visual emphasis and interactivity state for a modal footer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterBtnKind {
    Primary,
    Secondary,
    Disabled,
}

impl FooterBtnKind {
    const fn or_if(self, enabled: bool, active: Self) -> Self {
        if enabled { active } else { self }
    }
}

/// Emits one footer button using Settings button styles for crisp dark/light contrast.
fn emit_footer_btn(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    kind: FooterBtnKind,
    action: BoundAction,
) {
    let (style, fg, enabled) = match kind {
        FooterBtnKind::Disabled => (
            context.styles.shell.settings.action_btn_disabled,
            context.styles.text.dim,
            false,
        ),
        FooterBtnKind::Primary => (
            context.styles.shell.settings.action_btn_primary,
            context.styles.text.white,
            true,
        ),
        FooterBtnKind::Secondary => (
            context.styles.shell.settings.action_btn,
            context.styles.text.body,
            true,
        ),
    };
    writer.begin_container(node, style);
    apply_fixed_h(writer, 26.0);
    if enabled {
        writer.on_click(action);
        writer.a11y(SemanticRole::Button, label);
    }
    writer.text_styled(node.child(1), fg, label);
    writer.end();
}

pub(super) fn emit_gap(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    width_px: f32,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, width_px);
    writer.end();
}

pub(super) fn active_scope_pill_label(scope: FindModalScope, active_path: &str) -> String {
    let norm = active_path.replace('\\', "/");
    match scope {
        FindModalScope::Project => tr("search-scope-pill-project"),
        FindModalScope::OpenFiles => tr("search-scope-pill-open"),
        FindModalScope::Directory => norm
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_owned())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| tr("search-scope-pill-no-dir")),
        FindModalScope::CurrentFile => norm
            .rsplit('/')
            .next()
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| tr("search-scope-pill-no-dir")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FindInFilesDialogState, build_search_editor_snapshot, format_header_match_summary};
    use crate::search_panel::view_state::SearchPanelViewState;
    use kode_core::i18n::LocaleId;
    use kode_core::search::SearchHit;
    use std::sync::Arc;

    #[test]
    fn header_match_summary_and_scope_tabs_localize_en_and_zh() {
        let _guard = crate::workbench_app::i18n::test_locale_guard();
        let prev = crate::workbench_app::i18n::app_locale();
        let mk_hit = |path: &str, line: u64| SearchHit {
            path: path.to_owned(),
            line,
            column: 1,
            matched_text: "alpha".to_owned(),
            snippet: Arc::from("alpha"),
            snippet_match_bytes: 0..5,
        };
        let view_state = SearchPanelViewState::default();
        let summary = |hits: &[SearchHit], stale: bool| {
            format_header_match_summary(&FindInFilesDialogState {
                open: true,
                replace_mode: true,
                query: "alpha",
                selected_index: 0,
                hits,
                view_state: &view_state,
                requested_size: (800.0, 560.0),
                regex_error: None,
                results_stale: stale,
                replace_enabled: true,
                preview_context: None,
            },
            crate::search_panel::SearchPanelState::Complete,
            )
        };

        crate::workbench_app::i18n::set_app_locale(LocaleId::EnUs);
        let en0 = summary(&[], false);
        let en1 = summary(&[mk_hit("a.rs", 1)], false);
        let en2 = summary(&[mk_hit("a.rs", 1), mk_hit("b.rs", 2)], false);
        let en_upd = summary(&[mk_hit("a.rs", 1)], true);
        let (_, doc) = build_search_editor_snapshot("alpha", &[mk_hit("a.rs", 1)]);

        crate::workbench_app::i18n::set_app_locale(LocaleId::ZhCn);
        let zh0 = summary(&[], false);
        let zh2 = summary(&[mk_hit("a.rs", 1), mk_hit("b.rs", 2)], false);
        crate::workbench_app::i18n::set_app_locale(prev);

        assert_eq!(en0, "No matches");
        assert_eq!(en1, "1 match in 1 file");
        assert_eq!(en2, "2 matches in 2 files");
        assert_eq!(en_upd, "1 match in 1 file (updating...)");
        assert!(doc.starts_with("# Search: alpha (1 match)\n"));
        assert_eq!(zh0, "无匹配项");
        assert_eq!(zh2, "在 2 个文件中有 2 处匹配");
    }
}
