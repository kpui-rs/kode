// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests ensuring deferred close requests on borrow contention are never lost.

use std::cell::RefCell;
use std::rc::Rc;

use kpui::prelude::{Application, CloseDecision, WindowId};

use super::{KodeWorkbench, WorkbenchApp};
use crate::workbench_app::messages::WorkbenchState;

#[test]
fn contended_close_is_deferred_and_resolved_after_borrow_release() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-deferred-close-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    let controller = Rc::new(RefCell::new(wb));
    let settings = kode_core::WorkbenchSettings::default();
    let mut app = WorkbenchApp::new(Rc::clone(&controller), &settings);
    let mut state = kpui::prelude::ValueState(WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID));

    // Hold a mutable borrow to simulate re-entrant contention during Alt+F4 / WM_CLOSE.
    let guard = controller.borrow_mut();
    assert_eq!(app.on_close_requested(&mut state, WindowId::INVALID), CloseDecision::Veto);
    assert!(app.has_deferred_close(), "contended close must set deferred_close_requested");
    drop(guard);

    // Once contention clears, draining retries the close and resolves cleanly.
    assert_eq!(app.drain_deferred_close(&mut state, WindowId::INVALID), CloseDecision::Allow);
    assert!(!app.has_deferred_close(), "deferred flag must clear after retry");

    let _ = std::fs::remove_dir_all(&root);
}
