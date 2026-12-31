// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 54 tests for interactive statusbar pickers: Go to Line, undoable EOL conversion with
//! `ToastSeverity::Success`, live Spaces/Tabs switching, `overlay_sig`, and scrim a11y clamping.

use kode_buffer::LineEnding;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::super::actions::StatusbarMsg;
use super::super::pickers::{
    EOL_DISPLAY_LABELS, EncodingPickerMode, PICKER_MARGIN_RIGHT_PX, StatusbarPickerKind,
    StatusbarPickerState, compute_picker_card_width, compute_picker_origin,
};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::impact::ImpactSnapshot;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::services::notifications::ToastSeverity;

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-w54-sb-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

fn scope_text_labels(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    scope: kpui::prelude::ScopeId,
) -> Vec<String> {
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    slots
        .iter()
        .filter_map(|slot| kernel.committed_text(scope, slot).map(str::to_owned))
        .collect()
}

/// Verifies every statusbar picker scrim exposes `SemanticRole::Region` (zero phantom Buttons)
/// and clamps cleanly above the bottom status bar across normal and compact viewports.
#[test]
fn all_statusbar_picker_scrims_expose_region_and_clamp_above_statusbar() {
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let scrim = NodeKey::from_str("kode/statusbar/picker/scrim");
    let picker_root = NodeKey::from_str("kode/statusbar/picker");
    for kind in [
        StatusbarPickerKind::CodeFontSize,
        StatusbarPickerKind::Language,
        StatusbarPickerKind::Encoding,
        StatusbarPickerKind::Eol,
        StatusbarPickerKind::Indent,
        StatusbarPickerKind::LspStatus,
        StatusbarPickerKind::VisibilityMenu,
    ] {
        let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ClosePicker));
        session
            .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(kind)))
            .unwrap_or_else(|e| panic!("open {kind:?}: {e}"));
        let overlay = session.scopes.overlay;
        let kernel = session.runtime.kernel();
        let idx = kernel
            .committed_scope_slots(overlay)
            .unwrap_or(&[])
            .iter()
            .position(|slot| slot.key == scrim)
            .unwrap_or_else(|| panic!("missing scrim for {kind:?}"));
        let a11y = kernel.committed_a11y(overlay, idx as u32);
        assert_eq!(
            a11y.map(|(role, _)| role),
            Some(SemanticRole::Region),
            "{kind:?} scrim must expose SemanticRole::Region, got {a11y:?}"
        );
        let root_idx = kernel
            .committed_scope_slots(overlay)
            .unwrap_or(&[])
            .iter()
            .position(|slot| slot.key == picker_root)
            .unwrap_or_else(|| panic!("missing picker root for {kind:?}"));
        let root_a11y = kernel.committed_a11y(overlay, root_idx as u32);
        assert_eq!(
            root_a11y.map(|(role, _)| role),
            Some(SemanticRole::Menu),
            "{kind:?} picker card must expose SemanticRole::Menu, got {root_a11y:?}"
        );
        let ov = kernel
            .committed_layout_override(overlay, kpui::types::LocalNodeKey::semantic(picker_root))
            .unwrap_or_else(|| panic!("missing anchored offset for {kind:?}"));
        let card_w =
            compute_picker_card_width(1280.0, kind, &StatusbarPickerState::default());
        assert!(ov.offset_x_px() >= 8.0 && ov.offset_x_px() + card_w <= 1280.0 - PICKER_MARGIN_RIGHT_PX + f32::EPSILON);
        assert!((ov.width_px() - card_w).abs() < f32::EPSILON);
        assert!(ov.offset_y_px() >= 8.0 && ov.offset_y_px() < 820.0 - 26.0);

        let (x, y, est_h) =
            compute_picker_origin(1280.0, 820.0, kind, &StatusbarPickerState::default());
        assert!(x >= 8.0 && x + card_w <= 1280.0 - PICKER_MARGIN_RIGHT_PX + f32::EPSILON);
        assert!(y >= 8.0 && y + est_h <= 820.0 - 26.0 - 6.0 + f32::EPSILON);
    }
    // Tiny viewport keeps origin safely inside positive screen coordinates and right margin.
    let tiny_state = StatusbarPickerState::default();
    let (tx, ty, _) = compute_picker_origin(200.0, 120.0, StatusbarPickerKind::Eol, &tiny_state);
    let tiny_w = compute_picker_card_width(200.0, StatusbarPickerKind::Eol, &tiny_state);
    assert_eq!(tx, 8.0);
    assert_eq!(ty, 8.0);
    assert!(tx + tiny_w <= 200.0 - PICKER_MARGIN_RIGHT_PX + f32::EPSILON);
}

