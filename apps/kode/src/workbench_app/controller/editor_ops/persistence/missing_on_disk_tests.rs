// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Wave 19 regression tests for graceful `MissingOnDisk` state, recovery banner actions,
//! inactive open-tab watcher reloads, and `ImpactSnapshot` invalidation.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::ByteOffset;
use kode_buffer::save_reload::ExternalReloadKind;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::editor::missing_banner::MISSING_BANNER_NODE_KEY;
use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;

static NEXT_W19_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_ws(tag: &str) -> PathBuf {
    let seq = NEXT_W19_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w19-missing-{tag}-{}-{}",
        std::process::id(),
        seq
    ));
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

/// (a) External deletion marks both active and inactive open tabs missing without raw errors.
#[test]
fn external_delete_marks_active_and_inactive_tabs_missing_without_raw_error() {
    let dir = temp_ws("both-deleted");
    fs::write(dir.join("active.rs"), "fn active() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    fs::write(dir.join("bg.rs"), "fn background() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc_bg = wb
        .open_file("bg.rs")
        .unwrap_or_else(|e| panic!("open bg: {e}"))
        .document_id();
    let doc_active = wb
        .open_file("active.rs")
        .unwrap_or_else(|e| panic!("open active: {e}"))
        .document_id();

    fs::remove_file(dir.join("active.rs")).unwrap_or_else(|e| panic!("rm active: {e}"));
    fs::remove_file(dir.join("bg.rs")).unwrap_or_else(|e| panic!("rm bg: {e}"));

    assert!(wb.poll_all_open_external_reloads());
    assert!(wb.is_document_missing_on_disk(doc_active));
    assert!(wb.is_document_missing_on_disk(doc_bg));
    assert!(wb.is_active_missing_on_disk());
    assert!(
        wb.oldest_service_error().is_none(),
        "external delete must never push a raw error string"
    );
    // In-memory buffers remain completely intact.
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "fn active() {}\n");
    let bg_text = wb
        .registry
        .document(doc_bg)
        .and_then(|d| d.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(bg_text, "fn background() {}\n");

    // Repeated polls are idempotent and do not churn redraws.
    assert!(!wb.poll_all_open_external_reloads());

    // Direct apply path also transitions cleanly instead of returning Err.
    assert_eq!(
        wb.apply_active_external_reload(&ExternalReloadKind::MissingOnDisk),
        Ok(false)
    );

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

/// (b) `Save to Restore` recreates deleted parent directories and clears `missing_on_disk`.
#[test]
fn save_to_restore_recreates_file_and_parent_dirs_and_clears_missing_flag() {
    let dir = temp_ws("restore");
    let nested = dir.join("nested/sub");
    fs::create_dir_all(&nested).unwrap_or_else(|e| panic!("mkdir nested: {e}"));
    let file = nested.join("keep.rs");
    fs::write(&file, "pub fn keep() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc = wb
        .open_file("nested/sub/keep.rs")
        .unwrap_or_else(|e| panic!("open: {e}"))
        .document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(0), "// preserved\n")
        .unwrap_or_else(|e| panic!("edit: {e}"));

    fs::remove_dir_all(dir.join("nested")).unwrap_or_else(|e| panic!("rm nested: {e}"));
    assert!(wb.poll_all_open_external_reloads());
    assert!(wb.is_document_missing_on_disk(doc));

    // Auto-save must not silently recreate a deleted file before user confirmation.
    assert_eq!(wb.auto_save_dirty_file_backed(), Ok(0));
    assert!(!file.exists());

    // Explicit `SaveActive` (used by `Save to Restore` and `Ctrl+S`) restores file and clears flag.
    let _ = wb.save_active().unwrap_or_else(|e| panic!("restore save: {e}"));
    assert!(!wb.is_document_missing_on_disk(doc));
    assert!(file.exists());
    assert_eq!(
        fs::read_to_string(&file).unwrap_or_default(),
        "// preserved\npub fn keep() {}\n"
    );

    // Following watcher poll stays clean and quiet.
    assert!(!wb.poll_all_open_external_reloads());
    assert!(!wb.is_document_missing_on_disk(doc));

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

/// (c) `Close Tab` cleanly closes a deleted clean tab and removes its `missing_on_disk` entry.
#[test]
fn close_tab_closes_deleted_clean_tab_cleanly() {
    let dir = temp_ws("close-tab");
    fs::write(dir.join("gone.rs"), "fn gone() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = open_session(&dir);

    let (view_id, doc_id) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let opened = c
            .open_file("gone.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        fs::remove_file(dir.join("gone.rs")).unwrap_or_else(|e| panic!("rm: {e}"));
        assert!(c.poll_all_open_external_reloads());
        assert!(c.is_document_missing_on_disk(opened.document_id()));
        (opened.view_id(), opened.document_id())
    };

    let _ = session.dispatch_message(WorkbenchMsg::CloseTab(view_id));

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let c = st.0.controller.borrow();
        assert!(c.registry.view(view_id).is_none());
        assert!(!c.is_document_missing_on_disk(doc_id));
        assert!(c.missing_on_disk_view_ids().is_empty());
    }

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

/// (d) Clean inactive open tabs reload silently on external modification (`AppendedTail` & `FullReload`).
#[test]
fn clean_inactive_tab_silently_reloads_on_external_modification() {
    let dir = temp_ws("inactive-reload");
    let bg_path = dir.join("bg.txt");
    fs::write(&bg_path, "line1\n").unwrap_or_else(|e| panic!("write bg: {e}"));
    fs::write(dir.join("front.txt"), "front\n").unwrap_or_else(|e| panic!("write front: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc_bg = wb
        .open_file("bg.txt")
        .unwrap_or_else(|e| panic!("open bg: {e}"))
        .document_id();
    let _doc_front = wb
        .open_file("front.txt")
        .unwrap_or_else(|e| panic!("open front: {e}"))
        .document_id();

    // Appended tail fast path on inactive clean tab.
    fs::write(&bg_path, "line1\nline2\n").unwrap_or_else(|e| panic!("append bg: {e}"));
    assert!(wb.poll_all_open_external_reloads());
    let text_after_append = wb
        .registry
        .document(doc_bg)
        .and_then(|d| d.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(text_after_append, "line1\nline2\n");
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "front\n");

    // Full rewrite on inactive clean tab.
    fs::write(&bg_path, "replaced entirely\n").unwrap_or_else(|e| panic!("rewrite bg: {e}"));
    assert!(wb.poll_all_open_external_reloads());
    let text_after_rewrite = wb
        .registry
        .document(doc_bg)
        .and_then(|d| d.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(text_after_rewrite, "replaced entirely\n");
    assert!(!wb.is_document_missing_on_disk(doc_bg));

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

/// Dirty inactive open tab preserves local edits and records a conflict instead of overwriting.
#[test]
fn dirty_inactive_tab_preserves_edits_and_records_conflict() {
    let dir = temp_ws("inactive-dirty");
    let bg_path = dir.join("bg.txt");
    fs::write(&bg_path, "base\n").unwrap_or_else(|e| panic!("write bg: {e}"));
    fs::write(dir.join("front.txt"), "front\n").unwrap_or_else(|e| panic!("write front: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc_bg = wb
        .open_file("bg.txt")
        .unwrap_or_else(|e| panic!("open bg: {e}"))
        .document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(4), "local")
        .unwrap_or_else(|e| panic!("edit bg: {e}"));
    let _ = wb
        .open_file("front.txt")
        .unwrap_or_else(|e| panic!("open front: {e}"));

    fs::write(&bg_path, "remote\n").unwrap_or_else(|e| panic!("ext bg: {e}"));
    assert!(!wb.poll_all_open_external_reloads());
    let bg_text = wb
        .registry
        .document(doc_bg)
        .and_then(|d| d.buffer().read_text().ok())
        .unwrap_or_default();
    assert_eq!(bg_text, "local\n");
    assert!(wb.external_conflict(doc_bg).is_some());

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

/// (e) `ImpactSnapshot` marks `REGION_EDITOR` dirty whenever `missing_on_disk` toggles on or off.
#[test]
fn impact_snapshot_marks_editor_dirty_when_missing_on_disk_toggles() {
    let dir = temp_ws("impact");
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let doc = wb
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"))
        .document_id();
    let state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);

    let before = ImpactSnapshot::capture(&state);
    assert_eq!(before.missing_on_disk_sig, 0);

    state.controller.borrow_mut().mark_missing_on_disk(doc);
    let marked = ImpactSnapshot::capture(&state);
    assert_ne!(before.missing_on_disk_sig, marked.missing_on_disk_sig);
    assert!(diff_impact_snapshots(&before, &marked).contains(RegionMask::EDITOR));

    state.controller.borrow_mut().clear_missing_on_disk(doc);
    let cleared = ImpactSnapshot::capture(&state);
    assert_eq!(cleared.missing_on_disk_sig, 0);
    assert!(diff_impact_snapshots(&marked, &cleared).contains(RegionMask::EDITOR));

    let _ = fs::remove_dir_all(&dir);
}

/// Recovery banner emits accessible notice and localized `Save to Restore` / `Close Tab` buttons.
#[test]
fn missing_banner_and_tab_indicator_emit_accessible_controls() {
    let dir = temp_ws("emit-banner");
    fs::write(dir.join("sample.rs"), "fn sample() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = open_session(&dir);

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let _ = c
            .open_file("sample.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        fs::remove_file(dir.join("sample.rs")).unwrap_or_else(|e| panic!("rm: {e}"));
        assert!(c.poll_all_open_external_reloads());
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let kernel = session.runtime.kernel();
    let slots = kernel
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing editor scope slots"));
    let banner_key = NodeKey::from_str(MISSING_BANNER_NODE_KEY);
    assert!(
        slots.iter().any(|s| s.key == banner_key),
        "missing-on-disk banner must be emitted inside REGION_EDITOR"
    );
    let buttons: Vec<&str> = slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            let (role, name) = kernel.committed_a11y(session.scopes.editor, idx as u32)?;
            (role == SemanticRole::Button).then_some(name)
        })
        .collect();
    let expected_restore = crate::workbench_app::i18n::tr("editor-missing-on-disk-restore");
    let expected_close = crate::workbench_app::i18n::tr("editor-missing-on-disk-close");
    assert!(
        buttons.contains(&expected_restore.as_str()),
        "expected restore button {expected_restore:?} in {buttons:?}"
    );
    assert!(
        buttons.contains(&expected_close.as_str()),
        "expected close button {expected_close:?} in {buttons:?}"
    );
    let expected_tab = crate::workbench_app::i18n::tr_args(
        "editor-tab-missing-on-disk",
        &[("name", kode_core::i18n::ArgValue::Str("sample.rs"))],
    );
    let tab_missing = slots.iter().enumerate().any(|(idx, _)| {
        kernel
            .committed_a11y(session.scopes.editor, idx as u32)
            .is_some_and(|(role, name)| role == SemanticRole::TabItem && name == expected_tab)
    });
    assert!(
        tab_missing,
        "expected TabItem a11y label {expected_tab:?} for missing tab"
    );

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}
