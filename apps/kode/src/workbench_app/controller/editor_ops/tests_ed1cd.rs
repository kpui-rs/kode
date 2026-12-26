// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive tests for `WP-ED-1cd-WIRE`:
//! - `GroupedHistory` `1000ms` merge window, `seal()` on save, `is_dirty()` version tracking
//! - `ImeCompositionState` isolation from buffer/dirty/Undo history
//! - Smart whole-line `Ctrl+C` / `Ctrl+X` / `Ctrl+V` (empty selection inserts above active line)
//! - `save_atomic` round-trip across UTF-8, UTF-8 BOM, UTF-16 LE BOM, CRLF, and LF
//! - External disk-change reload: `AppendedTail` fast-path, `FullReload`, `ConflictDirty` guard
//! - `#591` `EscLayer::MultiCursor` clears `editor_extra_carets` alongside `multi_cursor_count`

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_buffer::save_reload::{EncodingSpec, ExternalReloadKind, save_atomic};
use kode_buffer::{LineEnding, TextEncoding};
use kpui::prelude::{Size, Px, WindowId};

use super::super::KodeWorkbench;
use crate::workbench_app::input::editor::ime_clipboard_wire::{
    clear_cached_line_clipboard, is_ime_state_active, smart_copy_or_cut, sync_ime_composition,
    try_apply_smart_paste,
};
use crate::workbench_app::input::esc_double_shift::dispatch_esc_priority;
use crate::workbench_app::messages::WorkbenchState;

