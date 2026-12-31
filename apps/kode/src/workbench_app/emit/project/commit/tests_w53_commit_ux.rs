// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 53 Track 4 integration tests for untracked "New File" Side-by-Side Diff and
//! group checkbox Stage All / Unstage All parity (including `Git -> Console` audit logging).

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_editor::LexerState;
use kode_git::{ChangeTreeEntry, DiffRow, DiffViewLayout, DiffViewRow, GitCliRepo, StageCheckState};
use kpui::prelude::WindowId;

use super::super::actions::{CommitE2Msg, reduce_commit_e2};
use super::super::widgets::BucketSummary;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::reduce_git_commit_message;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::syntax::syntax_line;

static NEXT_W53_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(tag: &str) -> Self {
        let id = NEXT_W53_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w53-commit-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "--quiet", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode W53"]);
        repo.git(&["config", "user.email", "w53@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn write(&self, rel: &str, body: impl AsRef<[u8]>) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, body).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
    }

    fn porcelain(&self) -> String {
        self.git(&["status", "--porcelain", "-uall"])
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_state(repo: &TempRepo) -> WorkbenchState {
    let wb = KodeWorkbench::new(repo.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    )
}

fn console_commands(state: &WorkbenchState) -> Vec<String> {
    state
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .console_entries
        .into_iter()
        .map(|entry| entry.command_label)
        .collect()
}

fn bucket_state(state: &WorkbenchState, unversioned: bool) -> Option<BucketSummary> {
    let ctrl = state.controller.borrow();
    let entries = ctrl.git_commit_entries();
    let matching: Vec<&ChangeTreeEntry> = entries
        .iter()
        .filter(|e| e.is_untracked() == unversioned)
        .collect();
    (!matching.is_empty()).then(|| BucketSummary::from_entries(&matching))
}

#[test]
fn untracked_rs_file_opens_clean_new_file_side_by_side_diff_with_syntax_spans() {
    let repo = TempRepo::new("untracked-rs-diff");
    repo.write("tracked.rs", "pub fn base() {}\n");
    repo.git(&["add", "tracked.rs"]);
    repo.git(&["commit", "--quiet", "-m", "init"]);

    let lines = [
        "pub struct Greeter {",
        "    name: String,",
        "}",
        "",
        "pub fn greet(g: &Greeter) -> usize {",
        "    g.name.len()",
        "}",
    ];
    let body = format!("{}\n", lines.join("\n"));
    repo.write("src/new_greeter.rs", &body);

    let mut state = make_state(&repo);
    let path_id = state.paths.borrow_mut().intern("src/new_greeter.rs");
    reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(path_id))
        .unwrap_or_else(|e| panic!("open untracked diff: {e}"));

    let ctrl = state.controller.borrow();
    assert!(ctrl.is_diff_toolbar_active());
    let proj = ctrl
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected active diff projection"));
    assert_eq!(proj.path, "src/new_greeter.rs");
    assert_eq!(proj.layout, DiffViewLayout::SideBySide);
    assert_eq!(proj.left_badge, "Index");
    assert_eq!(proj.summary_notice, None);
    assert_eq!(proj.removed_lines, 0);
    assert_eq!(proj.added_lines, lines.len() as u64);
    assert_eq!(proj.rows.len(), lines.len());

    // Every single row must be Added (empty left pane, exact right-pane text with Rust syntax tokens).
    let mut lex_state = LexerState::INITIAL;
    let mut saw_multi_span = false;
    for (idx, row) in proj.rows.iter().enumerate() {
        match row {
            DiffViewRow::Content {
                row: DiffRow::Added(line),
                ..
            } => {
                assert_eq!(line.line_number(), (idx + 1) as u64);
                assert_eq!(line.text(), lines[idx]);
                if let Ok(spans) = syntax_line("src/new_greeter.rs", line.text(), &mut lex_state)
                    && spans.len() >= 2
                {
                    saw_multi_span = true;
                }
            }
            other => panic!("expected DiffRow::Added at row {idx}, got {other:?}"),
        }
    }
    assert!(saw_multi_span, "expected Rust syntax highlighting spans on untracked file");
}

#[test]
fn untracked_binary_oversized_and_unborn_head_files_open_gracefully() {
    let repo = TempRepo::new("untracked-edges");
    // Fresh repo with unborn HEAD (no commits yet): text untracked file still renders clean Added lines.
    repo.write("first.rs", "pub fn first() -> i32 { 1 }\npub fn second() -> i32 { 2 }\n");
    let mut binary_bytes = vec![0x7f, b'E', b'L', b'F', 0x00, 0x01, 0x02];
    binary_bytes.extend_from_slice(&[0x00; 64]);
    repo.write("blob.bin", &binary_bytes);
    // 16 MiB + 1 KiB text file without NUL bytes must short-circuit via metadata guard.
    let huge = vec![b'a'; 16 * 1024 * 1024 + 1024];
    repo.write("huge.txt", &huge);

    let mut state = make_state(&repo);
    let first_id = state.paths.borrow_mut().intern("first.rs");
    reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(first_id))
        .unwrap_or_else(|e| panic!("unborn untracked text diff: {e}"));
    {
        let ctrl = state.controller.borrow();
        let proj = ctrl.git_log().diff_projection().unwrap_or_else(|| panic!("no proj"));
        assert_eq!(proj.added_lines, 2);
        assert_eq!(proj.removed_lines, 0);
        assert!(proj.summary_notice.is_none());
    }

    let bin_id = state.paths.borrow_mut().intern("blob.bin");
    reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(bin_id))
        .unwrap_or_else(|e| panic!("binary untracked diff: {e}"));
    {
        let ctrl = state.controller.borrow();
        let proj = ctrl.git_log().diff_projection().unwrap_or_else(|| panic!("no bin proj"));
        assert!(proj.summary_notice.is_some(), "expected summary notice for binary file");
        assert!(proj.rows.is_empty());
    }

    let huge_id = state.paths.borrow_mut().intern("huge.txt");
    reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(huge_id))
        .unwrap_or_else(|e| panic!("oversized untracked diff: {e}"));
    {
        let ctrl = state.controller.borrow();
        let proj = ctrl.git_log().diff_projection().unwrap_or_else(|| panic!("no huge proj"));
        assert!(proj.summary_notice.is_some(), "expected summary notice for oversized file");
        assert!(proj.rows.is_empty());
    }
}

