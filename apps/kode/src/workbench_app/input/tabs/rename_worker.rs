// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker channel for non-blocking `Shift+F6` inline tab renames.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};

use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::messages::WorkbenchState;

struct TabRenameOutcome {
    view_raw: u64,
    old_rel: String,
    new_rel: String,
    result: Result<(), String>,
}

struct TabRenameChannel {
    tx: SyncSender<TabRenameOutcome>,
    rx: Receiver<TabRenameOutcome>,
    in_flight: bool,
}

thread_local! {
    static TAB_RENAME_CHANNEL: RefCell<Option<TabRenameChannel>> = const { RefCell::new(None) };
}

fn with_rename_channel<R>(f: impl FnOnce(&mut TabRenameChannel) -> R) -> R {
    TAB_RENAME_CHANNEL.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let ch = borrow.get_or_insert_with(|| {
            let (tx, rx) = mpsc::sync_channel(8);
            TabRenameChannel { tx, rx, in_flight: false }
        });
        f(ch)
    })
}

/// Spawns a bounded background rename job; returns `false` if another rename is in flight.
pub(super) fn spawn_tab_rename(
    view_raw: u64,
    old_rel: String,
    new_rel: String,
    old_abs: PathBuf,
    new_abs: PathBuf,
    wake: Option<AsyncWakeHandle>,
) -> Result<(), &'static str> {
    let tx_opt = with_rename_channel(|ch| {
        if ch.in_flight {
            return None;
        }
        ch.in_flight = true;
        Some(ch.tx.clone())
    });
    let Some(tx) = tx_opt else {
        return Ok(());
    };
    let spawned = std::thread::Builder::new()
        .name("kode-tab-rename".to_owned())
        .spawn(move || {
            let result = super::rename_file_preserving_case(&old_abs, &new_abs);
            let _ = tx.try_send(TabRenameOutcome { view_raw, old_rel, new_rel, result });
            if let Some(handle) = wake {
                handle.notify();
            }
        });
    if spawned.is_err() {
        with_rename_channel(|ch| ch.in_flight = false);
        return Err("failed to start rename worker");
    }
    Ok(())
}

/// Drains completed background `Shift+F6` inline tab renames non-blockingly.
pub(crate) fn poll_pending_tab_rename(state: &mut WorkbenchState) -> bool {
    let mut outcomes = Vec::new();
    with_rename_channel(|ch| {
        while let Ok(out) = ch.rx.try_recv() {
            ch.in_flight = false;
            outcomes.push(out);
        }
    });
    let mut changed = false;
    for outcome in outcomes {
        changed = true;
        match outcome.result {
            Ok(()) => {
                if let Ok(mut c) = state.controller.try_borrow_mut() {
                    c.apply_path_rewrites(&[crate::explorer::ops::PathRewrite {
                        old_path: outcome.old_rel,
                        new_path: outcome.new_rel,
                    }]);
                }
                if state
                    .shell
                    .w6
                    .tabs_ui
                    .rename
                    .as_ref()
                    .is_some_and(|r| r.view_raw == outcome.view_raw)
                {
                    state.shell.w6.tabs_ui.rename = None;
                }
            }
            Err(err) => {
                if let Some(active) = state.shell.w6.tabs_ui.rename.as_mut() {
                    active.error = Some(err);
                }
            }
        }
    }
    changed
}
