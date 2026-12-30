// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for hierarchical Commit tree compaction, collapse retention, unique keys, and viewport bounds.

use std::collections::BTreeSet;

use kode_git::{ChangeTreeEntry, GitStatusEntry, build_change_entries};

use super::{
    COMMIT_ROW_HEIGHT_PX, CommitTreeRow, RootBucketKind, RootCollapse, build_tree_rows,
};
use crate::workbench_app::shell_state::{CommitGroup, ListViewport};

fn untracked_entries(paths: &[&str]) -> Vec<ChangeTreeEntry> {
    let status_entries: Vec<GitStatusEntry> = paths
        .iter()
        .map(|path| GitStatusEntry::Untracked(path.as_bytes().to_vec()))
        .collect();
    build_change_entries(&status_entries)
}

#[test]
fn single_child_directories_compact_cleanly() {
    let entries = untracked_entries(&["src/main/java/io/StoreContract.java"]);
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &BTreeSet::new(), RootCollapse::default(), false);
    assert_eq!(rows.len(), 3);
    assert!(matches!(&rows[0], CommitTreeRow::RootBucket { kind: RootBucketKind::Unversioned, .. }));
    assert!(matches!(
        &rows[1],
        CommitTreeRow::Folder { path, display_label, depth: 1, .. }
            if path == "src/main/java/io" && display_label == "src/main/java/io"
    ));
    assert!(matches!(
        &rows[2],
        CommitTreeRow::File { display_name, depth: 2, .. } if *display_name == "StoreContract.java"
    ));
}

#[test]
fn collapse_all_keeps_compacted_root_folder_visible() {
    let entries = untracked_entries(&["src/ui/a.rs"]);
    let collapsed: BTreeSet<String> = ["src/ui"].into_iter().map(str::to_owned).collect();
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &collapsed, RootCollapse::default(), false);
    assert_eq!(rows.len(), 2);
    assert!(matches!(&rows[1], CommitTreeRow::Folder { path, collapsed: true, .. } if path == "src/ui"));
}

