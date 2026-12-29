// @author kongweiguang

//! Additional Round 4 regression tests for grapheme navigation, layout, tabs, Git, and Explorer.

use std::fs;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;
use kode_core::services::ViewId;
use kode_core::workspace::{FsEntry, IgnoreTraversal, WorkspaceFs, WorkspaceTree};

use super::super::super::TempWorkspace;
use super::super::super::v7::support::{activate_key, key, new_session, subtree, texts};
use crate::explorer::ExplorerController;
use crate::workbench_app::controller::CommittedPaneHeights;
use crate::workbench_app::emit::fit_tab_label_chars;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{DrawerMode, PanelId, PopupKind};

/// P1-05a: vertical navigation over a >256 KiB CJK line keeps `preferred_col` in grapheme units.
#[test]
fn r4_p1_05a_vertical_navigation_uses_grapheme_cols_above_256kb() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let line1 = "中".repeat(90_000);
    let line2 = "a".repeat(100_000);
    let content = format!("{line1}\n{line2}");
    fs::write(workspace.root().join("cjk_wide.txt"), &content).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    controller
        .open_file("cjk_wide.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    controller.move_cursor(1, 0);
    let line2_start = (line1.len() + 1) as u64;
    assert_eq!(
        controller.active_view_state().offset,
        line2_start + 90_000,
        "expected vertical move to land on grapheme column 90,000"
    );
    controller
        .insert_text_at_cursor("X")
        .unwrap_or_else(|e| panic!("{e}"));
    let buf = controller
        .active_buffer()
        .unwrap_or_else(|| panic!("active buffer missing"));
    let slice = buf
        .read_range(
            ByteOffset(line2_start + 89_999),
            ByteOffset(line2_start + 90_002),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&slice, b"aXa");
}

/// P1-05b: combining cluster exceeding 256 bytes moves and deletes atomically.
#[test]
fn r4_p1_05b_grapheme_cluster_over_256_bytes_stays_atomic() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let cluster = format!("e{}", "\u{0301}".repeat(128));
    assert_eq!(cluster.len(), 257);
    let content = format!("{cluster}z");
    fs::write(workspace.root().join("combining.txt"), &content).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    controller
        .open_file("combining.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.move_cursor(0, 1);
    assert_eq!(controller.active_view_state().offset, 257);
    controller.move_cursor(0, -1);
    assert_eq!(controller.active_view_state().offset, 0);
    controller.move_cursor(0, 1);
    assert!(
        controller
            .backspace_at_cursor()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let remaining = controller
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(remaining, "z");
}

/// P1-05b: 261-byte ZWJ cluster with combining marks deletes atomically on `End` + `Backspace`.
#[test]
fn r4_p1_05b_zwj_cluster_261_bytes_deletes_atomically() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let cluster = format!("👩{}\u{200D}💻", "\u{0301}".repeat(125));
    assert_eq!(cluster.len(), 261);
    let prefix = "a".repeat(200);
    let content = format!("{prefix}{cluster}");
    fs::write(workspace.root().join("zwj_261.txt"), &content).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    controller
        .open_file("zwj_261.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    assert_eq!(controller.active_view_state().offset, content.len() as u64);
    assert!(
        controller
            .backspace_at_cursor()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let remaining = controller
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(remaining, prefix);

    // Also verify when the 261-byte ZWJ cluster starts at byte 0 with no preceding anchor.
    fs::write(workspace.root().join("zwj_start.txt"), &cluster).unwrap_or_else(|e| panic!("{e}"));
    controller
        .open_file("zwj_start.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    assert!(
        controller
            .backspace_at_cursor()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let start_remaining = controller
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert!(start_remaining.is_empty());
}

/// P1-07 / P1-12: split drawer budgets preserve usable visible editor rows under 16px/25px typography.
#[test]
fn r4_p1_07_12_split_drawer_preserves_twelve_editor_rows() {
    let heights = CommittedPaneHeights::default();
    assert!(heights.editor_visible_lines(512.0, DrawerMode::Split, false) >= 5);
    assert!(heights.editor_visible_lines(546.0, DrawerMode::Split, true) >= 5);
    assert!(heights.editor_visible_lines(820.0, DrawerMode::Split, false) >= 12);
    // With v5 TERMINAL_DEFAULT=240px and real 26px rows, 536px yields >= 7 and 632px yields >= 11.
    assert!(heights.side_panel_visible_rows(None, 536.0, DrawerMode::Split, false, 0.0, 26.0) >= 7);
    assert!(heights.side_panel_visible_rows(None, 632.0, DrawerMode::Split, false, 0.0, 26.0) >= 11);
    assert!(heights.editor_visible_lines(512.0, DrawerMode::Hidden, false) >= 15);
    // 820px hidden drawer fills 44 whole 16px rows without emitting a partial tail line.
    assert_eq!(heights.editor_visible_lines(820.0, DrawerMode::Hidden, false), 44);
}

/// P1-08: `+N` overflow badge opens a clickable popup to activate hidden untitled tabs and clamps active width.
#[test]
fn r4_p1_08_tab_overflow_badge_opens_hidden_tab_popup_and_clamps_active() {
    let clamped = fit_tab_label_chars("very_long_untitled_document_name.rs", 28, 160.0);
    assert!(
        clamped < 28,
        "expected active label cap to shrink, got {clamped}"
    );

    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 960.0, 600.0);
    let hidden_view: ViewId = {
        let mut controller = session.controller.borrow_mut();
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        let first_untitled = controller
            .document_registry()
            .active_view()
            .unwrap_or_else(|| panic!("first untitled view missing"));
        // With inline `<`/`>` arrows removed, open enough tabs to genuinely overflow 960x600.
        for _ in 0..8 {
            controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        }
        first_untitled
    };
    session
        .dispatch_message(WorkbenchMsg::ToggleRightPanel(PanelId::Outline))
        .unwrap_or_else(|e| panic!("{e}"));
    // Direct controller `new_untitled()` edits bypass reducer impact classification; rebuild once.
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));
    let overflow_btn_key = key("kode/editor/tabbar").child(2).child(1);
    assert!(
        activate_key(&mut session, overflow_btn_key).unwrap_or_else(|e| panic!("{e}")),
        "expected clickable [v] tab overflow button"
    );
    let popup_kind = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .shell
        .open_popup;
    assert_eq!(popup_kind, Some(PopupKind::TabOverflow));
    let popup_texts = texts(&session, &subtree(&session, key("kode/popup/menu")));
    assert!(
        popup_texts.iter().any(|t| t.contains("Untitled")),
        "expected hidden untitled tab in overflow popup, got: {popup_texts:?}"
    );
    session
        .dispatch_message(WorkbenchMsg::ActivateTab(hidden_view))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        session
            .controller
            .borrow()
            .document_registry()
            .active_view(),
        Some(hidden_view)
    );
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .open_popup,
        None
    );
}

