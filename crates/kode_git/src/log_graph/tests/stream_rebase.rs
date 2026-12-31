// @author kongweiguang

//! Deterministic WP-E4 tests: streaming log, doubling prefetch, debounce, merged refs, and rebase.

use std::process::Command;

use super::TempGitRepo;
use crate::git::{GitCliRepo, ObjectFormat};
use crate::log_graph::{
    FilterDebouncer, GitLogFilter, INITIAL_LOG_BATCH, LOG_FILTER_DEBOUNCE_MS, LOG_PREFETCH_ROWS,
    MAX_LOG_WINDOW, RefBadgeKind, build_stream_log_args, load_file_history, load_selection_history,
    load_stream_page, merge_commit_refs, next_doubling_batch, parse_stream_log_nul,
    should_prefetch_more,
};
use crate::rebase::{
    RebaseAction, RebaseError, RebaseOutcome, RebasePlan, RebasePlanItem, create_reset_backup_ref,
    detect_rebase_paused, execute_interactive_rebase,
};

#[test]
fn unlimited_virtual_log_and_doubling_prefetch() {
    assert_eq!(INITIAL_LOG_BATCH, 500);
    assert_eq!(MAX_LOG_WINDOW, 20_000);
    assert_eq!(LOG_PREFETCH_ROWS, 100);
    assert_eq!(next_doubling_batch(500), 1_000);
    assert_eq!(next_doubling_batch(1_000), 2_000);
    assert_eq!(next_doubling_batch(2_000), 4_000);
    assert_eq!(next_doubling_batch(4_000), 8_000);
    assert_eq!(next_doubling_batch(8_000), 16_000);
    assert_eq!(next_doubling_batch(16_000), 20_000);
    assert_eq!(next_doubling_batch(20_000), 20_000);

    // 600px viewport at 24px row height yields 25 rows (no 8-row cap).
    let visible_rows = 600_usize / 24_usize;
    assert_eq!(visible_rows, 25);
    assert!(!should_prefetch_more(0, visible_rows, 500, true));
    assert!(should_prefetch_more(380, visible_rows, 500, true));
    assert!(should_prefetch_more(11_890, visible_rows, 12_000, true));
    assert!(!should_prefetch_more(19_950, visible_rows, 20_000, true));
    assert!(!should_prefetch_more(480, visible_rows, 500, false));
}

#[test]
fn filter_bar_debounce_300ms_and_gen_cancel() {
    let mut debouncer = FilterDebouncer::new();
    assert_eq!(LOG_FILTER_DEBOUNCE_MS, 300);

    // Five rapid keystrokes within 100ms coalesce into a single dispatched query.
    let mut last_gen = 0;
    for (step, ch) in ["f", "fi", "fix", "fix ", "fix!"].iter().enumerate() {
        let now = (step as u64) * 20;
        last_gen = debouncer.on_keystroke((*ch).to_owned(), now);
        assert_eq!(debouncer.poll_due(now), None);
    }
    assert_eq!(debouncer.generation(), last_gen);
    assert_eq!(debouncer.poll_due(379), None);
    let mut dispatched = Vec::new();
    if let Some(hit) = debouncer.poll_due(380) {
        dispatched.push(hit);
    }
    assert_eq!(dispatched, vec![(last_gen, "fix!".to_owned())]);
    assert_eq!(debouncer.poll_due(500), None);
}

#[test]
fn merged_ref_badges_and_overflow() {
    let raw = vec![
        "main".to_owned(),
        "origin/main".to_owned(),
        "release/v1".to_owned(),
        "tag: v1.0.0".to_owned(),
        "refs/kode-backup/reset-123".to_owned(),
    ];
    let summary = merge_commit_refs(&raw, None);
    assert_eq!(summary.overflow_count, 1);
    assert_eq!(summary.visible.len(), 3);
    assert_eq!(summary.visible[0].label, "origin & main");
    assert_eq!(summary.visible[0].kind, RefBadgeKind::LocalRemotePair);
    assert_eq!(summary.visible[1].label, "release/v1");
    assert_eq!(summary.visible[2].label, "+1");
    assert_eq!(summary.visible[2].kind, RefBadgeKind::Overflow);
    assert_eq!(summary.overflow_refs, vec!["tag: v1.0.0".to_owned()]);

    let with_head = vec![
        "HEAD -> main".to_owned(),
        "origin/main".to_owned(),
        "tag: v1.0.0".to_owned(),
    ];
    let head_summary = merge_commit_refs(&with_head, Some("main"));
    assert_eq!(head_summary.overflow_count, 0);
    assert_eq!(head_summary.visible[0].label, "HEAD · main");
    assert!(head_summary.visible[0].is_head);
    assert_eq!(head_summary.visible[1].label, "tag:v1.0.0");
}