#[test]
fn large_directory_tree_assigns_disjoint_unique_keys() {
    let paths: Vec<String> = (0..120).map(|idx| format!("dir_{idx:03}/file.rs")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let entries = untracked_entries(&refs);
    let rows = build_tree_rows(&entries, CommitGroup::Directory, &BTreeSet::new(), RootCollapse::default(), false);
    assert_eq!(rows.len(), 241);
    let mut seen = BTreeSet::new();
    for row in rows {
        let key = match row {
            CommitTreeRow::RootBucket { key, .. }
            | CommitTreeRow::Folder { key, .. }
            | CommitTreeRow::File { key, .. }
            | CommitTreeRow::StatusHeader { key, .. } => key,
        };
        assert!(seen.insert(key), "duplicate node key detected: {key:#x}");
    }
}

#[test]
fn commit_tree_viewport_bounds_over_512_changed_files() {
    let paths: Vec<String> = (0..600).map(|idx| format!("file_{idx:04}.rs")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let entries = untracked_entries(&refs);
    let rows = build_tree_rows(&entries, CommitGroup::Flat, &BTreeSet::new(), RootCollapse::default(), false);
    assert_eq!(rows.len(), 601);
    let vp = ListViewport::new(595, 24, 2, rows.len());
    assert_eq!(vp.first_visible, 577);
    assert_eq!(vp.visible_range().len(), 24);
    assert!(vp.scrollbar_thumb(24.0 * COMMIT_ROW_HEIGHT_PX).is_some());
}

#[test]
fn single_repo_changelist_mode_omits_unstaged_subheader_while_staging_keeps_it() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("kode-w24-tree-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let src_dir = dir.join("src");
    std::fs::create_dir_all(&src_dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "W24"]);
    git(&["config", "user.email", "w24@kode.local"]);
    std::fs::write(src_dir.join("lib.rs"), "pub fn base() {}\n")
        .unwrap_or_else(|e| panic!("write base failed: {e}"));
    git(&["add", "src/lib.rs"]);
    git(&["commit", "--quiet", "-m", "init"]);
    std::fs::write(src_dir.join("lib.rs"), "pub fn changed() {}\n")
        .unwrap_or_else(|e| panic!("write edit failed: {e}"));

    let repo = kode_git::GitCliRepo::open(&dir).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let status = repo.status().unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(status.entries());
    let _ = std::fs::remove_dir_all(&dir);

    // Changelist mode (staging off): `Changes` -> compacted `src` folder -> `lib.rs` (no `Unstaged` subheader).
    let changelist_rows =
        build_tree_rows(&entries, CommitGroup::Status, &BTreeSet::new(), RootCollapse::default(), false);
    assert!(
        changelist_rows
            .iter()
            .all(|row| !matches!(row, CommitTreeRow::StatusHeader { .. })),
        "changelist mode must omit redundant Unstaged subheader: {changelist_rows:?}"
    );
    assert_eq!(changelist_rows.len(), 3);
    assert!(matches!(
        &changelist_rows[0],
        CommitTreeRow::RootBucket { kind: RootBucketKind::Changes, .. }
    ));
    assert!(matches!(
        &changelist_rows[1],
        CommitTreeRow::Folder { path, depth: 1, .. } if path == "src"
    ));
    assert!(matches!(
        &changelist_rows[2],
        CommitTreeRow::File { display_name, depth: 2, .. } if *display_name == "lib.rs"
    ));

    // Staging mode (staging on): keeps explicit `Unstaged` status subheader.
    let staging_rows =
        build_tree_rows(&entries, CommitGroup::Status, &BTreeSet::new(), RootCollapse::default(), true);
    assert_eq!(staging_rows.len(), 3);
    assert!(matches!(
        &staging_rows[1],
        CommitTreeRow::StatusHeader { title: "git-commit-group-unstaged", count: 1, .. }
    ));
    assert!(matches!(
        &staging_rows[2],
        CommitTreeRow::File { display_name, depth: 1, .. } if *display_name == "src/lib.rs"
    ));
}

#[test]
fn long_commit_tree_filenames_and_folders_truncate_with_ellipsis() {
    use super::super::tree_rows::{
        file_label_budget_px, folder_label_budget_px, truncate_commit_label,
    };

    let long_file = "wave26_plugins_and_pillars_probe.ps1";
    let file_budget = file_label_budget_px(268.0, 48.0, false);
    let truncated = truncate_commit_label(long_file, file_budget, 13.0);
    assert!(
        truncated.ends_with('\u{2026}'),
        "expected trailing ellipsis for long file at budget={file_budget:.1}, got {truncated:?}"
    );
    assert!(truncated.len() < long_file.len());

    // Short filenames remain completely untouched.
    assert_eq!(truncate_commit_label("lib.rs", file_budget, 13.0), "lib.rs");

    // Selected row slightly narrows budget to honor the rounded inset pill.
    assert!(file_label_budget_px(268.0, 48.0, true) < file_budget);

    // Compacted folder paths truncate cleanly while reserving space for the `4 files` count.
    let long_folder = "apps\\kode\\src\\workbench_app\\emit\\project\\commit";
    let folder_budget = folder_label_budget_px(268.0, 32.0, "4 files", 13.0);
    let trunc_folder = truncate_commit_label(long_folder, folder_budget, 13.0);
    assert!(
        trunc_folder.ends_with('\u{2026}'),
        "expected trailing ellipsis for long folder at budget={folder_budget:.1}, got {trunc_folder:?}"
    );
    assert!(trunc_folder.len() < long_folder.len());
    assert_eq!(truncate_commit_label("src", folder_budget, 13.0), "src");
}

#[test]
fn nested_commit_filename_truncates_at_260px_with_12px_right_margin() {
    use super::super::tree_rows::{
        file_label_budget_px, folder_label_budget_px, truncate_commit_label,
    };
    use crate::workbench_app::chrome::tokens::{CONTROL_GAP, spacing};
    use crate::workbench_app::emit::project::commit::widgets::{CHECKBOX_HIT_PX, FIXED_ICON_PX};
    use crate::workbench_app::font_metrics::text_width_px;

    let panel_w = 260.0_f32;
    let font_px = 13.0_f32;
    let pad_x = spacing().s6().0 * 2.0;
    let gap = CONTROL_GAP.0;
    let name = "wave26_plugins_and_pillars_probe.ps1";

    for depth in [2_u16, 3_u16] {
        let indent_px = f32::from(depth) * 16.0;
        let row_prefix = pad_x + (indent_px + gap) + (CHECKBOX_HIT_PX + gap) + (FIXED_ICON_PX + gap);
        let budget = file_label_budget_px(panel_w, indent_px, false);
        assert!((budget - (panel_w - row_prefix - 12.0)).abs() < 1e-3);

        let fitted = truncate_commit_label(name, budget, font_px);
        assert!(fitted.ends_with('\u{2026}'), "depth={depth}: expected ellipsis, got {fitted:?}");
        let used_right = row_prefix + text_width_px(&fitted, font_px);
        assert!(
            panel_w - used_right >= 12.0 - 1e-3,
            "depth={depth}: expected >= 12px right margin at {panel_w}px, got {:.2}px for {fitted:?}",
            panel_w - used_right
        );
    }

    // Folder row also preserves >= 12px right margin including its file-count suffix.
    let folder_indent = 32.0_f32;
    let count = "4 files";
    let folder_budget = folder_label_budget_px(panel_w, folder_indent, count, font_px);
    let fitted_folder = truncate_commit_label("tests\\visual\\nested_long_folder", folder_budget, font_px);
    assert!(fitted_folder.ends_with('\u{2026}'));
    let folder_prefix = pad_x
        + (folder_indent + gap)
        + (FIXED_ICON_PX + gap)
        + (CHECKBOX_HIT_PX + gap)
        + (FIXED_ICON_PX + gap)
        + (6.0 + gap * 2.0 + text_width_px(count, font_px));
    assert!(panel_w - (folder_prefix + text_width_px(&fitted_folder, font_px)) >= 12.0 - 1e-3);
}

fn setup_single_repo_with_nested_probe(label: &str, nested_rel: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("{label}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let nested_abs = dir.join(nested_rel);
    if let Some(parent) = nested_abs.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir: {e}"));
    }
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "W31"]);
    git(&["config", "user.email", "w31@kode.local"]);
    git(&["config", "core.autocrlf", "false"]);
    std::fs::write(&nested_abs, "# line 1\n# line 2\n").unwrap_or_else(|e| panic!("w: {e}"));
    git(&["add", nested_rel]);
    git(&["commit", "--quiet", "-m", "init"]);
    std::fs::write(&nested_abs, "# line 1 edited\n# line 2\n# line 3\n")
        .unwrap_or_else(|e| panic!("w2: {e}"));
    dir
}