/// Creates a `480x360` session with enough opened files to place 16 tabs in `TabOverflow`.
fn open_overflow_fixture(
    workspace: &TempWorkspace,
) -> (
    crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>,
    ViewId,
    String,
) {
    for idx in 1..=20 {
        let name = format!("t{idx:02}.rs");
        fs::write(workspace.root().join(name), "fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
    }
    let session = new_session(workspace, 480.0, 360.0);
    let mut target_view = None;
    let mut target_label = String::new();
    let initial_tabs = session.controller.borrow().document_registry().view_count();
    let to_open = 16_usize.saturating_add(3).saturating_sub(initial_tabs);
    for idx in 1..=to_open {
        let name = format!("t{idx:02}.rs");
        let opened = session
            .controller
            .borrow_mut()
            .open_file(&name)
            .unwrap_or_else(|e| panic!("{e}"));
        if idx == to_open {
            target_view = Some(opened.view_id());
            target_label = name;
        }
    }
    (
        session,
        target_view.unwrap_or_else(|| panic!("target view missing")),
        target_label,
    )
}

/// P1-08: `480x360` with 16 hidden tabs paginates `TabOverflow` so tab #16 is reachable via Next.
#[test]
fn r4_p1_08_tab_overflow_pagination_reaches_tab_16_at_480x360() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let (mut session, target_view, target_label) = open_overflow_fixture(&workspace);
    let first_view = session
        .controller
        .borrow_mut()
        .view()
        .tabs
        .first()
        .map(|tab| tab.view_id)
        .unwrap_or_else(|| panic!("first view missing"));
    session
        .dispatch_message(WorkbenchMsg::ActivateTab(first_view))
        .unwrap_or_else(|e| panic!("{e}"));
    let overflow_btn_key = key("kode/editor/tabbar").child(2).child(1);
    assert!(
        activate_key(&mut session, overflow_btn_key).unwrap_or_else(|e| panic!("{e}")),
        "expected clickable [v] tab overflow button at 480x360"
    );
    let page0_texts = texts(&session, &subtree(&session, key("kode/popup/menu")));
    assert!(
        page0_texts.iter().any(|t| t.starts_with("1/") && t != "1/1"),
        "expected multi-page indicator starting at page 1 on 480x360 overflow popup, got: {page0_texts:?}"
    );
    assert!(
        !page0_texts.iter().any(|t| t == &target_label),
        "tab {target_label} should live on a later page, got page 1: {page0_texts:?}"
    );
    let next_key = key("kode/popup/menu").child(2).child(3);
    let mut page_texts = page0_texts;
    for _ in 0..4 {
        if page_texts.iter().any(|t| t == &target_label) {
            break;
        }
        assert!(
            activate_key(&mut session, next_key).unwrap_or_else(|e| panic!("{e}")),
            "expected clickable Next page button"
        );
        page_texts = texts(&session, &subtree(&session, key("kode/popup/menu")));
    }
    assert!(
        page_texts.iter().any(|t| t == &target_label),
        "expected tab {target_label} after paginating overflow popup, got: {page_texts:?}"
    );
    let item_key = (0..8_u64)
        .map(|slot| key("kode/popup/menu").child(10 + slot))
        .find(|candidate| texts(&session, &subtree(&session, *candidate)).contains(&target_label))
        .unwrap_or_else(|| panic!("missing item node for {target_label} in {page_texts:?}"));
    assert!(
        activate_key(&mut session, item_key).unwrap_or_else(|e| panic!("{e}")),
        "expected clickable hidden tab row for {target_label}"
    );
    assert_eq!(
        session
            .controller
            .borrow()
            .document_registry()
            .active_view(),
        Some(target_view)
    );
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.shell.open_popup, None);
    assert_eq!(state.0.shell.tab_overflow_page, 0);
}