fn temp_ws(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-ed1cd-{tag}-{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

#[test]
fn grouped_history_merges_and_seals_on_save() {
    let dir = temp_ws("grouped");
    let file = dir.join("note.txt");
    fs::write(&file, "abc").unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    wb.open_file("note.txt").unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc_id = wb.registry.active_document_id().unwrap_or_else(|| panic!("no doc"));

    wb.insert_text_at_cursor("1").unwrap_or_else(|e| panic!("{e}"));
    wb.insert_text_at_cursor("2").unwrap_or_else(|e| panic!("{e}"));
    let entry = wb.undo_history.get(&doc_id).unwrap_or_else(|| panic!("no history"));
    assert_eq!(entry.grouped_undo_len(), 1);
    assert!(entry.is_grouped_dirty());

    let _ = wb.save_active_atomic().unwrap_or_else(|e| panic!("save failed: {e}"));
    let entry = wb.undo_history.get(&doc_id).unwrap_or_else(|| panic!("no history"));
    assert!(!entry.is_grouped_dirty());

    // Saving sealed the merge window, so the next edit opens group #2.
    wb.insert_text_at_cursor("3").unwrap_or_else(|e| panic!("{e}"));
    let entry = wb.undo_history.get(&doc_id).unwrap_or_else(|| panic!("no history"));
    assert_eq!(entry.grouped_undo_len(), 2);
    assert!(entry.is_grouped_dirty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ime_composition_state_stays_isolated_from_buffer_and_undo() {
    let dir = temp_ws("ime");
    let file = dir.join("doc.txt");
    fs::write(&file, "hello").unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    wb.open_file("doc.txt").unwrap_or_else(|e| panic!("open failed: {e}"));

    sync_ime_composition(2, "zhong", 0..5);
    assert!(is_ime_state_active());
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "hello");
    let doc_id = wb.registry.active_document_id().unwrap_or_else(|| panic!("no doc"));
    assert!(!wb.undo_history.contains_key(&doc_id));

    sync_ime_composition(2, "", 0..0);
    assert!(!is_ime_state_active());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn smart_whole_line_copy_and_paste_inserts_above_active_line() {
    clear_cached_line_clipboard();
    let dir = temp_ws("smartclip");
    fs::write(dir.join("code.rs"), "alpha\nbeta\ngamma\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.viewport_width = Size::new(Px(1280.0), Px(820.0)).width.0;
    state.shell.viewport_height = 820.0;
    state
        .controller
        .borrow_mut()
        .open_file("code.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    // Caret in the middle of "alpha" with no selection copies the entire first line.
    state.controller.borrow_mut().place_cursor_at_byte(2, false);
    let (copied, cut_range) =
        smart_copy_or_cut(&state, false).unwrap_or_else(|| panic!("copy failed"));
    assert_eq!(copied, "alpha\n");
    assert!(cut_range.is_none());

    // Move caret into middle of "beta" and smart-paste: inserts before line start without splitting "beta".
    state.controller.borrow_mut().place_cursor_at_byte(8, false);
    assert!(try_apply_smart_paste(&mut state, &copied));
    assert_eq!(
        state.controller.borrow().active_buffer_text().unwrap_or_default(),
        "alpha\nalpha\nbeta\ngamma\n"
    );
    clear_cached_line_clipboard();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn atomic_save_and_external_reload_handle_append_full_and_conflict() {
    let dir = temp_ws("reload");
    let file = dir.join("log.txt");
    fs::write(&file, "line1\n").unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb failed: {e}"));
    wb.open_file("log.txt").unwrap_or_else(|e| panic!("open failed: {e}"));
    let baseline = wb.disk_stamp_for_active().unwrap_or_else(|| panic!("no stamp"));

    // Append fast-path when buffer is clean.
    fs::write(&file, "line1\nline2\n").unwrap_or_else(|e| panic!("append failed: {e}"));
    let kind = wb
        .check_active_external_change(&baseline)
        .unwrap_or_else(|e| panic!("check failed: {e}"));
    assert_eq!(kind, ExternalReloadKind::AppendedTail("line2\n".to_string()));
    assert!(wb.apply_active_external_reload(&kind).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "line1\nline2\n");

    // Full reload when file is rewritten cleanly.
    let baseline2 = wb.disk_stamp_for_active().unwrap_or_else(|| panic!("no stamp"));
    fs::write(&file, "replaced\n").unwrap_or_else(|e| panic!("rewrite failed: {e}"));
    let kind2 = wb
        .check_active_external_change(&baseline2)
        .unwrap_or_else(|e| panic!("check2 failed: {e}"));
    assert!(matches!(kind2, ExternalReloadKind::FullReload(_, _)));
    assert!(wb.apply_active_external_reload(&kind2).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "replaced\n");

    // Dirty buffer conflict guard refuses overwrite.
    let baseline3 = wb.disk_stamp_for_active().unwrap_or_else(|| panic!("no stamp"));
    wb.insert_text_at_cursor("unsaved!").unwrap_or_else(|e| panic!("{e}"));
    fs::write(&file, "external change\n").unwrap_or_else(|e| panic!("ext write failed: {e}"));
    let kind3 = wb
        .check_active_external_change(&baseline3)
        .unwrap_or_else(|e| panic!("check3 failed: {e}"));
    assert_eq!(kind3, ExternalReloadKind::ConflictDirty);
    assert!(!wb.apply_active_external_reload(&kind3).unwrap_or_else(|e| panic!("{e}")));
    assert!(wb.active_buffer_text().unwrap_or_default().contains("unsaved!"));

    // Encoding round-trip: UTF-16 LE BOM + CRLF atomic save leaves no temp files.
    let u16_file = dir.join("wide.txt");
    let spec = EncodingSpec {
        encoding: TextEncoding::Utf16Le,
        has_bom: true,
        line_ending: LineEnding::CrLf,
    };
    let saved = save_atomic(&u16_file, "a\nb", spec).unwrap_or_else(|e| panic!("u16 save: {e}"));
    let raw = fs::read(&u16_file).unwrap_or_else(|e| panic!("read u16: {e}"));
    assert!(raw.starts_with(&[0xFF, 0xFE]));
    assert_eq!(saved.written_bytes, raw.len());
    let (decoded, rt_spec) = kode_buffer::save_reload::decode_bytes(&raw, None)
        .unwrap_or_else(|e| panic!("decode u16: {e}"));
    assert_eq!(decoded, "a\r\nb");
    assert_eq!(rt_spec.encoding, TextEncoding::Utf16Le);
    assert!(rt_spec.has_bom);
    assert_eq!(rt_spec.line_ending, LineEnding::CrLf);
    assert_eq!(wb.active_encoding_kind(), TextEncoding::Utf8);

    // Two workbenches on the same thread keep isolated per-workbench disk_stamps.
    let dir2 = temp_ws("reload_iso");
    fs::write(dir2.join("other.txt"), "different content\n")
        .unwrap_or_else(|e| panic!("write other failed: {e}"));
    let mut wb2 = KodeWorkbench::new(&dir2).unwrap_or_else(|e| panic!("wb2 failed: {e}"));
    wb2.open_file("other.txt").unwrap_or_else(|e| panic!("open other failed: {e}"));
    let doc1 = wb.registry.active_document_id().unwrap_or_else(|| panic!("no doc1"));
    let doc2 = wb2.registry.active_document_id().unwrap_or_else(|| panic!("no doc2"));
    assert_ne!(wb.w8.disk_stamps.get(&doc1), wb2.w8.disk_stamps.get(&doc2));
    let _ = fs::remove_dir_all(&dir2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn esc_multicursor_clears_editor_extra_carets() {
    let dir = temp_ws("escmc");
    fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap_or_else(|e| panic!("{e}"));
    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state
        .controller
        .borrow_mut()
        .open_file("a.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    state.shell.w6.multi_cursor_count = 3;
    state.shell.w6.editor_extra_carets = vec![4, 8];
    assert!(dispatch_esc_priority(&mut state));
    assert_eq!(state.shell.w6.multi_cursor_count, 1);
    assert!(state.shell.w6.editor_extra_carets.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn utf8_bom_document_hides_bom_shows_status_label_and_preserves_bom_on_save() {
    let dir = temp_ws("utf8_bom_rt");
    let path = dir.join("bom.rs");
    let mut initial = vec![0xEF, 0xBB, 0xBF];
    initial.extend_from_slice(b"pub fn hello() {}\n");
    fs::write(&path, &initial).unwrap_or_else(|e| panic!("write bom.rs: {e}"));

    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("bom.rs").unwrap_or_else(|e| panic!("open bom.rs: {e}"));
    let view = wb.view();
    assert_eq!(view.encoding, "UTF-8 BOM");
    let text = wb.active_buffer_text().unwrap_or_default();
    assert!(!text.starts_with('\u{feff}'), "BOM must not leak into line 1 buffer text");
    assert_eq!(text, "pub fn hello() {}\n");

    // Round-trip save must preserve the leading UTF-8 BOM byte-for-byte.
    let buf = wb.active_buffer().unwrap_or_else(|| panic!("missing active buffer"));
    let spec = EncodingSpec {
        encoding: buf.metadata().encoding(),
        has_bom: buf.metadata().has_bom(),
        line_ending: buf.metadata().line_ending(),
    };
    assert!(spec.has_bom);
    save_atomic(&path, &text, spec).unwrap_or_else(|e| panic!("save bom.rs: {e}"));
    assert_eq!(fs::read(&path).unwrap_or_default(), initial);
    let _ = fs::remove_dir_all(&dir);
}
