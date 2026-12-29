// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style Code Formatting settings page for `rustfmt`, `prettier`, `ruff`/`black`, `gofmt`,
//! and `clang-format`.
//!
//! Uses absolute `crate::` paths so Gate 7 can mount this module directly under
//! `emit/overlays/settings.rs` without editing any rendering code.

use kode_lsp::{FormatterCatalogEntry, FormatterStatus};
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::services::format_service::FormatServiceSnapshot;
use crate::workbench_app::shell_state::lsp_config::FormatterConfig;

/// Optional bound actions wired by the host Settings dialog.
#[derive(Clone, Default)]
pub(crate) struct FormattingPageCallbacks {
    pub(crate) toggle_format_on_save: Option<BoundAction>,
    pub(crate) format_document: Option<BoundAction>,
    pub(crate) cancel_install: Option<BoundAction>,
    pub(crate) formatter_installs: Vec<(&'static str, BoundAction)>,
}

impl FormattingPageCallbacks {
    fn install_for(&self, formatter_id: &str) -> Option<BoundAction> {
        self.formatter_installs
            .iter()
            .find(|(id, _)| *id == formatter_id)
            .map(|(_, action)| *action)
    }
}

/// Read-only view data consumed by [`emit_formatting_page`].
pub(crate) struct FormattingPageView<'a> {
    pub(crate) snapshot: &'a FormatServiceSnapshot,
}

/// Drop-in wrapper matching `(writer, context, node)` for tests and standalone verification.
///
/// Production Settings uses [`emit_live`] with the cached non-blocking
/// `FormatterProbeService::snapshot()` so the UI thread never probes `PATH` per frame.
#[cfg(test)]
pub(crate) fn emit_formatting_page_default(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = context.shell.settings.settings_view();
    let cfg = FormatterConfig::hydrate_from_jsonc(&settings.jsonc_source);
    let snapshot = FormatServiceSnapshot {
        entries: kode_lsp::probe_formatters_live(),
        probing: false,
        format_on_save: cfg.format_on_save,
        installing_id: None,
        last_message: None,
    };
    let view = FormattingPageView { snapshot: &snapshot };
    let callbacks = FormattingPageCallbacks::default();
    emit_formatting_page(writer, context, node, &view, &callbacks);
}

/// Emits Editor -> Formatting from the cached non-blocking probe snapshot.
///
/// Overlays draft `editor.formatOnSave` so toggling reflects immediately without probing `PATH`
/// during emit and reverts cleanly on Cancel.
pub(crate) fn emit_live(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;
    let settings = context.shell.settings.settings_view();
    let cfg = FormatterConfig::hydrate_from_jsonc(&settings.jsonc_source);
    let mut snapshot = context.formatter_snapshot.cloned().unwrap_or_default();
    snapshot.format_on_save = cfg.format_on_save;
    let formatter_installs = kode_lsp::BUILTIN_FORMATTERS
        .iter()
        .enumerate()
        .map(|(idx, spec)| {
            (
                spec.formatter_id,
                super::route(context, actions::FMT_INSTALL_BASE + idx as u64),
            )
        })
        .collect();
    let view = FormattingPageView { snapshot: &snapshot };
    let callbacks = FormattingPageCallbacks {
        toggle_format_on_save: Some(super::route(context, actions::TOGGLE_FORMAT_ON_SAVE)),
        format_document: Some(super::route(context, actions::FORMAT_DOCUMENT)),
        cancel_install: Some(super::route(context, actions::FMT_CANCEL_INSTALL)),
        formatter_installs,
    };
    emit_formatting_page(writer, context, node, &view, &callbacks);
}

