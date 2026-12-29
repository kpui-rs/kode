// @author kongweiguang
#![deny(unsafe_code)]

//! Compact LSP statusbar pill, honoring the Wave 9 bridge pill when a server is attached.

use kpui::prelude::{NodeKey, SlotWriter};

use super::actions::StatusbarMsg;
use super::pickers::StatusbarPickerKind;
use super::right_pills::emit_clickable_pill;
use super::types::LspBadgeState;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;

/// Emits the compact LSP status pill, delegating to the Wave 9 bridge pill when attached.
pub(super) fn emit_lsp_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    lsp_state: LspBadgeState,
) {
    if let Some(lsp_bridge) = context.lsp_bridge {
        // Pass (0, 0) so error/warning counts stay exclusively in the left diagnostics pill
        // instead of repeating `E/W` counts on both sides of the statusbar.
        let pill = lsp_bridge.status_pill(0, 0);
        // Hide the pill while the server is idle; only busy/issued/ready/fault are meaningful.
        if matches!(pill.kind, kode_lsp::LspPillKind::Idle) {
            return;
        }
        super::super::overlays::lsp_popups::emit_lsp_status_pill(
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
