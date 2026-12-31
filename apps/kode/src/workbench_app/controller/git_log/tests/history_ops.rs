// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 13 live-workflow regression test for branch checkout -> diff Stage Hunk -> Revert Hunk.

use std::time::Instant;

use kode_git::DiffCompareMode;
use kpui::prelude::NodeKey;

use super::r2::activate_key;
use super::{TempRepo, new_session};

#[test]
fn branch_switch_then_toolbar_stage_and_revert_two_hunks_on_real_repo() {
    let temp = TempRepo::new("w13-two-hunks");
    temp.write("src/main.rs", "pub mod two_hunks;\nfn main() {}\n");
    let mut base_lines = vec![
        "pub fn top_hunk() -> i32 {".to_owned(),
        "    let v = 1;".to_owned(),
        "    v".to_owned(),
        "}".to_owned(),
    ];
    for i in 5..=26 {
        base_lines.push(format!("pub const PAD_{i}: i32 = {i};"));
    }
    base_lines.extend([
        "pub fn bottom_hunk() -> i32 {".to_owned(),
        "    let w = 10;".to_owned(),
        "    w".to_owned(),
        "}".to_owned(),
    ]);
    let base_text = format!("{}\n", base_lines.join("\n"));
    temp.write("src/two_hunks.rs", &base_text);
    temp.commit("chore: init wave13 two_hunks fixture");

    // Create two separated unstaged hunks matching wave11_workflows_probe.ps1.
    let mut mod_lines = base_lines;
    mod_lines[1] = "    let v = 999; // HUNK1_MOD".to_owned();
    let len = mod_lines.len();
    mod_lines[len - 3] = "    let w = 888; // HUNK2_MOD".to_owned();
    temp.write("src/two_hunks.rs", &format!("{}\n", mod_lines.join("\n")));

    // Mirror branch switch before opening the diff viewer.
    temp.git(&["checkout", "-b", "feat/w13-live-branch"]);
    temp.git(&["checkout", "main"]);
    assert_eq!(temp.git(&["branch", "--show-current"]).trim(), "main");

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("src/two_hunks.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
        assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(2));
        assert_eq!(c.git_log().diff_projection().map(|d| d.active_hunk), Some(0));
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let t_stage = Instant::now();
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/stage_hunk")
    ));
    let stage_ms = t_stage.elapsed().as_millis();
    let cached = temp.git(&["diff", "--cached", "--", "src/two_hunks.rs"]);
    assert!(
        cached.contains("HUNK1_MOD"),
        "Stage Hunk must stage hunk 1 (elapsed {stage_ms}ms), got cached:\n{cached}"
    );
    assert!(
        !cached.contains("HUNK2_MOD"),
        "Stage Hunk must leave hunk 2 unstaged, got cached:\n{cached}"
    );

    let t_revert = Instant::now();
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/revert_hunk")
    ));
    let revert_ms = t_revert.elapsed().as_millis();
    let disk_text = std::fs::read_to_string(temp.dir.join("src/two_hunks.rs"))
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    assert!(
        disk_text.contains("HUNK1_MOD"),
        "Revert Hunk must preserve staged hunk 1 (elapsed {revert_ms}ms)"
    );
    assert!(
        !disk_text.contains("HUNK2_MOD"),
        "Revert Hunk must revert hunk 2 on disk (elapsed {revert_ms}ms)"
    );
    // Keep a generous ceiling so parallel workspace test load never flakes while catching hangs.
    assert!(
        stage_ms < 30_000 && revert_ms < 30_000,
        "hunk ops unexpectedly slow: stage_ms={stage_ms} revert_ms={revert_ms}"
    );
}
