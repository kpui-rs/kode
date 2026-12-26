// @author kongweiguang
#![deny(unsafe_code)]
#![allow(deprecated, reason = "These tests retain coverage for the Wave 1B-App compatibility API")]

//! Wave E / WP-E1 unit tests covering `git/01` engine, trust gate, redaction, watcher, and worktrees.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::askpass::{AskpassBridge, AskpassSecret};
use crate::git::RepoId;
use crate::log_graph::{DEFAULT_CONSOLE_CAPACITY, GitConsoleLog};
use crate::multi_repo::{MultiRepoRegistry, resolve_git_dirs};
use crate::redact::redact_text;
use crate::service::{
    INDEX_LOCK_BACKOFF_MS, IndexLockCheck, STALE_INDEX_LOCK_SECS, SharedGitService,
    inspect_index_lock_at, retry_on_index_lock,
};
use crate::trust::{RepoTrustState, audit_config_str, safe_readonly_git_args};
use crate::watcher::{LOG_RELOAD_COALESCE_MS, STATUS_RECHECK_MS, WATCH_COALESCE_MS, WatchCoalescer, WatcherHealth};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kode-wpe1-{label}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn single_flight_and_gen_cancel() {
    let tmp = TempDir::new("singleflight");
    let git_dir = tmp.0.join(".git");
    fs::create_dir_all(&git_dir).unwrap_or_else(|e| panic!("{e}"));
    let dirs = resolve_git_dirs(&tmp.0).unwrap_or_else(|e| panic!("{e}"));
    let svc = SharedGitService::new(RepoId::new(1), dirs);

    let first = svc.begin_status_read();
    assert!(first.is_some());
    for _ in 0..50 {
        assert!(svc.begin_status_read().is_none());
    }
    // Coalesced rerun must trigger once after in-flight finishes.
    assert!(svc.finish_status_read());
    assert!(svc.begin_status_read().is_some());
    assert!(!svc.finish_status_read());

    let (g1, t1) = svc.begin_heavy_read();
    let (g2, t2) = svc.begin_heavy_read();
    assert!(t1.is_cancelled());
    assert!(!t2.is_cancelled());
    assert!(!svc.is_current_heavy_gen(g1));
    assert!(svc.is_current_heavy_gen(g2));
}

#[test]
fn index_lock_retry_and_stale_prompt_with_linked_worktree() {
    let tmp = TempDir::new("worktree");
    let main_git = tmp.0.join("main/.git");
    let wt_root = tmp.0.join("wt");
    let wt_git = main_git.join("worktrees/wt");
    fs::create_dir_all(&wt_git).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(&wt_root).unwrap_or_else(|e| panic!("{e}"));
    fs::write(wt_git.join("commondir"), "../..\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        wt_root.join(".git"),
        format!("gitdir: {}\n", wt_git.display()),
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let resolved = resolve_git_dirs(&wt_root).unwrap_or_else(|e| panic!("{e}"));
    assert!(resolved.is_linked_worktree);
    assert_ne!(resolved.git_dir, resolved.common_dir);

    let mut reg = MultiRepoRegistry::default();
    reg.register(resolved.clone());
    assert_eq!(reg.common_repo_count(), 1);
    assert_eq!(reg.worktrees_for_common_dir(&resolved.common_dir).len(), 1);

    let lock = resolved.git_dir.join("index.lock");
    fs::write(&lock, "").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        inspect_index_lock_at(&resolved.git_dir, SystemTime::now()),
        IndexLockCheck::Active
    );
    let future = SystemTime::now() + Duration::from_secs(STALE_INDEX_LOCK_SECS + 5);
    assert!(matches!(
        inspect_index_lock_at(&resolved.git_dir, future),
        IndexLockCheck::StalePrompt { .. }
    ));

    let mut sleeps = Vec::new();
    let mut attempts = 0_usize;
    let res = retry_on_index_lock(
        || {
            attempts += 1;
            if attempts < 5 {
                Err(format!(
                    "fatal: Unable to create '{}': File exists.",
                    lock.display()
                ))
            } else {
                Ok("committed")
            }
        },
        |d| sleeps.push(d.as_millis() as u64),
    );
    assert_eq!(res.unwrap_or_default(), "committed");
    assert_eq!(sleeps, INDEX_LOCK_BACKOFF_MS.to_vec());
}

