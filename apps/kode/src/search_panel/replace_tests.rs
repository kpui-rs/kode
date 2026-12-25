// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for snapshot revalidation, atomic disk replacement, dirty buffers, and partial failures.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-search-replace-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp dir failed: {e}"));
        let canonical = fs::canonicalize(&dir).unwrap_or_else(|e| panic!("canonicalize: {e}"));
        Self { root: canonical }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        fs::write(&full, content.as_bytes()).unwrap_or_else(|e| panic!("write failed: {e}"));
        fs::canonicalize(&full).unwrap_or_else(|e| panic!("canonicalize file: {e}"))
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct StubHost {
    root: PathBuf,
    workspace_gen: u64,
    open_buffers: BTreeMap<PathBuf, (OpenBufferState, String)>,
    dirty_calls: Vec<(PathBuf, u64, usize)>,
    reloaded: Vec<PathBuf>,
    force_dirty_error: Option<DirtyApplyError>,
}

impl StubHost {
    fn new(root: PathBuf, workspace_gen: u64) -> Self {
        Self {
            root,
            workspace_gen,
            open_buffers: BTreeMap::new(),
            dirty_calls: Vec::new(),
            reloaded: Vec::new(),
            force_dirty_error: None,
        }
    }
}

impl GlobalReplaceHost for StubHost {
    fn workspace_root(&self) -> &Path {
        &self.root
    }

    fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    fn open_buffer_state(&self, canonical_path: &Path) -> Option<OpenBufferState> {
        self.open_buffers.get(canonical_path).map(|(s, _)| *s)
    }

    fn apply_dirty_buffer(
        &mut self,
        canonical_path: &Path,
        expected_revision: u64,
        edits: &[ReplaceMatchSpan],
        replacement: &str,
    ) -> Result<usize, DirtyApplyError> {
        if let Some(err) = self.force_dirty_error.clone() {
            return Err(err);
        }
        let Some((state, content)) = self.open_buffers.get_mut(canonical_path) else {
            return Err(DirtyApplyError::Stale(
                ReplaceSkipReason::DirtyBufferUnavailable,
            ));
        };
        if state.revision != expected_revision {
            return Err(DirtyApplyError::Stale(ReplaceSkipReason::StaleRevision));
        }
        let (updated, applied) =
            replace_spans_in_text(content, edits, replacement).map_err(DirtyApplyError::Stale)?;
        *content = updated;
        state.revision = state.revision.saturating_add(1);
        state.content_hash = fnv1a_64(content.as_bytes());
        self.dirty_calls
            .push((canonical_path.to_path_buf(), expected_revision, applied));
        Ok(applied)
    }

    fn mark_clean_buffer_for_reload(&mut self, canonical_path: &Path) {
        self.reloaded.push(canonical_path.to_path_buf());
    }
}

fn find_literal_spans(text: &str, needle: &str) -> Vec<ReplaceMatchSpan> {
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    while let Some(rel) = text[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + needle.len();
        out.push(ReplaceMatchSpan {
            start_byte: start,
            end_byte: end,
            expected_text: needle.to_owned(),
        });
        cursor = end;
    }
    out
}

#[test]
fn clean_atomic_disk_replace_updates_file_and_leaves_no_temp_files() {
    let ws = TempWorkspace::new("atomic");
    let text = "fn foo() { let x = foo(); }\n";
    let path = ws.write("src/lib.rs", text);
    let snap = capture_file_snapshot(
        &ws.root,
        7,
        "src/lib.rs",
        find_literal_spans(text, "foo"),
        None,
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    let mut host = StubHost::new(ws.root.clone(), 7);
    let report = execute_global_replace(&[snap], "bar_baz", &mut host);

    assert!(report.is_clean_success());
    assert_eq!(report.replaced_files, 1);
    assert_eq!(report.replaced_matches, 2);
    assert!(report.reload_required_paths.is_empty());
    let updated = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read updated: {e}"));
    assert_eq!(updated, "fn bar_baz() { let x = bar_baz(); }\n");

    let leftovers: Vec<_> = fs::read_dir(ws.root.join("src"))
        .unwrap_or_else(|e| panic!("read_dir: {e}"))
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp file leaked after rename");
}

#[test]
fn open_clean_file_marks_buffer_for_reload_after_atomic_write() {
    let ws = TempWorkspace::new("open-clean");
    let text = "let alpha = alpha;\n";
    let path = ws.write("a.rs", text);
    let open_state = OpenBufferState {
        dirty: false,
        revision: 3,
        content_hash: fnv1a_64(text.as_bytes()),
    };
    let snap = capture_file_snapshot(
        &ws.root,
        1,
        "a.rs",
        find_literal_spans(text, "alpha"),
        Some(open_state),
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    let mut host = StubHost::new(ws.root.clone(), 1);
    host.open_buffers
        .insert(path.clone(), (open_state, text.to_owned()));

    let report = execute_global_replace(&[snap], "omega", &mut host);
    assert!(report.is_clean_success());
    assert_eq!(report.reload_required_paths, vec!["a.rs".to_owned()]);
    assert_eq!(host.reloaded, vec![path.clone()]);
    assert!(host.dirty_calls.is_empty());
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e}")),
        "let omega = omega;\n"
    );
}

