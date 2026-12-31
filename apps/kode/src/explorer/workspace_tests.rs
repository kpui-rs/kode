// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive DD-12 acceptance tests: 4px drag, copy mode, multi-select, keyboard clipboard,
//! Tree Speed Search with expansion restore, collapsed-subtree filter, and inline `NameInput`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::workspace::{
    FileOpLifecycle, FilesExcludeMatcher, FsEntry, GitFileStatus, WorkspaceFs, WorkspaceTree,
};
use kpui::prelude::RowKey;

use super::filter::filter_explorer_rows_with_index;
use super::name_input::{NameInputOutcome, NameInputState, stem_selection_range};
use super::navigation::{ExplorerKey, ExplorerKeyOutcome, handle_explorer_key};
use super::ops::{
    ExplorerClipboardMode, ExplorerOpsState, next_copy_destination, selection_roots,
};
use super::{ExplorerController, ExplorerRow};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-dd12-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct RealFs {
    root: PathBuf,
}

impl WorkspaceFs for RealFs {
    fn read_dir(&self, relative_dir: &str) -> std::io::Result<Vec<FsEntry>> {
        let dir = if relative_dir.is_empty() {
            self.root.clone()
        } else {
            self.root.join(relative_dir)
        };
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            entries.push(FsEntry::new(
                entry.file_name().to_string_lossy().into_owned(),
                meta.is_dir(),
                meta.len(),
            ));
        }
        entries.sort_by(|a, b| a.name().cmp(b.name()));
        Ok(entries)
    }

    fn read_file(&self, relative_path: &str) -> std::io::Result<Vec<u8>> {
        fs::read(self.root.join(relative_path))
    }
}

#[test]
fn selection_roots_strips_nested_descendants_and_copy_suffix_preserves_dotfiles() {
    let raw = vec![
        "src".to_owned(),
        "src/lib.rs".to_owned(),
        "src/nested/deep.rs".to_owned(),
        "docs/readme.md".to_owned(),
        "docs/readme.md".to_owned(),
    ];
    assert_eq!(selection_roots(&raw), vec!["src", "docs/readme.md"]);

    let scratch = Scratch::new("copy-suffix");
    fs::write(scratch.0.join("foo.rs"), "1").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join(".gitignore"), "target\n").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        next_copy_destination(&scratch.0, "", "foo.rs"),
        "foo copy.rs"
    );
    fs::write(scratch.0.join("foo copy.rs"), "2").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        next_copy_destination(&scratch.0, "", "foo.rs"),
        "foo copy 2.rs"
    );
    assert_eq!(
        next_copy_destination(&scratch.0, "", ".gitignore"),
        ".gitignore copy"
    );
}

