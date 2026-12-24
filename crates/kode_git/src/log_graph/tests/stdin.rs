// @author kongweiguang

//! Regression test verifying `git log --stdin` handles pinned tip sets exceeding Windows argv limits.

use std::collections::BTreeSet;
use std::io::Write;
use std::process::{Command, Stdio};

use super::TempGitRepo;
use crate::git::GitCliRepo;
use crate::log_graph::{GitLogFilter, GraphPaginator};

#[test]
fn graph_paginator_handles_over_900_pinned_tip_oids_via_stdin() {
    let temp = TempGitRepo::new("many-tips-stdin");
    let count = 905_usize;
    let mut stream = String::with_capacity(count * 128);
    for i in 0..count {
        let msg = format!("tip commit {i:04}\n");
        let content = format!("tip {i}\n");
        stream.push_str(&format!(
            "commit refs/heads/tip-{i:04}\nmark :{}\ncommitter Alice <alice@kode.local> {} +0000\ndata {}\n{msg}M 100644 inline f.txt\ndata {}\n{content}\n",
            i + 1,
            1_700_000_000 + i as i64,
            msg.len(),
            content.len()
        ));
    }

    let mut child = Command::new("git")
        .arg("-C")
        .arg(&temp.dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn git fast-import failed: {e}"));
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stream.as_bytes())
            .unwrap_or_else(|e| panic!("write fast-import failed: {e}"));
    }
    let output = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("wait fast-import failed: {e}"));
    assert!(
        output.status.success(),
        "git fast-import failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut paginator = GraphPaginator::new(GitLogFilter::default(), 30);
    let p1 = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 1 with >=900 pinned tips failed: {e}"));
    assert_eq!(p1, 30);
    assert!(
        paginator
            .pinned_tips
            .as_ref()
            .is_some_and(|t| t.len() >= 900),
        "expected >= 900 distinct pinned tips sent over stdin"
    );
    let p2 = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 2 with >=900 pinned tips failed: {e}"));
    assert_eq!(p2, 30);
    let unique: BTreeSet<&str> = paginator.commits().iter().map(|c| c.oid.as_str()).collect();
    assert_eq!(unique.len(), 60);
}