#[test]
fn stream_log_nul_parser_and_args_preserve_pipes_and_exclude_backups() {
    let filter = GitLogFilter {
        query: "feat | fix".to_owned(),
        ..GitLogFilter::default()
    };
    let args = build_stream_log_args(0, 500, &filter);
    let rendered: Vec<String> = args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(rendered.contains(&"--decorate-refs-exclude=refs/kode-backup/*".to_owned()));
    assert!(rendered.contains(&"--grep=feat | fix".to_owned()));
    assert!(rendered.contains(&"--fixed-strings".to_owned()));

    let oid = "a".repeat(40);
    let parent = "b".repeat(40);
    let frame = format!(
        "{oid}\x1e{parent}\x1eAlice\x1ealice@kode.local\x1e1700000000\x1efix: keep | pipes & emoji\x1eHEAD -> main, origin/main\0"
    );
    let parsed = parse_stream_log_nul(frame.as_bytes(), ObjectFormat::Sha1)
        .unwrap_or_else(|e| panic!("parse failed: {e}"));
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].subject, "fix: keep | pipes & emoji");
    assert_eq!(parsed[0].date, "2023-11-14 22:13");
    assert_eq!(parsed[0].refs, vec!["HEAD -> main", "origin/main"]);
}

#[test]
fn interactive_rebase_plan_and_reset_backup() {
    let mut plan = RebasePlan {
        base_oid: "0".repeat(40),
        items: vec![
            RebasePlanItem {
                oid: "1".repeat(40),
                short_oid: "1111111".to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Drop,
                original_subject: "first".to_owned(),
                edited_message: None,
                pushed: true,
            },
            RebasePlanItem {
                oid: "2".repeat(40),
                short_oid: "2222222".to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Drop,
                original_subject: "second".to_owned(),
                edited_message: None,
                pushed: false,
            },
        ],
    };
    assert_eq!(plan.validate(), Err(RebaseError::AllCommitsDropped));
    assert_eq!(plan.pushed_count(), 1);

    plan.set_action(0, RebaseAction::Reword);
    plan.items[0].edited_message = Some("reworded first".to_owned());
    plan.set_action(1, RebaseAction::Squash);
    assert_eq!(plan.validate(), Ok(()));
    assert_eq!(
        plan.pending_messages(),
        vec!["reworded first".to_owned(), "reworded first".to_owned()]
    );
    assert_eq!(plan.move_item(1, -1), Some(0));
    assert_eq!(
        plan.validate(),
        Err(RebaseError::LeadingSquashOrFixup { index: 0 })
    );

    let temp = TempGitRepo::new("wp-e4-backup");
    temp.write("app.rs", "fn main() { println!(\"1\"); }\n");
    let c1 = temp.commit("commit one");
    temp.write("app.rs", "fn main() { println!(\"2\"); }\n");
    let c2 = temp.commit("commit two");
    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));

    assert!(!detect_rebase_paused(&repo));
    let backup = create_reset_backup_ref(&repo, 1_700_000_123_456)
        .unwrap_or_else(|e| panic!("backup ref failed: {e}"));
    assert_eq!(backup, "refs/kode-backup/reset-1700000123456");

    let reset_ok = Command::new("git")
        .arg("-C")
        .arg(&temp.dir)
        .args(["reset", "--hard", &c1])
        .status()
        .is_ok_and(|s| s.success());
    assert!(reset_ok);
    assert_eq!(temp.git(&["rev-parse", "HEAD"]), c1);
    assert_eq!(temp.git(&["rev-parse", &backup]), c2);

    // Verify stream pager + file/selection history on the real repository.
    let (streamed, has_more) = load_stream_page(&repo, 0, 50, &GitLogFilter::default())
        .unwrap_or_else(|e| panic!("stream failed: {e}"));
    assert!(!has_more);
    assert_eq!(streamed.len(), 1);

    let file_hist = load_file_history(&repo, "app.rs", true, 50)
        .unwrap_or_else(|e| panic!("file history failed: {e}"));
    assert_eq!(file_hist.len(), 1);

    let line_hist = load_selection_history(&repo, "app.rs", 1, 1, 50)
        .unwrap_or_else(|e| panic!("line history failed: {e}"));
    assert_eq!(line_hist.len(), 1);
}

