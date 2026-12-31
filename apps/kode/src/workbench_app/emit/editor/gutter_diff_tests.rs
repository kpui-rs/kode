// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for async Git gutter debouncing, save recomputation, and Wave 37 blame caching.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::WindowId;

use super::*;
use crate::workbench_app::controller::KodeWorkbench;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_repo(base: &str) -> (PathBuf, WorkbenchState) {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("kode-w23-gutter-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    std::fs::write(root.join("perf_500.rs"), base).unwrap_or_else(|e| panic!("write: {e}"));
    std::fs::write(root.join("other.rs"), "pub fn other() {}\n")
        .unwrap_or_else(|e| panic!("write other: {e}"));
    git(&["add", "perf_500.rs", "other.rs"]);
    git(&["commit", "--quiet", "-m", "init"]);
    let mut c = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    c.open_file("perf_500.rs").unwrap_or_else(|e| panic!("open: {e}"));
    (
        root,
        WorkbenchState::new(Rc::new(RefCell::new(c)), WindowId::INVALID),
    )
}

#[test]
fn unsaved_keystroke_burst_debounces_until_120ms_and_save_recomputes_immediately() {
    let base: String = (0..500).map(|i| format!("let line_{i} = {i};\n")).collect();
    let (root, mut state) = temp_repo(&base);
    enqueue_head_blob_for_test(&state, "perf_500.rs", &base);
    assert!(poll_gutter_async(&mut state));
    assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(0));
    let t0 = Instant::now();
    for ch in ["a", "b"] {
        {
            let mut c = state.controller.borrow_mut();
            c.select_byte_range(0, 0);
            let _ = c.replace_selection_or_insert(ch);
        }
        assert!(!refresh_active_gutter_debounced_at(
            &mut state,
            None,
            t0 + Duration::from_millis(20)
        ));
        assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(0));
    }
    let burst = t0 + Duration::from_millis(20);
    assert!(!refresh_active_gutter_debounced_at(
        &mut state,
        None,
        burst + Duration::from_millis(119)
    ));
    assert!(refresh_active_gutter_debounced_at(
        &mut state,
        None,
        burst + GUTTER_DEBOUNCE
    ));
    assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(1));
    {
        let mut c = state.controller.borrow_mut();
        c.select_byte_range(0, 0);
        let _ = c.replace_selection_or_insert("// save\n");
    }
    assert!(!refresh_active_gutter_debounced_at(
        &mut state,
        None,
        burst + Duration::from_millis(200)
    ));
    {
        let mut c = state.controller.borrow_mut();
        c.save_active().unwrap_or_else(|e| panic!("save: {e}"));
    }
    assert!(refresh_active_gutter_debounced_at(
        &mut state,
        None,
        burst + Duration::from_millis(201)
    ));
    assert!(state.shell.w6.git_gutter.as_ref().is_some_and(|s| !s.hunks().is_empty()));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn debounce_timer_notifies_async_wake_once_after_window() {
    let base = "fn main() {\n    let x = 1;\n}\n";
    let (root, mut state) = temp_repo(base);
    enqueue_head_blob_for_test(&state, "perf_500.rs", base);
    let _ = poll_gutter_async(&mut state);
    let wake = AsyncWakeHandle::default();
    {
        let mut c = state.controller.borrow_mut();
        c.select_byte_range(0, 0);
        let _ = c.replace_selection_or_insert("// x\n");
    }
    assert!(!refresh_active_gutter_debounced(&mut state, Some(wake.clone())));
    assert!(!wake.take());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !wake.take() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(refresh_active_gutter_debounced(&mut state, Some(wake)));
    assert_eq!(state.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(1));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn w37_blame_caches_per_path_and_rev_clears_on_off_and_blocks_cross_file_leak() {
    let base = "fn main() {}\n";
    let (root, mut state) = temp_repo(base);
    let porcelain = concat!(
        "1234567890abcdef1234567890abcdef12345678 1 1 1\n",
        "author Alice\n",
        "author-time 1000\n",
        "summary feat: init\n",
        "filename perf_500.rs\n",
        "\tfn main() {}\n",
    );
    let lines: Vec<(u64, BlameLineInfo, i64)> = parse_blame_porcelain(porcelain)
        .into_iter()
        .enumerate()
        .map(|(i, info)| ((i + 1) as u64, info, 1_000 + 2 * 86_400))
        .collect();
    let rev = active_repo_rel_path_and_rev(&state)
        .map(|(_, _, r)| r)
        .unwrap_or_else(|| panic!("expected active doc rev"));
    state.shell.w6.git_gutter_sync.blame.store("perf_500.rs", rev, lines.clone());
    assert_eq!(
        state.shell.w6.git_gutter_sync.blame.cached_key(),
        Some(("perf_500.rs".to_owned(), rev))
    );
    assert!(state.shell.w6.git_gutter_sync.blame_matches_active("perf_500.rs"));
    assert!(!state.shell.w6.git_gutter_sync.blame_matches_active("other.rs"));

    // Enabling blame restores directly from cache without spawning a subprocess.
    set_blame_visible(&mut state, true);
    assert!(state.shell.w6.blame_visible);
    assert_eq!(state.shell.w6.blame_lines.len(), 1);
    assert!(state.shell.w6.git_gutter_sync.blame_matches_active("perf_500.rs"));

    // Disabling blame clears visible annotation immediately while keeping cache warm.
    set_blame_visible(&mut state, false);
    assert!(!state.shell.w6.blame_visible);
    assert!(state.shell.w6.blame_lines.is_empty());
    assert!(!state.shell.w6.git_gutter_sync.blame_matches_active("perf_500.rs"));
    assert_eq!(
        state.shell.w6.git_gutter_sync.blame.cached_key(),
        Some(("perf_500.rs".to_owned(), rev))
    );

    // Re-enabling restores from cache instantaneously.
    set_blame_visible(&mut state, true);
    assert_eq!(state.shell.w6.blame_lines, lines);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stale_head_blob_from_other_tab_or_gen_cannot_overwrite_active_base_blob() {
    let base_a = "fn a() {}\n";
    let base_b = "pub fn other() {}\n";
    let (root, mut state) = temp_repo(base_a);
    {
        let mut c = state.controller.borrow_mut();
        c.open_file("other.rs").unwrap_or_else(|e| panic!("open other: {e}"));
    }
    // Load valid HEAD blob for active tab B (`other.rs`).
    enqueue_head_blob_for_test(&state, "other.rs", base_b);
    assert!(poll_gutter_async(&mut state));
    assert_eq!(
        cached_base_blob_entry(&state),
        Some(("other.rs".to_owned(), Some(base_b.to_owned())))
    );
    // Inject stale HEAD blob from tab A (older gen 0) and wrong-path blob (newer gen).
    enqueue_stale_head_blob_for_test(&state, "perf_500.rs", 0, base_a);
    enqueue_stale_head_blob_for_test(&state, "other.rs", 0, "STALE_WRONG_GEN\n");
    assert!(!poll_gutter_async(&mut state));
    assert_eq!(
        cached_base_blob_entry(&state),
        Some(("other.rs".to_owned(), Some(base_b.to_owned())))
    );
    let _ = std::fs::remove_dir_all(&root);
}
