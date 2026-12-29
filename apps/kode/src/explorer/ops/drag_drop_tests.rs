// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for Explorer drag threshold, `Ctrl+Drag` copy, 600ms dwell, and edge scroll.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::workspace::FileOpLifecycle;

use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "kode-feat4-dnd-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::create_dir_all(&root);
        Self(root)
    }

    fn lifecycle(&self) -> FileOpLifecycle {
        FileOpLifecycle::new(self.0.clone())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn drag_drop_moves_file_and_folder_emitting_path_rewrites() {
    let scratch = Scratch::new("move");
    let _ = fs::create_dir_all(scratch.0.join("src/sub"));
    let _ = fs::create_dir_all(scratch.0.join("dst"));
    let _ = fs::write(scratch.0.join("src/a.rs"), "a");
    let _ = fs::write(scratch.0.join("src/sub/b.rs"), "b");

    let ops = scratch.lifecycle();
    let mut drag = ExplorerDragState::new();
    assert!(
        drag.begin_drag(vec!["src/a.rs".to_owned(), "src/sub".to_owned()], 7)
            .is_ok()
    );
    drag.update_hover(Some("dst".to_owned()));
    assert_eq!(drag.hover_dir(), Some("dst"));
    let outcome = drag
        .commit_drop(&ops, "dst", 7)
        .unwrap_or_else(|e| panic!("drop failed: {e:?}"));
    assert!(!drag.is_active());
    assert_eq!(
        outcome.rewrites,
        vec![
            PathRewrite {
                old_path: "src/a.rs".to_owned(),
                new_path: "dst/a.rs".to_owned(),
            },
            PathRewrite {
                old_path: "src/sub".to_owned(),
                new_path: "dst/sub".to_owned(),
            },
        ]
    );
    assert!(scratch.0.join("dst/a.rs").exists());
    assert!(scratch.0.join("dst/sub/b.rs").exists());
    assert!(!scratch.0.join("src/a.rs").exists());
}

#[test]
fn cycle_guard_and_same_parent_noop_reject_without_touching_disk() {
    let scratch = Scratch::new("cycle");
    let _ = fs::create_dir_all(scratch.0.join("pkg/nested"));
    let _ = fs::write(scratch.0.join("pkg/lib.rs"), "lib");
    let ops = scratch.lifecycle();

    let mut drag = ExplorerDragState::new();
    assert!(drag.begin_drag(vec!["pkg".to_owned()], 1).is_ok());
    assert!(matches!(
        drag.validate_drop_target(&ops, "pkg", 1),
        DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant { .. })
    ));
    assert!(matches!(
        drag.validate_drop_target(&ops, "pkg\\nested", 1),
        DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant { .. })
    ));
    assert!(matches!(
        drag.validate_drop_target(&ops, "", 1),
        DropValidation::Reject(DropRejectReason::SameParentNoOp { .. })
    ));
    assert!(scratch.0.join("pkg/lib.rs").exists());
}

#[test]
fn collision_preflight_rejects_whole_batch_and_stale_gen_cancels() {
    let scratch = Scratch::new("collision");
    let _ = fs::create_dir_all(scratch.0.join("src"));
    let _ = fs::create_dir_all(scratch.0.join("dst"));
    let _ = fs::write(scratch.0.join("src/first.rs"), "1");
    let _ = fs::write(scratch.0.join("src/second.rs"), "2");
    let _ = fs::write(scratch.0.join("dst/second.rs"), "existing");
    let ops = scratch.lifecycle();

    let mut drag = ExplorerDragState::new();
    assert!(
        drag.begin_drag(vec!["src/first.rs".to_owned(), "src/second.rs".to_owned()], 3)
            .is_ok()
    );
    assert!(matches!(
        drag.validate_drop_target(&ops, "dst", 3),
        DropValidation::Reject(DropRejectReason::Collision { .. })
    ));
    assert!(scratch.0.join("src/first.rs").exists());
    assert!(!scratch.0.join("dst/first.rs").exists());

    assert!(matches!(
        drag.commit_drop(&ops, "dst", 4),
        Err(DropRejectReason::StaleWorkspaceGeneration {
            expected: 3,
            actual: 4
        })
    ));
    assert!(!drag.is_active());
    assert!(scratch.0.join("src/first.rs").exists());
}

#[test]
fn four_px_threshold_prevents_sloppy_click_moves_and_ctrl_drag_copies_with_auto_suffix() {
    let scratch = Scratch::new("threshold-copy");
    let _ = fs::create_dir_all(scratch.0.join("src"));
    let _ = fs::create_dir_all(scratch.0.join("dst"));
    let _ = fs::write(scratch.0.join("src/item.rs"), "orig");
    let _ = fs::write(scratch.0.join("dst/item.rs"), "existing");
    let ops = scratch.lifecycle();

    let mut drag = ExplorerDragState::new();
    drag.begin_drag_pending(
        vec!["src/item.rs".to_owned(), "src".to_owned()],
        (10.0, 10.0),
        true,
        1,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    // selection_roots() stripped descendant `src/item.rs` when `src` was included.
    assert_eq!(drag.sources(), &["src".to_owned()]);
    assert!(!drag.is_armed());
    assert!(!drag.update_pointer(12.5, 11.0, true));
    assert!(!drag.is_armed());
    assert!(drag.update_pointer(14.0, 10.0, true));
    assert!(drag.is_armed());
    assert!(drag.is_copy_mode());

    // Copy into same parent auto-suffixes without deleting original.
    let mut file_drag = ExplorerDragState::new();
    file_drag
        .begin_drag_pending(vec!["src/item.rs".to_owned()], (0.0, 0.0), true, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(file_drag.update_pointer(5.0, 0.0, true));
    let out = file_drag
        .commit_drop(&ops, "dst", 1)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(out.rewrites.is_empty());
    assert_eq!(out.copied, vec!["dst/item copy.rs".to_owned()]);
    assert!(scratch.0.join("src/item.rs").exists());
    assert!(scratch.0.join("dst/item.rs").exists());
    assert!(scratch.0.join("dst/item copy.rs").exists());
}

#[test]
fn collapsed_folder_dwell_expands_after_600ms_and_edge_scroll_triggers() {
    let mut drag = ExplorerDragState::new();
    drag.begin_drag(vec!["a.rs".to_owned()], 1)
        .unwrap_or_else(|e| panic!("{e}"));
    let t0 = Instant::now();
    drag.update_hover_timed(Some("collapsed".to_owned()), true, t0);
    let early = drag.poll_drag_tick(t0 + Duration::from_millis(200), 100.0, 0.0, 200.0);
    assert_eq!(early.auto_expand_dir, None);
    assert_eq!(early.scroll_delta_rows, 0);
    assert!(early.next_wake.is_some());

    let due = drag.poll_drag_tick(t0 + EXPLORER_DRAG_EXPAND_DELAY, 4.0, 0.0, 200.0);
    assert_eq!(due.auto_expand_dir.as_deref(), Some("collapsed"));
    assert!(due.scroll_delta_rows < 0);

    let bottom = drag.poll_drag_tick(t0 + Duration::from_millis(700), 196.0, 0.0, 200.0);
    assert!(bottom.scroll_delta_rows > 0);
}