#[test]
fn group_checkboxes_stage_all_unstage_all_and_log_console_including_partial_and_untracked() {
    let repo = TempRepo::new("group-stage-parity");
    repo.write("a.rs", "l1\nl2\nl3\nl4\nl5\nl6\n");
    repo.write("b.rs", "pub fn b() -> i32 { 1 }\n");
    repo.git(&["add", "a.rs", "b.rs"]);
    repo.git(&["commit", "--quiet", "-m", "init"]);

    // Partially stage a.rs, leave b.rs unstaged, add two untracked files.
    repo.write("a.rs", "l1\nl2_staged\nl3\nl4\nl5\nl6\n");
    repo.git(&["add", "a.rs"]);
    repo.write("a.rs", "l1\nl2_staged\nl3\nl4\nl5_unstaged\nl6\n");
    repo.write("b.rs", "pub fn b() -> i32 { 2 }\n");
    repo.write("u1.rs", "pub fn u1() {}\n");
    repo.write("dir/u2.rs", "pub fn u2() {}\n");

    let mut state = make_state(&repo);
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 2, state: StageCheckState::PartiallyStaged })
    );
    assert_eq!(
        bucket_state(&state, true),
        Some(BucketSummary { total: 2, state: StageCheckState::Unstaged })
    );

    // 1. Toggle `Unversioned Files` group checkbox -> stages ALL untracked files via `git add --`.
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageUnversionedRoot)
        .unwrap_or_else(|e| panic!("stage unversioned group: {e}"));
    let status_after_unv = repo.porcelain();
    assert!(status_after_unv.contains("A  u1.rs"), "status={status_after_unv}");
    assert!(status_after_unv.contains("A  dir/u2.rs"), "status={status_after_unv}");
    assert!(bucket_state(&state, true).is_none());
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 4, state: StageCheckState::PartiallyStaged })
    );
    assert!(
        console_commands(&state).iter().any(|c| c.starts_with("git add -- ") && c.contains("u1.rs")),
        "expected git add console entry; got {:?}",
        console_commands(&state)
    );

    // 2. Toggle `Changes` indeterminate `[-]` checkbox -> stages ALL remaining (including partial `a.rs`).
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageChangesRoot)
        .unwrap_or_else(|e| panic!("stage changes group from indeterminate: {e}"));
    let status_all_staged = repo.porcelain();
    assert!(status_all_staged.contains("M  a.rs"), "status={status_all_staged}");
    assert!(status_all_staged.contains("M  b.rs"), "status={status_all_staged}");
    assert!(status_all_staged.contains("A  u1.rs"), "status={status_all_staged}");
    assert!(status_all_staged.contains("A  dir/u2.rs"), "status={status_all_staged}");
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 4, state: StageCheckState::FullyStaged })
    );

    // 3. Toggle `Changes` fully checked `[x]` checkbox -> unstages ALL cleanly via `git reset HEAD --`.
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageChangesRoot)
        .unwrap_or_else(|e| panic!("unstage changes group: {e}"));
    let status_unstaged = repo.porcelain();
    assert!(status_unstaged.contains(" M a.rs"), "status={status_unstaged}");
    assert!(status_unstaged.contains(" M b.rs"), "status={status_unstaged}");
    assert!(status_unstaged.contains("?? u1.rs"), "status={status_unstaged}");
    assert!(status_unstaged.contains("?? dir/u2.rs"), "status={status_unstaged}");
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 2, state: StageCheckState::Unstaged })
    );
    assert_eq!(
        bucket_state(&state, true),
        Some(BucketSummary { total: 2, state: StageCheckState::Unstaged })
    );
    assert!(
        console_commands(&state).iter().any(|c| c.starts_with("git reset HEAD -- ")),
        "expected git reset HEAD console entry; got {:?}",
        console_commands(&state)
    );
    assert_single_file_stage_console(&mut state);
}

