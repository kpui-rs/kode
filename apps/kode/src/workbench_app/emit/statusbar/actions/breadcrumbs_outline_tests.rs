// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for DD-11 breadcrumb sibling directory and symbol dropdowns.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering as AtomOrd};

use super::{accept_breadcrumb_entry, open_breadcrumb_dropdown, poll_breadcrumb_loads};
use crate::workbench_app::messages::WorkbenchState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn setup_breadcrumb_state() -> (PathBuf, WorkbenchState) {
    let dir = std::env::temp_dir().join(format!(
        "kode-dd11-crumb-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, AtomOrd::Relaxed)
    ));
    let sub = dir.join("src");
    std::fs::create_dir_all(&sub).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(sub.join("a.rs"), "fn alpha() {}\nfn beta() {}\n")
        .unwrap_or_else(|e| panic!("write a: {e}"));
    std::fs::write(sub.join("b.rs"), "fn gamma() {}\n")
        .unwrap_or_else(|e| panic!("write b: {e}"));
    std::fs::write(sub.join("z.rs"), "fn zeta() {}\n")
        .unwrap_or_else(|e| panic!("write z: {e}"));
    let nested = sub.join("nested");
    std::fs::create_dir_all(&nested).unwrap_or_else(|e| panic!("mkdir nested: {e}"));
    std::fs::write(nested.join("child.rs"), "pub fn child() {}\n")
        .unwrap_or_else(|e| panic!("write child: {e}"));
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
        .unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("src/a.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), kpui::types::WindowId::INVALID);
    state.lsp_bridge.intel_mut().set_document_symbols(
        1,
        vec![
            kode_lsp::LspDocumentSymbol {
                name: "alpha".to_owned(),
                kind: "fn".to_owned(),
                line: 1,
                col: 1,
                children: Vec::new(),
            },
            kode_lsp::LspDocumentSymbol {
                name: "beta".to_owned(),
                kind: "fn".to_owned(),
                line: 2,
                col: 1,
                children: Vec::new(),
            },
        ],
    );
    (dir, state)
}

fn wait_for_breadcrumb_load(state: &mut WorkbenchState) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while state.shell.breadcrumb_dropdown.loading && std::time::Instant::now() < deadline {
        let _ = poll_breadcrumb_loads(state);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn breadcrumb_file_dropdown_loads_siblings_and_switches() {
    let (dir, mut state) = setup_breadcrumb_state();
    open_breadcrumb_dropdown(&mut state, 1);
    wait_for_breadcrumb_load(&mut state);
    assert!(state.shell.breadcrumb_dropdown.open);
    let b_idx = state
        .shell
        .breadcrumb_dropdown
        .entries
        .iter()
        .position(|e| e.label == "b.rs")
        .unwrap_or_else(|| panic!("expected sibling b.rs"));
    accept_breadcrumb_entry(&mut state, b_idx);
    assert!(!state.shell.breadcrumb_dropdown.open);
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("src/b.rs")
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breadcrumb_symbol_dropdown_jumps_to_sibling_symbol() {
    let (dir, mut state) = setup_breadcrumb_state();
    open_breadcrumb_dropdown(&mut state, 2);
    assert!(state.shell.breadcrumb_dropdown.open);
    assert_eq!(state.shell.breadcrumb_dropdown.entries.len(), 2);
    let beta_idx = state
        .shell
        .breadcrumb_dropdown
        .entries
        .iter()
        .position(|e| e.line == Some(2))
        .unwrap_or_else(|| panic!("beta index"));
    accept_breadcrumb_entry(&mut state, beta_idx);
    assert!(!state.shell.breadcrumb_dropdown.open);
    assert_eq!(
        state
            .controller
            .borrow()
            .active_nav_location()
            .map(|(_, l, _)| l),
        Some(2)
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn outline_toggle_hash_roundtrips_56bit_route_encoding_losslessly() {
    use super::super::StatusbarMsg;
    use super::{outline_id_hash, reduce_dd11_statusbar, register_outline_id};
    let (dir, mut state) = setup_breadcrumb_state();

    // Verify we exercise an ID whose raw 64-bit FNV-1a hash has non-zero top byte.
    let mut chosen = String::new();
    for idx in 0..4096_u32 {
        let candidate = format!("lsp/struct::Item{idx}/fn::run");
        let mut raw: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in candidate.as_bytes() {
            raw ^= u64::from(*byte);
            raw = raw.wrapping_mul(0x0100_0000_01b3);
        }
        if (raw >> 56) != 0 {
            chosen = candidate;
            break;
        }
    }
    assert!(!chosen.is_empty(), "failed to find ID with non-zero top hash byte");

    let hash = register_outline_id(&chosen);
    assert_eq!(hash, outline_id_hash(&chosen));
    assert_eq!(hash >> 56, 0, "registered hash must fit inside 56-bit route payload");

    let decoded = StatusbarMsg::decode(StatusbarMsg::OutlineToggleNode(hash).encode());
    assert_eq!(decoded, StatusbarMsg::OutlineToggleNode(hash));

    reduce_dd11_statusbar(&mut state, decoded);
    assert!(
        state.lsp_bridge.intel().outline_collapsed.contains(&chosen),
        "first toggle must collapse the symbol path"
    );

    reduce_dd11_statusbar(&mut state, decoded);
    assert!(
        !state.lsp_bridge.intel().outline_collapsed.contains(&chosen),
        "second toggle must expand the symbol path"
    );

    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breadcrumb_folder_segment_opens_child_picker_preselects_active_and_toggles() {
    let (dir, mut state) = setup_breadcrumb_state();
    // Clicking folder segment `src` (index 0) opens children with active file `a.rs` pre-selected.
    open_breadcrumb_dropdown(&mut state, 0);
    wait_for_breadcrumb_load(&mut state);
    assert!(state.shell.breadcrumb_dropdown.open);
    assert_eq!(state.shell.breadcrumb_dropdown.focused_index, Some(0));
    let selected_label = state
        .shell
        .breadcrumb_dropdown
        .entries
        .get(state.shell.breadcrumb_dropdown.selected)
        .map(|e| e.label.as_str());
    assert_eq!(selected_label, Some("a.rs"));

    // Drilling into subfolder `nested` stays open and resets selection to index 0.
    let nested_idx = state
        .shell
        .breadcrumb_dropdown
        .entries
        .iter()
        .position(|e| e.is_dir && e.label == "nested")
        .unwrap_or_else(|| panic!("expected nested directory entry"));
    accept_breadcrumb_entry(&mut state, nested_idx);
    wait_for_breadcrumb_load(&mut state);
    assert!(state.shell.breadcrumb_dropdown.open);
    assert_eq!(state.shell.breadcrumb_dropdown.selected, 0);
    assert!(
        state
            .shell
            .breadcrumb_dropdown
            .entries
            .iter()
            .any(|e| e.label == "child.rs")
    );

    // Re-clicking the active segment toggles the popup closed cleanly.
    open_breadcrumb_dropdown(&mut state, 0);
    assert!(!state.shell.breadcrumb_dropdown.open);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breadcrumb_file_segment_preselects_current_file_even_when_not_first() {
    let (dir, mut state) = setup_breadcrumb_state();
    state
        .controller
        .borrow_mut()
        .open_file("src/z.rs")
        .unwrap_or_else(|e| panic!("open z: {e}"));
    open_breadcrumb_dropdown(&mut state, 1);
    wait_for_breadcrumb_load(&mut state);
    assert!(state.shell.breadcrumb_dropdown.open);
    let selected = state.shell.breadcrumb_dropdown.selected;
    assert!(selected > 0, "expected z.rs to be pre-selected past index 0");
    assert_eq!(
        state
            .shell
            .breadcrumb_dropdown
            .entries
            .get(selected)
            .map(|e| e.label.as_str()),
        Some("z.rs")
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breadcrumb_emitted_folder_primary_action_opens_popup_and_symbol_opens_picker() {
    use super::super::StatusbarMsg;
    use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

    let (dir, _) = setup_breadcrumb_state();
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .controller
        .borrow_mut()
        .open_file("src/a.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let _ = session.runtime.rebuild_frame();
    let status_scope = session.scopes.status;
    let kernel = session.runtime.kernel();
    let bc_row = NodeKey::from_str("kode/statusbar").child(3);
    let dir_seg_key = bc_row.child(10);
    let slots = kernel.committed_scope_slots(status_scope).unwrap_or(&[]);
    assert!(
        slots.iter().any(|s| s.key == dir_seg_key),
        "expected folder breadcrumb segment slot"
    );
    // Dispatching the folder segment click opens the breadcrumb popup anchored in the overlay scope.
    let _ = session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::Statusbar(
        StatusbarMsg::BreadcrumbClick(0),
    ));
    let _ = session.runtime.rebuild_frame();
    let overlay_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let card_key = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
    assert!(
        overlay_slots.iter().any(|s| s.key == card_key),
        "expected breadcrumb popup card after folder click"
    );
    // Symbol segment action opens the Go to Symbol quick-open picker.
    let _ = session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::Statusbar(
        StatusbarMsg::BreadcrumbOpenSymbols,
    ));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    assert!(st.0.shell.w6.quick_open.open);
    assert_eq!(
        st.0.shell.w6.quick_open.mode(),
        crate::workbench_app::quick_open::QuickOpenMode::Symbols
    );
    assert!(!st.0.shell.breadcrumb_dropdown.open);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
