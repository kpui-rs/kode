// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 55 regression tests for statusbar picker card width fitting, right-edge margin clamping,
//! and per-row `SemanticRole::Menu` / `SemanticRole::MenuItem` accessibility semantics.

use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::super::actions::StatusbarMsg;
use super::super::pickers::{
    EOL_FOOTER_HINT, EOL_FOOTER_HINT_ZH, EOL_FOOTER_PAD_X_PX, INDENT_OPTIONS,
    StatusbarPickerKind, StatusbarPickerState, compute_picker_card_width, compute_picker_origin,
    estimated_picker_text_width,
};
use crate::workbench_app::i18n::tr_in;
use crate::workbench_app::messages::WorkbenchMsg;
use kode_core::i18n::LocaleId;

/// Verifies EOL and Encoding picker cards comfortably fit EN/ZH footer hints with `>= 16px`
/// horizontal padding and reserve a `>= 12px` right clearance from `viewport_w`.
#[test]
fn statusbar_picker_cards_fit_footer_hints_and_right_margin() {
    let state = StatusbarPickerState::default();
    assert_eq!(tr_in(LocaleId::EnUs, "statusbar-eol-footer-hint"), EOL_FOOTER_HINT);
    assert_eq!(tr_in(LocaleId::ZhCn, "statusbar-eol-footer-hint"), EOL_FOOTER_HINT_ZH);
    for viewport_w in [1280.0_f32, 900.0] {
        let eol_w = compute_picker_card_width(viewport_w, StatusbarPickerKind::Eol, &state);
        let (eol_x, _, _) =
            compute_picker_origin(viewport_w, 820.0, StatusbarPickerKind::Eol, &state);
        for hint in [EOL_FOOTER_HINT, EOL_FOOTER_HINT_ZH] {
            let eol_hint_w = estimated_picker_text_width(hint, 12.0);
            assert!(
                eol_w - 2.0 - EOL_FOOTER_PAD_X_PX - eol_hint_w >= 16.0,
                "EOL card ({eol_w}px) must fit `{hint}` ({eol_hint_w}px) with >= 16px horizontal padding"
            );
        }
        assert!(
            eol_x + eol_w <= viewport_w - 12.0 + f32::EPSILON,
            "EOL card must keep >= 12px right margin at {viewport_w}px: x={eol_x}, w={eol_w}"
        );

        let enc_w = compute_picker_card_width(viewport_w, StatusbarPickerKind::Encoding, &state);
        let (enc_x, _, _) =
            compute_picker_origin(viewport_w, 820.0, StatusbarPickerKind::Encoding, &state);
        for hint in [
            "Re-decodes file bytes from disk",
            "Re-encodes and saves file bytes to disk",
            "Read-only preview; direct overwrite disabled",
            "只读预览，禁直接覆盖保存",
            "存在未保存更改，请先确认",
        ] {
            let hint_w = estimated_picker_text_width(hint, 12.0);
            assert!(
                enc_w - 2.0 - hint_w >= 16.0,
                "Encoding card ({enc_w}px) must fit `{hint}` ({hint_w}px) with >= 16px padding"
            );
        }
        assert!(enc_x + enc_w <= viewport_w - 12.0 + f32::EPSILON);
    }
    let indent_w = compute_picker_card_width(1280.0, StatusbarPickerKind::Indent, &state);
    assert!(indent_w >= 220.0, "Indent card must be >= 220px wide, got {indent_w}");
}

/// Verifies live emitted roles and snapped layout bounds for Indent and EOL pickers:
/// `SemanticRole::Region` scrim, `SemanticRole::Menu` card, and `SemanticRole::MenuItem` rows.
#[test]
fn statusbar_picker_exposes_menu_roles_and_snapped_bounds_stay_inside_card() {
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
            StatusbarPickerKind::Indent,
        )))
        .unwrap_or_else(|e| panic!("open indent picker: {e}"));
    let overlay = session.scopes.overlay;
    let scrim = NodeKey::from_str("kode/statusbar/picker/scrim");
    let picker_root = NodeKey::from_str("kode/statusbar/picker");
    {
        let kernel = session.runtime.kernel();
        let slots = kernel.committed_scope_slots(overlay).unwrap_or(&[]);
        let role_of = |key: NodeKey| {
            slots
                .iter()
                .position(|s| s.key == key)
                .and_then(|idx| kernel.committed_a11y(overlay, idx as u32))
        };
        assert_eq!(role_of(scrim).map(|(r, _)| r), Some(SemanticRole::Region));
        assert_eq!(role_of(picker_root).map(|(r, _)| r), Some(SemanticRole::Menu));
        for (idx, &(label, _, _)) in INDENT_OPTIONS.iter().enumerate() {
            assert_eq!(
                role_of(picker_root.child(1 + idx as u64)),
                Some((SemanticRole::MenuItem, label)),
                "indent option row `{label}` must expose SemanticRole::MenuItem"
            );
        }
    }

    // Open EOL picker and verify real layout-engine snapped bounds.
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
            StatusbarPickerKind::Eol,
        )))
        .unwrap_or_else(|e| panic!("open eol picker: {e}"));
    assert_eol_snapped_bounds(&session, overlay, picker_root);
}

fn assert_eol_snapped_bounds(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    overlay: kpui::prelude::ScopeId,
    picker_root: NodeKey,
) {
    let ov_state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let scopes = session.scopes.all();
    let palette = ov_state.0.shell.theme.palette();
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        kpui::prelude::ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = kpui::runtime::FramePipeline::default();
    let snap = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"));
    let overlay_slots = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    let card_slot = overlay_slots
        .iter()
        .position(|s| s.key == picker_root)
        .unwrap_or_else(|| panic!("missing eol card slot"));
    let footer_slot = overlay_slots
        .iter()
        .position(|s| s.key == picker_root.child(90))
        .unwrap_or_else(|| panic!("missing eol footer slot"));
    let card_id = session
        .runtime
        .kernel()
        .committed_scope_node_id(overlay, card_slot)
        .unwrap_or_else(|| panic!("missing eol card id"));
    let footer_id = session
        .runtime
        .kernel()
        .committed_scope_node_id(overlay, footer_slot)
        .unwrap_or_else(|| panic!("missing eol footer id"));
    let card_rect = snap
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == card_id)
        .map(|(_, r)| *r)
        .unwrap_or_else(|| panic!("missing eol card rect"));
    let footer_rect = snap
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == footer_id)
        .map(|(_, r)| *r)
        .unwrap_or_else(|| panic!("missing eol footer rect"));
    assert!(
        card_rect.origin.x.0 + card_rect.size.width.0 <= 1280 - 12,
        "snapped EOL card must keep >= 12px right margin: {card_rect:?}"
    );
    assert!(
        footer_rect.origin.x.0 + footer_rect.size.width.0
            < card_rect.origin.x.0 + card_rect.size.width.0,
        "snapped EOL footer text must stay strictly inside card border: footer={footer_rect:?}, card={card_rect:?}"
    );
}