#[test]
fn stale_content_hash_same_length_modification_is_rejected() {
    let ws = TempWorkspace::new("stale-hash");
    let initial = "let name = \"abc\";\n";
    let path = ws.write("main.rs", initial);
    let snap = capture_file_snapshot(
        &ws.root,
        2,
        "main.rs",
        find_literal_spans(initial, "abc"),
        None,
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    // Same byte length, different bytes.
    fs::write(&path, b"let name = \"xyz\";\n").unwrap_or_else(|e| panic!("rewrite: {e}"));

    let mut host = StubHost::new(ws.root.clone(), 2);
    let report = execute_global_replace(&[snap], "NEW", &mut host);

    assert_eq!(report.replaced_files, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(
        report.skipped[0].reason,
        Some(ReplaceSkipReason::StaleContent)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e}")),
        "let name = \"xyz\";\n"
    );
}

#[test]
fn stale_workspace_generation_is_rejected() {
    let ws = TempWorkspace::new("stale-gen");
    let text = "hello world\n";
    let path = ws.write("note.txt", text);
    let snap = capture_file_snapshot(
        &ws.root,
        5,
        "note.txt",
        find_literal_spans(text, "hello"),
        None,
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    let mut host = StubHost::new(ws.root.clone(), 6);
    let report = execute_global_replace(&[snap], "hi", &mut host);

    assert_eq!(report.replaced_files, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(
        report.skipped[0].reason,
        Some(ReplaceSkipReason::WorkspaceChanged)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e}")),
        text
    );
}

#[test]
fn dirty_buffer_uses_callback_and_leaves_disk_untouched() {
    let ws = TempWorkspace::new("dirty-cb");
    let disk_text = "disk version old_sym\n";
    let dirty_text = "unsaved edit old_sym and old_sym\n";
    let path = ws.write("dirty.rs", disk_text);
    let dirty_state = OpenBufferState {
        dirty: true,
        revision: 11,
        content_hash: fnv1a_64(dirty_text.as_bytes()),
    };
    let snap = capture_file_snapshot(
        &ws.root,
        1,
        "dirty.rs",
        find_literal_spans(dirty_text, "old_sym"),
        Some(dirty_state),
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    let mut host = StubHost::new(ws.root.clone(), 1);
    host.open_buffers
        .insert(path.clone(), (dirty_state, dirty_text.to_owned()));

    let report = execute_global_replace(&[snap], "new_sym", &mut host);
    assert!(report.is_clean_success());
    assert_eq!(report.replaced_files, 1);
    assert_eq!(report.replaced_matches, 2);
    assert_eq!(host.dirty_calls, vec![(path.clone(), 11, 2)]);
    assert_eq!(
        host.open_buffers.get(&path).map(|(_, s)| s.as_str()),
        Some("unsaved edit new_sym and new_sym\n")
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read disk: {e}")),
        disk_text
    );
}

#[test]
fn closed_to_open_dirty_transition_skips_file_instead_of_clobbering() {
    let ws = TempWorkspace::new("closed-to-dirty");
    let text = "target_sym here\n";
    let path = ws.write("race.rs", text);
    let snap = capture_file_snapshot(
        &ws.root,
        1,
        "race.rs",
        find_literal_spans(text, "target_sym"),
        None,
    )
    .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));

    let mut host = StubHost::new(ws.root.clone(), 1);
    host.open_buffers.insert(
        path,
        (
            OpenBufferState {
                dirty: true,
                revision: 2,
                content_hash: fnv1a_64(b"modified unsaved"),
            },
            "modified unsaved".to_owned(),
        ),
    );

    let report = execute_global_replace(&[snap], "replaced", &mut host);
    assert_eq!(report.replaced_files, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(
        report.skipped[0].reason,
        Some(ReplaceSkipReason::StaleRevision)
    );
    assert!(host.dirty_calls.is_empty());
}

#[test]
fn partial_failure_report_tracks_replaced_skipped_and_failed_honestly() {
    let ws = TempWorkspace::new("partial");
    let ok_text = "token_a\n";
    let stale_text = "token_a\n";
    let fail_text = "token_a\n";
    let _ok_path = ws.write("ok.rs", ok_text);
    let stale_path = ws.write("stale.rs", stale_text);
    let fail_path = ws.write("fail.rs", fail_text);

    let snap_ok = capture_file_snapshot(
        &ws.root,
        1,
        "ok.rs",
        find_literal_spans(ok_text, "token_a"),
        None,
    )
    .unwrap_or_else(|e| panic!("snap ok: {e:?}"));
    let snap_stale = capture_file_snapshot(
        &ws.root,
        1,
        "stale.rs",
        find_literal_spans(stale_text, "token_a"),
        None,
    )
    .unwrap_or_else(|e| panic!("snap stale: {e:?}"));
    let dirty_fail_state = OpenBufferState {
        dirty: true,
        revision: 4,
        content_hash: fnv1a_64(fail_text.as_bytes()),
    };
    let snap_fail = capture_file_snapshot(
        &ws.root,
        1,
        "fail.rs",
        find_literal_spans(fail_text, "token_a"),
        Some(dirty_fail_state),
    )
    .unwrap_or_else(|e| panic!("snap fail: {e:?}"));

    fs::write(&stale_path, b"token_b\n").unwrap_or_else(|e| panic!("mutate stale: {e}"));

    let mut host = StubHost::new(ws.root.clone(), 1);
    host.open_buffers
        .insert(fail_path, (dirty_fail_state, fail_text.to_owned()));
    host.force_dirty_error = Some(DirtyApplyError::Failed("undo limit reached".to_owned()));

    let report = execute_global_replace(&[snap_ok, snap_stale, snap_fail], "token_z", &mut host);
    assert!(!report.is_clean_success());
    assert_eq!(report.replaced_files, 1);
    assert_eq!(report.replaced_matches, 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].relative_path, "stale.rs");
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].relative_path, "fail.rs");
    assert!(report.failed[0].message.contains("undo limit reached"));
    assert_eq!(
        report.summary_label(),
        kode_core::i18n::t_args(
            "search-summary-issues",
            &[
                ("files", kode_core::i18n::ArgValue::Int(1)),
                ("hits", kode_core::i18n::ArgValue::Int(1)),
                ("skipped", kode_core::i18n::ArgValue::Int(1)),
                ("failed", kode_core::i18n::ArgValue::Int(1)),
            ],
        )
    );
}

#[test]
fn cjk_multibyte_utf8_spans_and_path_traversal_are_handled_safely() {
    let ws = TempWorkspace::new("cjk-path");
    let text = "let msg = \"你好世界，代码世界\";\n";
    let path = ws.write("unicode.rs", text);
    let spans = find_literal_spans(text, "世界");
    assert_eq!(spans.len(), 2);

    let snap = capture_file_snapshot(&ws.root, 1, "unicode.rs", spans, None)
        .unwrap_or_else(|e| panic!("snapshot: {e:?}"));
    let mut host = StubHost::new(ws.root.clone(), 1);
    let report = execute_global_replace(&[snap], "宇宙", &mut host);
    assert!(report.is_clean_success());
    assert_eq!(report.replaced_matches, 2);
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e}")),
        "let msg = \"你好宇宙，代码宇宙\";\n"
    );

    let escape = resolve_workspace_file(&ws.root, "../outside.rs");
    assert_eq!(escape, Err(ReplaceSkipReason::PathOutsideWorkspace));
}