#[test]
fn single_repo_ctrl_d_opens_diff_and_preserves_commit_entries_across_async_refresh() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use kpui::platform::PlatformEvent;
    use kpui::types::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::routing::handle_platform_input;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    const MOD_CONTROL: u16 = 2;
    let nested_rel = "tests/visual/wave26_plugins_and_pillars_probe.ps1";
    let dir = setup_single_repo_with_nested_probe("kode-w31-single-ctrl-d", nested_rel);

    let wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.activate_panel(PanelId::Commit);
    state.shell.panel_focus = Some(PanelId::Commit);
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_tree_focused = false;
    state.shell.commit_drawers.tree_nav.select_path(nested_rel);

    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x44,
            pressed: true,
            modifiers: MOD_CONTROL,
        },
    ));
    assert!(state.controller.borrow().is_diff_toolbar_active());
    assert_eq!(state.controller.borrow().git_log().diff_layout(), kode_git::DiffViewLayout::SideBySide);
    assert!(state.controller.borrow().git_commit_entries().iter().any(|e| e.path() == nested_rel));

    // Trigger subsequent async git refresh and verify commit entries stay populated.
    state.controller.borrow_mut().request_git_async_refresh();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = state.controller.borrow_mut().poll_async_services();
        assert!(
            state.controller.borrow().git_commit_entries().iter().any(|e| e.path() == nested_rel),
            "single-repo commit entries disappeared during async refresh"
        );
        if !state.controller.borrow().is_git_updating() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