/// P1-09: Git diff defers when line 2 exceeds 64 KiB even if line 1 is short and total < 1 MiB.
#[test]
fn r4_p1_09_git_diff_defers_when_second_line_exceeds_64kb() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let body = format!("short\n{}\n", "x".repeat(900 * 1024));
    fs::write(workspace.root().join("long_second.txt"), &body).unwrap_or_else(|e| panic!("{e}"));
    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|e| panic!("{e}"));
    controller
        .open_file("long_second.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.refresh_git_for_test();
    let warning = controller.last_git_warning().unwrap_or_default();
    assert!(
        warning.contains("oversized line") || warning.contains("deferred"),
        "expected oversized-line Git defer warning, got: {warning}"
    );
}

#[derive(Debug)]
struct GatedIgnoreFs {
    entered: (Mutex<bool>, Condvar),
    release: (Mutex<bool>, Condvar),
}

impl GatedIgnoreFs {
    fn new() -> Self {
        Self {
            entered: (Mutex::new(false), Condvar::new()),
            release: (Mutex::new(false), Condvar::new()),
        }
    }

    fn wait_entered(&self) {
        let (lock, cv) = &self.entered;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*guard {
            guard = cv
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn release_first(&self) {
        let (lock, cv) = &self.release;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = true;
        cv.notify_all();
    }
}

impl WorkspaceFs for GatedIgnoreFs {
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![FsEntry::new("src", true, 0)])
        } else if relative_dir == "src" {
            let mut should_block = false;
            {
                let (lock, cv) = &self.entered;
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !*guard {
                    *guard = true;
                    should_block = true;
                    cv.notify_all();
                }
            }
            if should_block {
                let (lock, cv) = &self.release;
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while !*guard {
                    guard = cv
                        .wait(guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
            Ok(vec![
                FsEntry::new("main.rs", false, 12),
                FsEntry::new("generated", true, 0),
            ])
        } else {
            Ok(Vec::new())
        }
    }

    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if relative_path == ".gitignore" {
            Ok(b"src/generated/\n".to_vec())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        }
    }
}

/// P1-11: toggling ignore policy invalidates pending first-time expansions of unloaded directories.
#[test]
fn r4_p1_11_ignore_policy_toggle_invalidates_pending_unloaded_dir_expansion() {
    let fs = Arc::new(GatedIgnoreFs::new());
    let mut workspace =
        WorkspaceTree::new("workspace", fs.clone()).unwrap_or_else(|e| panic!("{e}"));
    workspace.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
    let mut explorer = ExplorerController::mount(workspace).unwrap_or_else(|e| panic!("{e}"));

    // Enable BrowseIgnored and let its root refresh settle before expanding unloaded `src/`.
    explorer
        .set_ignore_traversal(IgnoreTraversal::BrowseIgnored)
        .unwrap_or_else(|e| panic!("{e}"));
    let settle_root = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_root && explorer.poll_updates().is_empty() {
        thread::yield_now();
    }
    explorer
        .request_expand("src")
        .unwrap_or_else(|e| panic!("{e}"));
    fs.wait_entered();

    // Switch back to RespectRules while `src/` is still pending (never loaded yet).
    explorer
        .set_ignore_traversal(IgnoreTraversal::RespectRules)
        .unwrap_or_else(|e| panic!("{e}"));
    fs.release_first();

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = explorer.poll_updates();
        if explorer
            .snapshot()
            .rows
            .iter()
            .any(|row| row.path == "src/main.rs")
        {
            break;
        }
        thread::yield_now();
    }
    let rows = explorer.snapshot().rows;
    assert!(rows.iter().any(|row| row.path == "src/main.rs"));
    assert!(
        !rows.iter().any(|row| row.path == "src/generated"),
        "stale BrowseIgnored expansion must not publish ignored child: {rows:?}"
    );
}