#[test]
fn trust_gate_blocks_dangerous_config() {
    let cfg = r#"
[core]
    fsmonitor = scripts/evil.sh
    hooksPath = .githooks
    sshCommand = ssh -o ProxyCommand=bad
[filter "evil"]
    clean = curl evil
[alias]
    boom = !rm -rf /
"#;
    let state = audit_config_str(cfg);
    assert!(state.requires_safe_isolation());
    assert!(matches!(state, RepoTrustState::Untrusted { .. }));
    assert_eq!(state.findings().len(), 5);

    let safe = safe_readonly_git_args(std::path::Path::new("/empty"));
    assert!(safe.iter().any(|a| a == "core.fsmonitor=false"));
    assert!(safe.iter().any(|a| a == "core.pager=cat"));

    let clean = "[core]\n    autocrlf = false\n    fsmonitor = false\n";
    assert_eq!(audit_config_str(clean), RepoTrustState::Trusted);
}

#[test]
fn console_redaction_and_ring_2000() {
    assert_eq!(DEFAULT_CONSOLE_CAPACITY, 2_000);
    let mut log = GitConsoleLog::default();
    for i in 0..2_500_u64 {
        log.record(
            i,
            "kode",
            "git push https://user:secret_tok@example.com/a.git",
            5,
            Some(0),
            "Authorization: Bearer ghp_1234567890abcdef --password=hunter2",
        );
    }
    assert_eq!(log.len(), 2_000);
    for entry in log.entries() {
        assert!(!entry.command_label.contains("secret_tok"));
        assert!(!entry.stderr_redacted.contains("ghp_1234567890abcdef"));
        assert!(!entry.stderr_redacted.contains("hunter2"));
    }
    assert_eq!(log.window_newest_first(0, 50).len(), 50);
    assert_eq!(log.window_newest_first(1950, 100).len(), 50);
    let scrubbed = redact_text("token=abc123 glpat-xyz987654");
    assert!(!scrubbed.contains("abc123"));
    assert!(!scrubbed.contains("xyz987654"));
}

#[test]
fn askpass_token_single_use_and_watcher_cadence() {
    let bridge = AskpassBridge::new();
    bridge.register_token("tok-1".to_owned());
    assert!(bridge.consume_token("tok-1"));
    assert!(!bridge.consume_token("tok-1"));
    let secret = AskpassSecret::from_string("supersecret".to_owned());
    assert!(!secret.is_empty());
    assert!(!format!("{secret:?}").contains("supersecret"));
    drop(secret);

    let mut watcher = WatchCoalescer::new(true);
    let t0 = Instant::now();
    // Healthy watcher with no events emits zero polling wakeups.
    assert!(!watcher.poll_due(t0 + Duration::from_secs(60)).refresh_status);
    watcher.notify_change(t0, true);
    assert!(!watcher.poll_due(t0 + Duration::from_millis(LOG_RELOAD_COALESCE_MS - 1)).reload_log);
    assert!(watcher.poll_due(t0 + Duration::from_millis(LOG_RELOAD_COALESCE_MS)).reload_log);
    assert!(!watcher.poll_due(t0 + Duration::from_millis(WATCH_COALESCE_MS - 1)).refresh_status);
    assert!(watcher.poll_due(t0 + Duration::from_millis(WATCH_COALESCE_MS)).refresh_status);

    watcher.set_watcher_health_for_test();
    assert!(
        watcher
            .poll_due(t0 + Duration::from_millis(WATCH_COALESCE_MS + STATUS_RECHECK_MS))
            .refresh_status
    );
    watcher.set_enabled(false);
    watcher.notify_change(t0, true);
    assert!(!watcher.poll_due(t0 + Duration::from_secs(60)).refresh_status);
}

trait WatcherTestExt {
    fn set_watcher_health_for_test(&mut self);
}

impl WatcherTestExt for WatchCoalescer {
    fn set_watcher_health_for_test(&mut self) {
        self.set_health(WatcherHealth::Degraded {
            reason: "overflow".to_owned(),
        });
    }
}

#[test]
fn resolve_git_dirs_in_ancestors_finds_enclosing_repo_root() {
    let tmp = TempDir::new("ancestors");
    let repo_root = tmp.0.join("repo");
    let nested = repo_root.join("crates/app/src");
    fs::create_dir_all(repo_root.join(".git")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(&nested).unwrap_or_else(|e| panic!("{e}"));

    let resolved = crate::resolve_git_dirs_in_ancestors(&nested).unwrap_or_else(|e| panic!("{e}"));
    let expected_root = fs::canonicalize(&repo_root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(resolved.worktree_root, expected_root);
    assert!(!resolved.is_linked_worktree);
}