/// Verifies clicking `Ln X, Col Y` opens Go to Line populated with active document metadata.
#[test]
fn open_go_to_line_from_statusbar_populates_active_document_context() {
    let dir = make_temp_dir("goto");
    let content = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\n";
    std::fs::write(dir.join("notes.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new().with_font_size_px(16.0),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let _ = st.0.controller.borrow_mut().open_file("notes.rs");
    }
    // Open an unrelated picker first to confirm Go to Line closes it cleanly.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
        StatusbarPickerKind::Eol,
    )));
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::OpenGoToLine))
        .unwrap_or_else(|e| panic!("OpenGoToLine: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.statusbar_picker.open, None);
        assert!(st.0.shell.w6.quick_open.open);
        assert_eq!(st.0.shell.w6.quick_open.mode(), QuickOpenMode::GoToLine);
        assert!(
            st.0.shell.w6.quick_open.active_line_count >= 6,
            "Go to Line must receive live active line count, got {}",
            st.0.shell.w6.quick_open.active_line_count
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies `LF` -> `CRLF` picker conversion rewrites buffer, updates pill, emits a
/// `ToastSeverity::Success` toast, and reverts completely on one single `undo_active()`.
#[test]
fn eol_picker_converts_with_success_toast_and_single_undo_restores_lf() {
    let dir = make_temp_dir("eol-undo");
    std::fs::write(dir.join("main.rs"), "fn a() {}\nfn b() {}\n")
        .unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new().with_font_size_px(16.0),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let _ = st.0.controller.borrow_mut().open_file("main.rs");
    }

    // Open EOL picker and verify descriptive Unix/Windows labels expose MenuItem a11y roles.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
        StatusbarPickerKind::Eol,
    )));
    assert_eol_menu_roles(&session);

    // Select CRLF -> converts bytes, updates pill live, emits Success toast.
    session
        .dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEol(1)))
        .unwrap_or_else(|e| panic!("SetEol CRLF: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let buf = c.active_buffer().unwrap_or_else(|| panic!("missing buf"));
        assert_eq!(buf.metadata().line_ending(), LineEnding::CrLf);
        assert_eq!(buf.read_text().unwrap_or_default(), "fn a() {}\r\nfn b() {}\r\n");
        assert_eq!(c.view().eol, "CRLF");
        drop(c);
        let (toasts, _) = st.0.shell.notifications.visible_toasts();
        assert!(
            toasts.iter().any(|t| t.severity == ToastSeverity::Success && t.body.contains("CRLF")),
            "expected Success toast mentioning CRLF, got {toasts:?}"
        );
    }
    assert!(
        scope_text_labels(&session, session.scopes.status)
            .iter()
            .any(|t| t == "CRLF"),
        "statusbar pill must update live to CRLF"
    );

    // Single Ctrl+Z restores LF bytes, metadata, and live statusbar pill.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let undone = st.0.controller.borrow_mut().undo_active();
        assert_eq!(undone, Ok(true), "EOL conversion must be a single undo step");
    }
    let _ = session.runtime.rebuild_frame();
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let buf = c.active_buffer().unwrap_or_else(|| panic!("missing buf"));
        assert_eq!(buf.metadata().line_ending(), LineEnding::Lf);
        assert_eq!(buf.read_text().unwrap_or_default(), "fn a() {}\nfn b() {}\n");
        assert_eq!(c.view().eol, "LF");
    }
    assert!(
        scope_text_labels(&session, session.scopes.status)
            .iter()
            .any(|t| t == "LF"),
        "statusbar pill must revert live to LF after single undo"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_eol_menu_roles(session: &crate::fixture::WorkbenchSession<HeadlessHost>) {
    let overlay_texts = scope_text_labels(session, session.scopes.overlay);
    for desc in EOL_DISPLAY_LABELS {
        assert!(
            overlay_texts.iter().any(|t| t.contains(desc)),
            "expected EOL picker label `{desc}` in {overlay_texts:?}"
        );
    }
    let picker_root = NodeKey::from_str("kode/statusbar/picker");
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let card_idx = slots
        .iter()
        .position(|s| s.key == picker_root)
        .unwrap_or_else(|| panic!("missing picker card"));
    assert_eq!(
        kernel.committed_a11y(session.scopes.overlay, card_idx as u32).map(|(r, _)| r),
        Some(SemanticRole::Menu)
    );
    for (child_idx, expected) in [(1_u64, "LF (Unix)"), (2_u64, "CRLF (Windows)")] {
        let row_idx = slots
            .iter()
            .position(|s| s.key == picker_root.child(child_idx))
            .unwrap_or_else(|| panic!("missing EOL row {expected}"));
        assert_eq!(
            kernel.committed_a11y(session.scopes.overlay, row_idx as u32),
            Some((SemanticRole::MenuItem, expected))
        );
    }
}

/// Verifies `Spaces: 4` -> `Spaces: 2` and `Tabs: 4` update the pill live and affect Tab edits.
#[test]
fn indent_picker_updates_statusbar_pill_and_tab_insertion_live() {
    let dir = make_temp_dir("indent");
    std::fs::write(dir.join("lib.rs"), "fn demo() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new().with_font_size_px(16.0),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let _ = st.0.controller.borrow_mut().open_file("lib.rs");
    }

    // Roundtrip lossless encoding for SetIndent.
    let encoded = StatusbarMsg::SetIndent { size: 4, use_tabs: true }.encode();
    assert_eq!(
        StatusbarMsg::decode(encoded),
        StatusbarMsg::SetIndent { size: 4, use_tabs: true }
    );

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetIndent {
        size: 2,
        use_tabs: false,
    }));
    assert!(
        scope_text_labels(&session, session.scopes.status)
            .iter()
            .any(|t| t == "Spaces: 2"),
        "statusbar pill must update live to Spaces: 2"
    );
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetIndent {
        size: 4,
        use_tabs: true,
    }));
    assert!(
        scope_text_labels(&session, session.scopes.status)
            .iter()
            .any(|t| t == "Tabs: 4"),
        "statusbar pill must update live to Tabs: 4"
    );

    // Confirm Tab inserts a real `\t` character when Tabs mode is active.
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("lib.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        WindowId::INVALID,
    );
    crate::workbench_app::emit::statusbar::actions::reduce_statusbar(
        &mut state,
        StatusbarMsg::SetIndent {
            size: 4,
            use_tabs: true,
        },
    )
    .unwrap_or_else(|e| panic!("SetIndent: {e}"));
    assert!(crate::workbench_app::input::editor::edit_entry::handle_editor_tab(&mut state, false));
    let c = state.controller.borrow_mut();
    let text = c
        .active_buffer()
        .unwrap_or_else(|| panic!("buf"))
        .read_text()
        .unwrap_or_default();
    assert!(text.starts_with('\t'), "expected Tab insertion, got {text:?}");
    drop(c);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies `overlay_sig` changes across picker switches, language scroll, and encoding mode.