fn assert_single_file_stage_console(state: &mut WorkbenchState) {
    let b_id = state.paths.borrow_mut().intern("b.rs");
    reduce_git_commit_message(state, WorkbenchMsg::ToggleStageFile(b_id))
        .unwrap_or_else(|e| panic!("stage b.rs: {e}"));
    assert_eq!(
        bucket_state(state, false),
        Some(BucketSummary { total: 2, state: StageCheckState::PartiallyStaged })
    );
    assert!(
        console_commands(state).iter().any(|c| c == "git add -- b.rs"),
        "expected single-file git add log; got {:?}",
        console_commands(state)
    );
    reduce_git_commit_message(state, WorkbenchMsg::ToggleStageFile(b_id))
        .unwrap_or_else(|e| panic!("unstage b.rs: {e}"));
    assert!(
        console_commands(state).iter().any(|c| c == "git reset HEAD -- b.rs"),
        "expected single-file git reset log; got {:?}",
        console_commands(state)
    );
}

#[test]
fn changes_bucket_with_only_partial_and_staged_files_stages_all_instead_of_unstaging() {
    let repo = TempRepo::new("partial-plus-staged");
    repo.write("p.rs", "l1\nl2\nl3\nl4\nl5\n");
    repo.write("s.rs", "pub fn s() -> i32 { 1 }\n");
    repo.git(&["add", "p.rs", "s.rs"]);
    repo.git(&["commit", "--quiet", "-m", "init"]);

    // p.rs is PartiallyStaged, s.rs is FullyStaged -> zero Unstaged entries, bucket is indeterminate.
    repo.write("p.rs", "l1\nl2_staged\nl3\nl4\nl5\n");
    repo.write("s.rs", "pub fn s() -> i32 { 2 }\n");
    repo.git(&["add", "p.rs", "s.rs"]);
    repo.write("p.rs", "l1\nl2_staged\nl3\nl4_unstaged\nl5\n");

    let mut state = make_state(&repo);
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 2, state: StageCheckState::PartiallyStaged })
    );

    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageChangesRoot)
        .unwrap_or_else(|e| panic!("stage indeterminate partial+staged: {e}"));
    assert_eq!(
        bucket_state(&state, false),
        Some(BucketSummary { total: 2, state: StageCheckState::FullyStaged })
    );
    let git_repo = GitCliRepo::open(repo.path()).unwrap_or_else(|e| panic!("open: {e}"));
    let snap = git_repo.status().unwrap_or_else(|e| panic!("status: {e}"));
    assert!(
        kode_git::build_change_entries(snap.entries())
            .iter()
            .all(|e| e.stage_state() == StageCheckState::FullyStaged)
    );
}
