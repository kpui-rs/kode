// @author kongweiguang

//! Unit tests for Explorer context menu descriptors, generation fencing, rename, trash, and clipboard.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::workspace::FileOpLifecycle;
use kpui::TrashOutcome;

use super::{
    EXPLORER_CONTEXT_MENU, ExplorerClipboardMode, ExplorerMenuAction, ExplorerOpError,
    ExplorerOpsState, PathRewrite, plan_rename,
};

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let id = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-explorer-ops-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn context_menu_contains_all_eleven_required_actions_in_order() {
    let expected = [
        (ExplorerMenuAction::NewFile, "explorer-menu-new-file"),
        (ExplorerMenuAction::NewFolder, "explorer-menu-new-folder"),
        (ExplorerMenuAction::Rename, "explorer-menu-rename-f2"),
        (ExplorerMenuAction::Trash, "explorer-menu-trash-bin"),
        (ExplorerMenuAction::Cut, "explorer-menu-cut"),
        (ExplorerMenuAction::Copy, "explorer-menu-copy"),
        (ExplorerMenuAction::Paste, "explorer-menu-paste"),
        (ExplorerMenuAction::Duplicate, "explorer-menu-duplicate"),
        (ExplorerMenuAction::CopyPath, "explorer-menu-copy-path"),
        (ExplorerMenuAction::CopyRelativePath, "explorer-menu-copy-rel-path"),
        (ExplorerMenuAction::CopyAsPrompt, "explorer-menu-copy-prompt"),
        (ExplorerMenuAction::OpenInTerminal, "explorer-menu-open-terminal"),
        (ExplorerMenuAction::RevealInFileManager, "explorer-menu-reveal"),
        (ExplorerMenuAction::ShowFileHistory, "git-show-file-history"),
        (ExplorerMenuAction::CompareWithBranch, "git-compare-with-branch"),
    ];
    let actual: Vec<_> = EXPLORER_CONTEXT_MENU
        .iter()
        .map(|item| (item.action, item.label))
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn workspace_generation_fences_stale_context_menu_rename_trash_and_paste() {
    let scratch = Scratch::new("fence");
    fs::write(scratch.0.join("a.rs"), b"fn a() {}").unwrap_or_else(|e| panic!("{e}"));
    let ops = FileOpLifecycle::new(&scratch.0);

    let mut state = ExplorerOpsState::new(scratch.0.clone(), 1);
    state
        .open_context_menu("a.rs", false, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.context_menu().is_some());

    state
        .begin_rename("a.rs", 1)
        .unwrap_or_else(|e| panic!("{e}"));
    state.update_rename_draft("b.rs".to_string());
    state
        .stage_clipboard(ExplorerClipboardMode::Copy, vec!["a.rs".to_string()], 1)
        .unwrap_or_else(|e| panic!("{e}"));

    // Switching workspace advances generation and clears pending operations.
    state.switch_workspace(scratch.0.clone(), 2);
    assert!(state.context_menu().is_none());
    assert!(state.rename_state().is_none());
    assert!(state.clipboard().mode(2).is_none());

    // Calling with stale generation 1 must fail cleanly without touching disk.
    assert!(matches!(
        state.open_context_menu("a.rs", false, 1),
        Err(ExplorerOpError::StaleWorkspaceGeneration {
            expected: 1,
            actual: 2
        })
    ));
    assert!(matches!(
        state.begin_rename("a.rs", 1),
        Err(ExplorerOpError::StaleWorkspaceGeneration {
            expected: 1,
            actual: 2
        })
    ));
    assert!(matches!(
        state.confirm_rename(&ops, 1),
        Err(ExplorerOpError::StaleWorkspaceGeneration {
            expected: 1,
            actual: 2
        })
    ));
    assert!(matches!(
        state.request_trash("a.rs", false, 1),
        Err(ExplorerOpError::StaleWorkspaceGeneration {
            expected: 1,
            actual: 2
        })
    ));
    assert!(matches!(
        state.paste_into(&ops, "", 1),
        Err(ExplorerOpError::StaleWorkspaceGeneration {
            expected: 1,
            actual: 2
        })
    ));
    assert!(scratch.0.join("a.rs").exists());
    assert!(!scratch.0.join("b.rs").exists());
}

#[test]
fn case_only_rename_plan_uses_two_step_temp_and_returns_rewrite_hook() {
    let scratch = Scratch::new("case");
    fs::create_dir_all(scratch.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/widget.rs"), b"struct W;").unwrap_or_else(|e| panic!("{e}"));
    let ops = FileOpLifecycle::new(&scratch.0);

    let plan =
        plan_rename(&scratch.0, "src/widget.rs", "Widget.rs").unwrap_or_else(|e| panic!("{e}"));
    assert!(plan.two_step_temp);
    assert_eq!(plan.old_path, "src/widget.rs");
    assert_eq!(plan.new_path, "src/Widget.rs");
    assert!(plan.temp_path.is_some());

    // Rejects invalid names containing separators or traversal.
    assert!(plan_rename(&scratch.0, "src/widget.rs", "../escape.rs").is_err());
    assert!(plan_rename(&scratch.0, "src/widget.rs", "sub/a.rs").is_err());
    assert!(plan_rename(&scratch.0, "src/widget.rs", "   ").is_err());

    let mut state = ExplorerOpsState::new(scratch.0.clone(), 3);
    state
        .begin_rename("src/widget.rs", 3)
        .unwrap_or_else(|e| panic!("{e}"));
    state.update_rename_draft("Widget.rs".to_string());
    let rewrite = state
        .confirm_rename(&ops, 3)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        rewrite,
        Some(PathRewrite {
            old_path: "src/widget.rs".to_string(),
            new_path: "src/Widget.rs".to_string(),
        })
    );
    assert!(state.rename_state().is_none());
}

#[test]
fn trash_failure_never_falls_back_to_hard_delete() {
    let scratch = Scratch::new("trash");
    let file_path = scratch.0.join("precious.rs");
    fs::write(&file_path, b"do not lose").unwrap_or_else(|e| panic!("{e}"));

    let mut state = ExplorerOpsState::new(scratch.0.clone(), 7);
    for failure in [
        TrashOutcome::Unavailable,
        TrashOutcome::PermissionDenied,
        TrashOutcome::Failed,
        TrashOutcome::OutcomeUncertain,
        TrashOutcome::Cancelled,
        TrashOutcome::SourceChanged,
    ] {
        state
            .request_trash("precious.rs", false, 7)
            .unwrap_or_else(|e| panic!("{e}"));
        let result = state.confirm_trash_with(7, |_| failure);
        assert!(matches!(
            result,
            Err(ExplorerOpError::TrashFailed { outcome, .. }) if outcome == failure
        ));
        assert!(
            file_path.exists(),
            "file must survive trash failure {failure:?}"
        );
        assert_eq!(
            fs::read(&file_path).unwrap_or_default(),
            b"do not lose",
            "file contents must remain intact after {failure:?}"
        );
        assert!(state.trash_confirmation().is_some());
    }

    // Succeeding trash clears confirmation state.
    let trashed = state
        .confirm_trash_with(7, |_| TrashOutcome::Trashed)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(trashed, "precious.rs");
    assert!(state.trash_confirmation().is_none());
}

#[test]
fn cut_copy_paste_detects_collisions_recursion_and_emits_rewrite_hooks() {
    let scratch = Scratch::new("clipboard");
    fs::create_dir_all(scratch.0.join("src/nested")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(scratch.0.join("dst")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/one.rs"), b"1").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("src/dup.rs"), b"new").unwrap_or_else(|e| panic!("{e}"));
    fs::write(scratch.0.join("dst/dup.rs"), b"keep").unwrap_or_else(|e| panic!("{e}"));
    let ops = FileOpLifecycle::new(&scratch.0);

    let mut state = ExplorerOpsState::new(scratch.0.clone(), 5);
    // Copy preserves clipboard for repeat pastes and emits no rewrites.
    state
        .stage_clipboard(
            ExplorerClipboardMode::Copy,
            vec!["src/one.rs".to_string()],
            5,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let copy_out = state
        .paste_into(&ops, "dst", 5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(copy_out.applied, vec!["dst/one.rs"]);
    assert!(copy_out.rewrites.is_empty());
    assert!(copy_out.conflicts.is_empty());
    assert_eq!(state.clipboard().mode(5), Some(ExplorerClipboardMode::Copy));

    // Collision leaves destination intact and keeps Cut clipboard staged.
    state
        .stage_clipboard(
            ExplorerClipboardMode::Cut,
            vec!["src/dup.rs".to_string()],
            5,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let conflict = state
        .paste_into(&ops, "dst", 5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(conflict.applied.is_empty());
    assert_eq!(conflict.conflicts.len(), 1);
    assert_eq!(
        fs::read(scratch.0.join("dst/dup.rs")).unwrap_or_default(),
        b"keep"
    );
    assert_eq!(state.clipboard().mode(5), Some(ExplorerClipboardMode::Cut));

    // Recursion guard blocks moving a folder into its own descendant.
    state
        .stage_clipboard(ExplorerClipboardMode::Cut, vec!["src".to_string()], 5)
        .unwrap_or_else(|e| panic!("{e}"));
    let rec = state
        .paste_into(&ops, "src/nested", 5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(rec.applied.is_empty());
    assert_eq!(rec.conflicts.len(), 1);

    // Clean Cut emits rewrite hook and clears clipboard.
    state
        .stage_clipboard(
            ExplorerClipboardMode::Cut,
            vec!["src/one.rs".to_string()],
            5,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let cut_out = state
        .paste_into(&ops, "", 5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(cut_out.applied, vec!["one.rs"]);
    assert_eq!(
        cut_out.rewrites,
        vec![PathRewrite {
            old_path: "src/one.rs".to_string(),
            new_path: "one.rs".to_string(),
        }]
    );
    assert!(state.clipboard().mode(5).is_none());
    assert!(!scratch.0.join("src/one.rs").exists());
    assert!(scratch.0.join("one.rs").exists());
}
