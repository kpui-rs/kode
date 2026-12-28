// @author kongweiguang
#![deny(unsafe_code)]

//! Async git snapshot/diff fencing, coalesced-rerun wake, and staged-count regression tests.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_git::{GitCliRepo, RepoId, SharedGitService, resolve_git_dirs};

use super::porcelain::AsyncGitSnapshot;
use super::{CommitMetadata, GitPanel, GitRefreshTicket};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Disposable real Git repository exercising the async panel against live porcelain output.
struct TempRepo {
    root: PathBuf,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "kode-async-{label}-{}-{id}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir {root:?}: {e}"));
        let repo = Self { root };
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.name", "Kode Async Test"]);
        repo.git(&["config", "user.email", "async@example.invalid"]);
        repo.write("a.txt", b"alpha\n");
        repo.write("b.txt", b"beta\n");
        repo.git(&["add", "--", "."]);
        repo.git(&["commit", "-q", "-m", "baseline"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        std::fs::write(self.root.join(rel), bytes).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn service(&self) -> Arc<SharedGitService> {
        let dirs = resolve_git_dirs(&self.root).unwrap_or_else(|e| panic!("dirs: {e}"));
        Arc::new(SharedGitService::new(RepoId::new(1), dirs))
    }

    fn panel(&self) -> GitPanel {
        let service = self.service();
        let repo = GitCliRepo::open(&self.root).ok();
        let mut panel = GitPanel::new_lazy(self.root.clone(), Some(Arc::clone(&service)));
        panel.set_repo_and_service(repo, Some(service));
        panel
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn coalesced_rerun_preserves_wake_and_fires_once_per_run() {
    let repo = TempRepo::new("coalesce");
    let mut panel = repo.panel();
    let first = Arc::new(AtomicUsize::new(0));
    let rerun = Arc::new(AtomicUsize::new(0));
    let first_cb = Arc::clone(&first);
    let rerun_cb = Arc::clone(&rerun);

    // First request holds the single-flight slot and spawns a worker.
    panel.request_async_refresh(move || {
        first_cb.fetch_add(1, Ordering::SeqCst);
    });
    // Second overlapping request must coalesce into exactly one rerun (slot still held).
    panel.request_async_refresh(move || {
        rerun_cb.fetch_add(1, Ordering::SeqCst);
    });

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        panel.poll_async_refresh();
        if first.load(Ordering::SeqCst) >= 1 && rerun.load(Ordering::SeqCst) >= 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "coalesced rerun must complete (first={}, rerun={})",
            first.load(Ordering::SeqCst),
            rerun.load(Ordering::SeqCst)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        rerun.load(Ordering::SeqCst) >= 1,
        "the rerun must fire the retained real wake callback (bug: empty callback dropped it)"
    );
}

#[test]
fn stale_repo_and_ticket_results_are_discarded() {
    let repo = TempRepo::new("stale");
    let mut panel = repo.panel();
    panel.refresh().unwrap_or_else(|e| panic!("refresh: {e}"));
    let live_branch = panel.branch().to_owned();
    let live_root = panel.repo_root_dir().to_path_buf();

    // Result from a *previous* project root must be discarded even with the latest ticket.
    let (tx, rx) = std::sync::mpsc::channel();
    panel.latest_ticket = 5;
    let _ = tx.send(Ok(AsyncGitSnapshot {
        ticket: GitRefreshTicket(5),
        repo_root: PathBuf::from("Z:/some-other-project"),
        branch: "stale-branch".to_owned(),
        changed_files: Vec::new(),
        metadata: CommitMetadata::default(),
    }));
    panel.pending_status = Some(rx);
    assert!(!panel.poll_async_refresh());
    assert_eq!(
        panel.branch(),
        live_branch,
        "stale repo result must not apply"
    );

    // Stale ticket from the *same* root must also be discarded.
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(Ok(AsyncGitSnapshot {
        ticket: GitRefreshTicket(2),
        repo_root: live_root,
        branch: "old-ticket".to_owned(),
        changed_files: Vec::new(),
        metadata: CommitMetadata::default(),
    }));
    panel.pending_status = Some(rx);
    assert!(!panel.poll_async_refresh());
    assert_eq!(
        panel.branch(),
        live_branch,
        "stale ticket result must not apply"
    );
}

#[test]
fn staged_entry_count_counts_only_staged_paths() {
    let repo = TempRepo::new("staged-count");
    let mut panel = repo.panel();
    repo.write("a.txt", b"alpha-changed\n");
    repo.write("b.txt", b"beta-changed\n");
    repo.git(&["add", "--", "a.txt"]);
    panel.refresh().unwrap_or_else(|e| panic!("refresh: {e}"));

    assert_eq!(
        panel.commit_entries().len(),
        2,
        "both changed paths are listed"
    );
    assert_eq!(
        panel.staged_entry_count(),
        1,
        "only the staged path counts toward Commit (N)"
    );
}