#[test]
fn execute_interactive_rebase_rewrites_reword_squash_and_drop_on_real_repo() {
    let temp = TempGitRepo::new("wp-e4-rebase-exec");
    temp.write("base.txt", "base\n");
    let base = temp.commit("base");
    temp.write("a.txt", "a\n");
    let ca = temp.commit("commit-a");
    temp.write("b.txt", "b\n");
    let cb = temp.commit("commit-b");
    temp.write("c.txt", "c\n");
    let cc = temp.commit("commit-c");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let plan = RebasePlan {
        base_oid: base,
        items: vec![
            RebasePlanItem {
                oid: ca.clone(),
                short_oid: ca[..7].to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Reword,
                original_subject: "commit-a".to_owned(),
                edited_message: Some("combined-ab".to_owned()),
                pushed: false,
            },
            RebasePlanItem {
                oid: cb.clone(),
                short_oid: cb[..7].to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Squash,
                original_subject: "commit-b".to_owned(),
                edited_message: Some("combined-ab".to_owned()),
                pushed: false,
            },
            RebasePlanItem {
                oid: cc.clone(),
                short_oid: cc[..7].to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Drop,
                original_subject: "commit-c".to_owned(),
                edited_message: None,
                pushed: false,
            },
        ],
    };

    // Build tiny portable editor helpers in the temp repo parent dir (no bash/vim needed).
    let helper_dir = temp.dir.with_file_name(format!(
        "{}-helpers",
        temp.dir.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::create_dir_all(&helper_dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let seq_file = helper_dir.join("todo.txt");
    let msg_file = helper_dir.join("msg.txt");
    std::fs::write(&seq_file, plan.to_todo_script())
        .unwrap_or_else(|e| panic!("write todo failed: {e}"));
    std::fs::write(&msg_file, "combined-ab\n").unwrap_or_else(|e| panic!("write msg failed: {e}"));

    let seq_cmd = write_copy_editor_helper(&helper_dir, "seq_ed", &seq_file);
    let msg_cmd = write_copy_editor_helper(&helper_dir, "msg_ed", &msg_file);
    let outcome = execute_interactive_rebase(&repo, &plan, &seq_cmd, &msg_cmd)
        .unwrap_or_else(|e| panic!("rebase failed: {e}"));
    assert_eq!(outcome, RebaseOutcome::Completed);

    let subjects = temp.git(&["log", "--pretty=%s"]);
    let lines: Vec<&str> = subjects.lines().collect();
    assert_eq!(lines, vec!["combined-ab", "base"]);
    assert!(temp.dir.join("a.txt").exists());
    assert!(temp.dir.join("b.txt").exists());
    assert!(!temp.dir.join("c.txt").exists());
    let _ = std::fs::remove_dir_all(&helper_dir);
}

fn write_copy_editor_helper(
    dir: &std::path::Path,
    name: &str,
    src: &std::path::Path,
) -> String {
    #[cfg(windows)]
    {
        let script = dir.join(format!("{name}.cmd"));
        let body = format!("@copy /Y \"{}\" \"%~1\" >nul\r\n", src.display());
        std::fs::write(&script, body).unwrap_or_else(|e| panic!("write cmd failed: {e}"));
        format!("\"{}\"", script.to_string_lossy().replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join(format!("{name}.sh"));
        let body = format!("#!/bin/sh\ncp \"{}\" \"$1\"\n", src.display());
        std::fs::write(&script, body).unwrap_or_else(|e| panic!("write sh failed: {e}"));
        let mut perms = std::fs::metadata(&script)
            .unwrap_or_else(|e| panic!("meta failed: {e}"))
            .permissions();
        perms.set_mode(0o755);
        let _ = std::fs::set_permissions(&script, perms);
        format!("\"{}\"", script.display())
    }
}

#[test]
fn detect_rebase_paused_uses_git_dir_for_linked_worktree() {
    let temp = TempGitRepo::new("wp-e4-linked");
    temp.write("file.txt", "hello\n");
    temp.commit("init");
    let wt_dir = temp.dir.with_file_name(format!(
        "{}-wt",
        temp.dir.file_name().unwrap_or_default().to_string_lossy()
    ));
    let status = Command::new("git")
        .arg("-C")
        .arg(&temp.dir)
        .args(["worktree", "add", "-b", "wt-branch"])
        .arg(&wt_dir)
        .status()
        .is_ok_and(|s| s.success());
    assert!(status);
    let wt_repo = GitCliRepo::open(&wt_dir).unwrap_or_else(|e| panic!("open wt failed: {e}"));
    assert!(wt_repo.is_linked_worktree());
    assert!(!detect_rebase_paused(&wt_repo));

    let fake_rebase = wt_repo.git_dir().join("rebase-merge");
    std::fs::create_dir_all(&fake_rebase).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    assert!(detect_rebase_paused(&wt_repo));
    let _ = std::fs::remove_dir_all(&fake_rebase);
    let _ = Command::new("git")
        .arg("-C")
        .arg(&temp.dir)
        .args(["worktree", "remove", "--force"])
        .arg(&wt_dir)
        .status();
}
