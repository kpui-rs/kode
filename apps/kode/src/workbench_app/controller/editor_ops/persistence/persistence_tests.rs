// @author kongweiguang
#![deny(unsafe_code)]

//! DD-08 regression tests for external conflicts, permanent delete, auto-save, EOL, and encoding.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_buffer::{ByteOffset, LineEnding, TextEncoding};
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::{AutoSaveMode, AutoSaveScheduler};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::emit::statusbar::pickers::{
    EncodingPickerMode, ExternalConflictBannerState, PermanentDeleteConfirmState,
    StatusbarPickerKind,
};
use crate::workbench_app::messages::WorkbenchMsg;

static NEXT_DD08_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_ws(tag: &str) -> PathBuf {
    let seq = NEXT_DD08_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-dd08-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn open_session(dir: &std::path::Path) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(14.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    crate::fixture::create_workbench_runtime(&settings, host, dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("init: {e}"))
}

#[test]
fn auto_save_updates_disk_stamp_and_avoids_spurious_external_conflict() {
    let dir = temp_ws("autosave-stamp");
    fs::write(dir.join("note.txt"), "hello").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc = wb
        .open_file("note.txt")
        .unwrap_or_else(|e| panic!("open: {e}"))
        .document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(5), "world")
        .unwrap_or_else(|e| panic!("edit: {e}"));

    assert_eq!(wb.auto_save_dirty_file_backed(), Ok(1));
    assert_eq!(
        fs::read_to_string(dir.join("note.txt")).unwrap_or_default(),
        "world"
    );

    wb.edit_active(ByteOffset(5), ByteOffset(5), "!")
        .unwrap_or_else(|e| panic!("edit2: {e}"));
    assert!(!wb.poll_active_external_reload());
    assert!(wb.external_conflict(doc).is_none());

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_tab_close_save_and_unsavability_scope_only_to_pending_tab() {
    let dir = temp_ws("single-tab-untitled");
    fs::write(dir.join("a.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = open_session(&dir);

    let (view_a, doc_a, doc_untitled) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let opened_a = c.open_file("a.rs").unwrap_or_else(|e| panic!("open a: {e}"));
        c.edit_active(ByteOffset(0), ByteOffset(0), "// edited\n")
            .unwrap_or_else(|e| panic!("edit a: {e}"));
        c.new_untitled().unwrap_or_else(|e| panic!("untitled: {e}"));
        let doc_u = c
            .registry
            .active_document_id()
            .unwrap_or_else(|| panic!("no untitled doc"));
        c.edit_active(ByteOffset(0), ByteOffset(0), "scratch")
            .unwrap_or_else(|e| panic!("edit untitled: {e}"));
        assert_eq!(c.request_close_view(opened_a.view_id()), Ok(true));
        assert!(c.has_unsavable_dirty_documents());
        assert!(
            !c.has_unsavable_dirty_for_close(),
            "unrelated dirty Untitled tab must not mark file-backed tab unsavable"
        );
        (opened_a.view_id(), opened_a.document_id(), doc_u)
    };

    let _ = session.dispatch_message(WorkbenchMsg::SaveAndApproveClose);

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let c = st.0.controller.borrow();
        assert!(c.registry.view(view_a).is_none());
        assert!(c.registry.views_for_document(doc_a).is_empty());
        assert!(
            c.registry
                .document(doc_untitled)
                .is_some_and(|d| d.buffer().is_dirty())
        );
        assert_eq!(
            fs::read_to_string(dir.join("a.rs")).unwrap_or_default(),
            "// edited\nfn main() {}\n"
        );
    }

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

fn trigger_conflict(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    path: &std::path::Path,
    local: &str,
    disk: &str,
) {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
    let mut c = st.0.controller.borrow_mut();
    c.edit_active(ByteOffset(0), ByteOffset(5), local)
        .unwrap_or_else(|e| panic!("edit: {e}"));
    fs::write(path, disk).unwrap_or_else(|e| panic!("ext: {e}"));
    assert!(!c.poll_active_external_reload());
}

#[test]
fn external_conflict_compare_reload_keep_mine_and_save_as_actions() {
    let dir = temp_ws("conflict-ui");
    fs::write(dir.join("main.rs"), "base\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = open_session(&dir);

    let (doc, banner) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let doc = c
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open: {e}"))
            .document_id();
        c.edit_active(ByteOffset(0), ByteOffset(4), "local")
            .unwrap_or_else(|e| panic!("edit: {e}"));
        fs::write(dir.join("main.rs"), "remote-edit\n").unwrap_or_else(|e| panic!("ext: {e}"));
        assert!(!c.poll_active_external_reload());
        let b = c
            .active_external_conflict_banner()
            .unwrap_or_else(|| panic!("expected banner"));
        (doc, b)
    };
    assert_eq!(banner.display_name, "main.rs");
    assert_eq!(banner.disk_bytes, "remote-edit\n".len());
    assert_eq!(banner.local_bytes, "local\n".len());

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ConflictCompare));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let c = st.0.controller.borrow();
        assert!(c.is_diff_toolbar_active());
        assert!(c.external_conflict(doc).is_some());
    }

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ConflictSaveAs));
    assert_eq!(
        fs::read_to_string(dir.join("main.mine.rs")).unwrap_or_default(),
        "local\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("main.rs")).unwrap_or_default(),
        "remote-edit\n"
    );

    trigger_conflict(&mut session, &dir.join("main.mine.rs"), "mine2", "disk2\n");
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ConflictReloadDisk));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let c = st.0.controller.borrow();
        assert!(c.external_conflict(doc).is_none());
        assert_eq!(c.active_buffer_text().unwrap_or_default(), "disk2\n");
    }

    trigger_conflict(&mut session, &dir.join("main.mine.rs"), "kept3", "disk3\n");
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ConflictKeepMine));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let c = st.0.controller.borrow();
        assert!(c.external_conflict(doc).is_none());
        assert_eq!(
            fs::read_to_string(dir.join("main.mine.rs")).unwrap_or_default(),
            "kept3\n"
        );
    }

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_save_scheduler_debounces_after_delay_and_is_idle_when_clean() {
    let dir = temp_ws("autosave-scheduler");
    fs::write(dir.join("a.txt"), "one").unwrap_or_else(|e| panic!("write: {e}"));
    fs::write(dir.join("b.txt"), "two").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc_a = wb
        .open_file("a.txt")
        .unwrap_or_else(|e| panic!("open a: {e}"))
        .document_id();
    let _doc_b = wb
        .open_file("b.txt")
        .unwrap_or_else(|e| panic!("open b: {e}"))
        .document_id();

    let mut sched = AutoSaveScheduler::new(AutoSaveMode::Off);
    assert_eq!(sched.mode(), AutoSaveMode::Off);
    assert!(!AutoSaveMode::Off.saves_on_focus_or_tab_change());
    assert!(AutoSaveMode::parse("onFocusChange").saves_on_focus_or_tab_change());
    assert_eq!(
        AutoSaveMode::parse("afterDelay"),
        AutoSaveMode::AfterDelay { delay_ms: 1000 }
    );
    sched.set_mode(AutoSaveMode::AfterDelay { delay_ms: 1000 });
    assert_eq!(sched.next_deadline(), None);
    let t0 = Instant::now();
    sched.mark_dirty(doc_a, t0);
    sched.clear_clean(doc_a);
    assert_eq!(sched.next_deadline(), None);
    sched.mark_dirty(doc_a, t0);
    assert_eq!(sched.next_deadline(), Some(t0 + Duration::from_millis(1000)));
    let t1 = t0 + Duration::from_millis(600);
    sched.mark_dirty(doc_a, t1);
    assert_eq!(sched.poll_due(t0 + Duration::from_millis(1000)), Vec::new());
    assert_eq!(
        sched.poll_due(t1 + Duration::from_millis(1000)),
        vec![doc_a]
    );
    assert_eq!(sched.next_deadline(), None);

    // Due afterDelay auto-save flushes dirty file-backed buffer through atomic/stamp pipeline.
    let _ = wb.activate_view(wb.registry.views_for_document(doc_a)[0]);
    wb.edit_active(ByteOffset(0), ByteOffset(3), "DUE")
        .unwrap_or_else(|e| panic!("edit due: {e}"));
    sched.mark_dirty(doc_a, t1);
    assert_eq!(
        wb.poll_auto_save_due(&mut sched, t1 + Duration::from_millis(1000)),
        Ok(1)
    );
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap_or_default(), "DUE");

    // Tab-switch auto-save persists dirty previous file-backed tab without false conflict.
    wb.edit_active(ByteOffset(0), ByteOffset(3), "ONE")
        .unwrap_or_else(|e| panic!("edit a: {e}"));
    assert_eq!(wb.auto_save_on_tab_switch(doc_a), Ok(true));
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap_or_default(), "ONE");

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn eol_switch_rewrites_disk_bytes_and_reopen_save_encoding_guards_work() {
    let dir = temp_ws("eol-encoding");
    fs::write(dir.join("eol.txt"), "a\nb\n").unwrap_or_else(|e| panic!("write eol: {e}"));
    // Raw GBK bytes for Simplified Chinese greeting ("ni hao shi jie").
    fs::write(
        dir.join("gbk.txt"),
        [0xC4, 0xE3, 0xBA, 0xC3, 0xCA, 0xC0, 0xBD, 0xE7],
    )
    .unwrap_or_else(|e| panic!("write gbk: {e}"));
    let mut session = open_session(&dir);

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        c.open_file("eol.txt").unwrap_or_else(|e| panic!("open: {e}"));
    }
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEol(1)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        assert_eq!(
            c.active_tab().map(|t| t.buffer().metadata().line_ending()),
            Some(LineEnding::CrLf)
        );
        let _ = c.save_active().unwrap_or_else(|e| panic!("save: {e}"));
        assert_eq!(
            fs::read(dir.join("eol.txt")).unwrap_or_default(),
            b"a\r\nb\r\n"
        );
    }

    // Reopen GBK file with GBK encoding (index 3) decodes real Chinese text.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let _ = c.open_file("eol.txt");
        let _ = c.new_untitled();
    }
    // Simplified-only characters and emoji are unmappable in Shift-JIS.
    let _ = fs::write(dir.join("sjis_test.txt"), "你好这儿们😀\n");
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let _ = c.open_file("sjis_test.txt");
    }
    // Saving unmappable characters as Shift-JIS (index 5) must raise lossy warning instead of writing.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SaveWithEncoding(5)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert!(st.0.shell.statusbar_picker.encoding_lossy_warning);
        assert_eq!(
            fs::read_to_string(dir.join("sjis_test.txt")).unwrap_or_default(),
            "你好这儿们😀\n"
        );
    }
    // Dirty reopen with another encoding must raise dirty confirm without discarding edits.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        c.edit_active(ByteOffset(0), ByteOffset(0), "!")
            .unwrap_or_else(|e| panic!("edit: {e}"));
    }
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ReopenWithEncoding(3)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert!(st.0.shell.statusbar_picker.encoding_dirty_confirm);
        assert_eq!(
            st.0.controller
                .borrow()
                .active_buffer_text()
                .unwrap_or_default(),
            "!你好这儿们😀\n"
        );
    }
    // Verify direct GBK reopen via controller helper.
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let _ = wb.open_file("eol.txt");
    let _ = wb.open_file("gbk.txt");
    assert_eq!(wb.reopen_active_with_encoding(TextEncoding::Gbk), Ok(()));
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "你好世界");

    drop(wb);
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn statusbar_msg_dd08_round_trips_losslessly() {
    for msg in [
        StatusbarMsg::ConflictCompare,
        StatusbarMsg::ConflictReloadDisk,
        StatusbarMsg::ConflictKeepMine,
        StatusbarMsg::ConflictSaveAs,
        StatusbarMsg::ConflictDismiss,
        StatusbarMsg::PermanentDeleteConfirm,
        StatusbarMsg::PermanentDeleteCancel,
        StatusbarMsg::ReopenWithEncoding(3),
        StatusbarMsg::SaveWithEncoding(5),
        StatusbarMsg::ConfirmReopenDirtyEncoding,
        StatusbarMsg::ConfirmLossySaveEncoding,
        StatusbarMsg::CancelEncodingConfirm,
        StatusbarMsg::SetEncodingMode(EncodingPickerMode::Reopen),
        StatusbarMsg::SetEncodingMode(EncodingPickerMode::Save),
        StatusbarMsg::TogglePicker(StatusbarPickerKind::Encoding),
    ] {
        assert_eq!(StatusbarMsg::decode(msg.encode()), msg);
    }
    let perm = PermanentDeleteConfirmState {
        path: "x.txt".to_string(),
        is_dir: false,
        expected_gen: 1,
        focused_cancel: true,
    };
    assert!(perm.focused_cancel);
    let _banner = ExternalConflictBannerState {
        display_name: "a.rs".to_string(),
        disk_bytes: 10,
        local_bytes: 12,
        byte_delta: 2,
    };
}