/// Emits the IDEA-style Code Formatting settings page.
pub(crate) fn emit_formatting_page(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    view: &FormattingPageView<'_>,
    callbacks: &FormattingPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    writer.container(node.child(10), s.section_card, |writer| {
        writer.text_styled(
            node.child(10).child(1),
            context.styles.text.title,
            &tr("fmt-mgr-title"),
        );
        writer.container(
            node.child(10).child(2),
            context.styles.shell.controls.menu_separator,
            |_| {},
        );
        emit_format_on_save_row(writer, context, node.child(11), view, callbacks);
        emit_format_document_row(writer, context, node.child(12), callbacks);
    });

    writer.container(node.child(20), s.section_card, |writer| {
        writer.container(node.child(21), s.quota_row, |writer| {
            writer.text_styled(
                node.child(21).child(1),
                context.styles.text.muted,
                &tr("fmt-mgr-col-formatter"),
            );
            writer.container(node.child(21).child(2), s.header_group, |writer| {
                writer.text_styled(
                    node.child(21).child(3),
                    context.styles.text.muted,
                    &tr("fmt-mgr-col-status"),
                );
                writer.text_styled(
                    node.child(21).child(4),
                    context.styles.text.muted,
                    &tr("fmt-mgr-col-action"),
                );
            });
        });
        writer.container(
            node.child(22),
            context.styles.shell.controls.menu_separator,
            |_| {},
        );
        for (idx, entry) in view.snapshot.entries.iter().enumerate() {
            let installing = view
                .snapshot
                .installing_id
                .as_deref()
                .is_some_and(|id| id == entry.formatter_id);
            emit_formatter_row(
                writer,
                context,
                node.child(100 + idx as u64),
                entry,
                installing,
                callbacks,
            );
        }
    });
}

fn emit_format_on_save_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    view: &FormattingPageView<'_>,
    callbacks: &FormattingPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.setting_row, |writer| {
        writer.container(node.child(1), s.setting_text_col, |writer| {
            writer.text_styled(
                node.child(2),
                context.styles.text.body,
                &tr("fmt-mgr-on-save-title"),
            );
            writer.text_styled(
                node.child(3),
                s.setting_desc,
                &tr("fmt-mgr-on-save-desc"),
            );
        });
        let track_style = if view.snapshot.format_on_save {
            s.switch_track_on
        } else {
            s.switch_track_off
        };
        writer.begin_container(node.child(10), track_style);
        if let Some(action) = callbacks.toggle_format_on_save {
            writer.on_click(action);
        }
        writer.a11y(SemanticRole::Button, &tr("fmt-mgr-on-save-title"));
        writer.begin_container(node.child(10).child(1), s.switch_knob);
        writer.end();
        writer.end();
    });
}

fn emit_format_document_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    callbacks: &FormattingPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.setting_row, |writer| {
        writer.text_styled(node.child(1), s.setting_desc, &tr("fmt-mgr-doc-hint"));
        if let Some(action) = callbacks.format_document {
            text_button(
                writer,
                node.child(2),
                s.action_btn_primary,
                &tr("fmt-mgr-doc-action"),
                context.styles.text.white,
                action,
            );
        }
    });
}

fn emit_formatter_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entry: &FormatterCatalogEntry,
    installing: bool,
    callbacks: &FormattingPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    let (status_key, status_fg) = match &entry.status {
        FormatterStatus::Installed(_) => ("fmt-mgr-status-installed", context.styles.text.accent),
        FormatterStatus::NotInstalled => ("fmt-mgr-status-not-installed", context.styles.text.warn),
    };
    let subtitle = match &entry.status {
        FormatterStatus::Installed(path) => format!("{} ({})", entry.executable, path.display()),
        FormatterStatus::NotInstalled => entry.install_hint.to_owned(),
    };
    writer.container(node, s.setting_row, |writer| {
        writer.container(node.child(1), s.setting_text_col, |writer| {
            writer.text_styled(node.child(2), context.styles.text.body, entry.display_label);
            writer.text_styled(node.child(3), s.setting_desc, &subtitle);
        });
        writer.container(node.child(4), s.header_group, |writer| {
            writer.container(node.child(5), s.provenance_badge, |writer| {
                writer.text_styled(node.child(6), status_fg, &tr(status_key));
            });
            if installing {
                if let Some(cancel) = callbacks.cancel_install {
                    text_button(
                        writer,
                        node.child(7),
                        s.action_btn,
                        &tr("lsp-mgr-action-cancel"),
                        context.styles.text.body,
                        cancel,
                    );
                }
            } else if !entry.status.is_installed() {
                if entry.can_auto_install() {
                    if let Some(install) = callbacks.install_for(entry.formatter_id) {
                        text_button(
                            writer,
                            node.child(7),
                            s.action_btn_primary,
                            &tr("fmt-mgr-action-install"),
                            context.styles.text.white,
                            install,
                        );
                    }
                } else {
                    writer.text_styled(
                        node.child(7),
                        context.styles.text.dim,
                        &tr("fmt-mgr-action-bundled"),
                    );
                }
            }
        });
    });
}