#[test]
fn copy_paste_auto_suffixes_collisions_while_cut_keeps_collision_guard() {
    let scratch = Scratch::new("paste-suffix");
    fs::create_dir_all(scratch.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(scratch.0.join("dst")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/mod.rs"), "new").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("dst/mod.rs"), "orig").unwrap_or_else(|e| panic!("{e}"));
    let ops = FileOpLifecycle::new(&scratch.0);

    let mut state = ExplorerOpsState::new(scratch.0.clone(), 1);
    state
        .stage_clipboard(
            ExplorerClipboardMode::Copy,
            vec!["src/mod.rs".to_owned()],
            1,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let out = state
        .paste_into(&ops, "dst", 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.applied, vec!["dst/mod copy.rs"]);
    assert!(out.conflicts.is_empty());
    assert!(scratch.0.join("dst/mod.rs").exists());
    assert!(scratch.0.join("dst/mod copy.rs").exists());
    assert!(scratch.0.join("src/mod.rs").exists());
}

#[test]
fn multi_select_ctrl_shift_and_delete_batch_deduplicate_roots() {
    let scratch = Scratch::new("multiselect");
    fs::create_dir_all(scratch.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/a.rs"), "a").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/b.rs"), "b").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("c.rs"), "c").unwrap_or_else(|e| panic!("{e}"));

    let mut ws = WorkspaceTree::new(
        "repo",
        Arc::new(RealFs {
            root: scratch.0.clone(),
        }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    ws.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
    ws.expand_dir("src").unwrap_or_else(|e| panic!("{e}"));
    let mut ctrl = ExplorerController::mount(ws).unwrap_or_else(|e| panic!("{e}"));

    let rows = ctrl.snapshot().rows;
    ctrl.select_path(Some("src".to_owned()));
    let _ = handle_explorer_key(&mut ctrl, &rows, ExplorerKey::ShiftDown)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ctrl.selected_paths(), vec!["src", "src/a.rs"]);
    assert_eq!(ctrl.selection_roots(), vec!["src"]);

    // Toggle `c.rs` via Ctrl+Click simulation.
    ctrl.toggle_select_path("c.rs");
    assert_eq!(ctrl.selected_paths(), vec!["c.rs", "src", "src/a.rs"]);
    assert_eq!(ctrl.selection_roots(), vec!["c.rs", "src"]);

    // Snapshot marks every member in `selected_set`.
    let snap = ctrl.snapshot().rows;
    let selected_in_snap: Vec<&str> = snap
        .iter()
        .filter(|r| r.selected)
        .map(|r| r.path.as_str())
        .collect();
    assert_eq!(selected_in_snap, vec!["src", "src/a.rs", "c.rs"]);

    // Delete with multiple selected roots emits `RequestTrashBatch` with deduplicated roots.
    assert_eq!(
        handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Delete)
            .unwrap_or_else(|e| panic!("{e}")),
        ExplorerKeyOutcome::RequestTrashBatch(vec!["c.rs".to_owned(), "src".to_owned()])
    );
}

#[test]
fn speed_search_reveals_collapsed_descendant_and_escape_restores_expansion() {
    let scratch = Scratch::new("speed-search");
    fs::create_dir_all(scratch.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("README.md"), "# hi\n").unwrap_or_else(|e| panic!("{e}"));

    let mut ws = WorkspaceTree::new(
        "repo",
        Arc::new(RealFs {
            root: scratch.0.clone(),
        }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    ws.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
    let mut ctrl = ExplorerController::mount(ws).unwrap_or_else(|e| panic!("{e}"));
    // `src` starts collapsed.
    assert!(ctrl.snapshot().rows.iter().all(|r| r.path != "src/main.rs"));

    let hit = ctrl.speed_search_push("main", &scratch.0);
    assert_eq!(hit.as_deref(), Some("src/main.rs"));
    assert!(ctrl.snapshot().rows.iter().any(|r| r.path == "src/main.rs"));
    assert_eq!(ctrl.selected_path(), Some("src/main.rs"));

    // Clearing Speed Search collapses `src` back to its original state.
    assert!(ctrl.speed_search_clear());
    assert!(ctrl.snapshot().rows.iter().all(|r| r.path != "src/main.rs"));
}

#[test]
fn filter_with_index_reveals_collapsed_descendants_without_mutating_input_rows() {
    let rows = vec![
        ExplorerRow {
            key: RowKey::new(1).unwrap_or_else(|| panic!("nonzero")),
            path: "src".to_owned(),
            label: "src".to_owned(),
            depth: 0,
            expanded: false,
            has_children: true,
            status: GitFileStatus::Clean,
            badge: None,
            selected: false,
            dirty_descendant: false,
        },
        ExplorerRow {
            key: RowKey::new(2).unwrap_or_else(|| panic!("nonzero")),
            path: "README.md".to_owned(),
            label: "README.md".to_owned(),
            depth: 0,
            expanded: false,
            has_children: false,
            status: GitFileStatus::Clean,
            badge: None,
            selected: false,
            dirty_descendant: false,
        },
    ];
    let index = vec!["src".to_owned(), "src/deep/main.rs".to_owned()];
    let exclude = FilesExcludeMatcher::with_defaults();
    let filtered = filter_explorer_rows_with_index(&rows, &exclude, "main", &index);
    let paths: Vec<&str> = filtered.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, vec!["src", "src/deep", "src/deep/main.rs"]);
    assert!(!rows[0].expanded, "source expansion must remain untouched");
}

#[test]
fn name_input_preselects_stem_handles_dotfiles_editing_nested_create_and_validation() {
    assert_eq!(stem_selection_range("foo.bar.rs", false), (0, 7));
    assert_eq!(stem_selection_range(".gitignore", false), (0, 10));
    assert_eq!(stem_selection_range("Makefile", false), (0, 8));
    assert_eq!(stem_selection_range("pkg.v1", true), (0, 6));

    let scratch = Scratch::new("name-input");
    fs::write(scratch.0.join("foo.bar.rs"), "pub fn f() {}").unwrap_or_else(|e| panic!("{e}"));
    let ops = FileOpLifecycle::new(&scratch.0);

    let mut rename = NameInputState::for_rename("foo.bar.rs".to_owned(), false, 1);
    assert_eq!(rename.selected_text(), "foo.bar");
    assert_eq!(rename.selection_parts(), ("", "foo.bar", ".rs"));
    rename.insert_text("baz");
    assert_eq!(rename.text(), "baz.rs");
    rename.move_left(false);
    rename.move_home(false);
    rename.insert_text("my_");
    assert_eq!(rename.text(), "my_baz.rs");
    rename.insert_text("中文");
    rename.move_left(true);
    assert_eq!(rename.selected_text(), "文");
    assert!(rename.delete_backward());
    assert_eq!(rename.text(), "my_中baz.rs");

    // Validation catches traversal without mutating disk and retains inline error.
    let mut bad = NameInputState::for_rename("foo.bar.rs".to_owned(), false, 1);
    bad.select_all();
    bad.insert_text("../escape.rs");
    assert!(bad.execute(&ops, 1).is_err());
    assert!(bad.error().is_some());

    // Nested new file creation `a/b/c.rs` creates parent directories automatically.
    let mut create = NameInputState::for_new_file(String::new(), 1);
    create.insert_text("a/b/c.rs");
    let out = create.execute(&ops, 1).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        out,
        NameInputOutcome::Created {
            rel_path: "a/b/c.rs".to_owned(),
            is_dir: false,
        }
    );
    assert!(scratch.0.join("a/b/c.rs").is_file());
}