#[test]
fn statusbar_picker_transitions_invalidate_overlay_signature() {
    let dir = make_temp_dir("sig");
    let wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        WindowId::INVALID,
    );
    let sig_closed = ImpactSnapshot::capture(&state).overlay_sig;

    state.shell.statusbar_picker.toggle(StatusbarPickerKind::Eol);
    let sig_eol = ImpactSnapshot::capture(&state).overlay_sig;
    assert_ne!(sig_closed, sig_eol, "opening EOL picker must change overlay_sig");

    state.shell.statusbar_picker.toggle(StatusbarPickerKind::Indent);
    let sig_indent = ImpactSnapshot::capture(&state).overlay_sig;
    assert_ne!(sig_eol, sig_indent, "switching EOL -> Indent must change overlay_sig");

    state.shell.statusbar_picker.toggle(StatusbarPickerKind::Language);
    let sig_lang = ImpactSnapshot::capture(&state).overlay_sig;
    assert_ne!(sig_indent, sig_lang, "switching Indent -> Language must change overlay_sig");

    state.shell.statusbar_picker.language_scroll = 5;
    let sig_scroll = ImpactSnapshot::capture(&state).overlay_sig;
    assert_ne!(sig_lang, sig_scroll, "scrolling Language picker must change overlay_sig");

    state.shell.statusbar_picker.toggle(StatusbarPickerKind::Encoding);
    let sig_enc = ImpactSnapshot::capture(&state).overlay_sig;
    state.shell.statusbar_picker.encoding_mode = EncodingPickerMode::Save;
    let sig_enc_save = ImpactSnapshot::capture(&state).overlay_sig;
    assert_ne!(sig_enc, sig_enc_save, "toggling encoding mode must change overlay_sig");

    state.shell.statusbar_picker.close();
    assert_eq!(ImpactSnapshot::capture(&state).overlay_sig, sig_closed);
    let _ = std::fs::remove_dir_all(&dir);
}
