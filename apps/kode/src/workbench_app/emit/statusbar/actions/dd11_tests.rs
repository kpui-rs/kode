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

#[test]
fn breadcrumb_file_dropdown_loads_siblings_and_switches() {
    let (dir, mut state) = setup_breadcrumb_state();
    open_breadcrumb_dropdown(&mut state, 1);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while state.shell.breadcrumb_dropdown.loading && std::time::Instant::now() < deadline {
        let _ = poll_breadcrumb_loads(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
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
