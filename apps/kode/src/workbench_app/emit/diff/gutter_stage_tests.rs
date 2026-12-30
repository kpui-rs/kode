// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Tests for Side-by-Side center-gutter per-hunk staging checkboxes, contrast, and live git index ops.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_core::i18n::ArgValue;
use kode_git::{DiffCompareMode, DiffViewLayout, HunkId};
use kpui::prelude::{
    Color, HeadlessHost, LocalNodeKey, NodeKey, Px, SemanticRole, Size, Slot, WindowId,
};

use super::center_gutter::{format_hunk_stage_label, hunk_stage_checkbox_colors};
use super::panes::hunk_first_rows;
use crate::fixture::{WorkbenchSession, create_workbench_runtime};
use crate::workbench_app::emit::overlays::tooltip::{TooltipTargetId, tooltip_spec};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::impact::{ImpactSnapshot, classify_message_impact};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::theme::UiTheme;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    dir: PathBuf,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kode-w47-diff-stage-{label}-{}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self { dir };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.email", "test@example.com"]);
        repo.git(&["config", "user.name", "Test"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.dir.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent failed: {e}"));
        }
        fs::write(&full, text).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn commit(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", msg]);
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn new_session(root: &Path) -> WorkbenchSession<HeadlessHost> {
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    create_workbench_runtime(&WorkbenchSettings::new(), host, root, window)
        .unwrap_or_else(|e| panic!("session init failed: {e}"))
}

fn setup_two_hunk_repo(label: &str) -> (TempRepo, String, String) {
    let repo = TempRepo::new(label);
    let base: String = (1..=24).map(|i| format!("let line_{i} = {i};\n")).collect();
    repo.write("two_hunks.rs", &base);
    repo.commit("init two_hunks");
    let modified = base
        .replace("let line_2 = 2;\n", "let line_2 = 200; // HUNK_ONE\n")
        .replace("let line_22 = 22;\n", "let line_22 = 220; // HUNK_TWO\n");
    repo.write("two_hunks.rs", &modified);
    (repo, base, modified)
}

fn activate_bound_key(session: &mut WorkbenchSession<HeadlessHost>, target: NodeKey) -> bool {
    let scope = session.scopes.editor;
    let index = {
        let kernel = session.runtime.kernel();
        let Some(slots) = kernel.committed_scope_slots(scope) else {
            return false;
        };
        slots
            .iter()
            .position(|slot| slot.key == target && slot.binding != Slot::NONE_INDEX)
    };
    let Some(idx) = index else {
        return false;
    };
    session
        .activate_in(scope, idx)
        .unwrap_or_else(|e| panic!("slot activation failed for {target:?}: {e}"));
    true
}

fn slot_a11y(
    session: &WorkbenchSession<HeadlessHost>,
    target: NodeKey,
) -> Option<(SemanticRole, String)> {
    let scope = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(scope)?;
    let idx = slots.iter().position(|slot| slot.key == target)?;
    kernel
        .committed_a11y(scope, idx as u32)
        .map(|(role, name)| (role, name.to_owned()))
}

fn composite_over(fg: Color, alpha_u8: u8, bg: Color) -> Color {
    let a = f32::from(alpha_u8) / 255.0;
    let [fr, fg_c, fb, _] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let blend = |f: u8, b: u8| (f32::from(f) * a + f32::from(b) * (1.0 - a)).round() as u8;
    Color::from_rgba8_unpremultiplied(blend(fr, br), blend(fg_c, bg_c), blend(fb, bb), 255)
}

fn relative_luminance(c: Color) -> f32 {
    let [r, g, b, _] = c.to_rgba8_premul();
    let chan = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (l1, l2) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn worktree_and_staged_sbs_emit_checkbox_on_every_hunk_with_indexed_a11y() {
    let (repo, _base, _modified) = setup_two_hunk_repo("emit-all");
    for (mode, label_key, is_staged) in [
        (DiffCompareMode::IndexVsWorktree, "git-diff-stage-hunk-n", false),
        (DiffCompareMode::HeadVsIndex, "git-diff-unstage-hunk-n", true),
    ] {
        if is_staged {
            repo.git(&["add", "two_hunks.rs"]);
        }
        let mut session = new_session(&repo.dir);
        let hunk_rows = {
            let mut c = session.controller.borrow_mut();
            c.git_log_mut()
                .open_diff_path("two_hunks.rs", mode)
                .unwrap_or_else(|e| panic!("open diff failed: {e}"));
            c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
            c.sync_diff_active();
            let proj = c
                .git_log()
                .diff_projection()
                .unwrap_or_else(|| panic!("missing diff projection"));
            assert_eq!(proj.active_hunk, 0);
            let starts: Vec<(u64, HunkId, usize)> = hunk_first_rows(&proj.rows)
                .into_iter()
                .map(|(idx, (id, ord))| (proj.rows[idx].id().raw(), id, ord))
                .collect();
            assert_eq!(starts.len(), 2, "expected two distinct changed hunks");
            starts
        };
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild_frame failed: {e}"));

        let body = NodeKey::from_str("kode/diff/root").child(4).child(20);
        let kernel = session.runtime.kernel();
        for (row_id, hunk_id, ordinal) in hunk_rows {
            let cb_key = body.child(row_id).child(2).child(3);
            let ov = kernel
                .committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(cb_key))
                .unwrap_or_else(|| panic!("missing LocalOffset on hunk #{ordinal} checkbox"));
            assert!(ov.has_local_offset() && !ov.is_overlay());
            assert!((0.0..=108.0).contains(&ov.offset_x_px()));
            assert!((0.0..=22.0).contains(&ov.offset_y_px()));

            let expected = tr_args(label_key, &[("index", ArgValue::Int(ordinal as i64))]);
            let (role, name) = slot_a11y(&session, cb_key)
                .unwrap_or_else(|| panic!("missing a11y on hunk #{ordinal} checkbox"));
            assert_eq!(role, SemanticRole::CheckBox);
            assert_eq!(name, expected);
            assert_eq!(
                tooltip_spec(TooltipTargetId::DiffStageHunkCheckbox(hunk_id.raw())),
                ("git-diff-stage-hunk", None)
            );
        }
    }
    assert_eq!(format_hunk_stage_label(0, false), tr("git-diff-stage-hunk"));
    assert_eq!(format_hunk_stage_label(0, true), tr("git-diff-unstage-hunk"));
}

fn assert_no_stage_checkboxes(
    session: &mut WorkbenchSession<HeadlessHost>,
    row_ids: &[u64],
    label: &str,
) {
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild_frame failed: {e}"));
    let body = NodeKey::from_str("kode/diff/root").child(4).child(20);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_default();
    for &row_id in row_ids {
        let cb_key = body.child(row_id).child(2).child(3);
        assert!(
            !slots.iter().any(|slot| slot.key == cb_key),
            "{label} must never emit center-gutter stage checkbox"
        );
    }
}

#[test]
fn readonly_diff_modes_never_emit_gutter_stage_checkboxes() {
    let (repo, _base, modified) = setup_two_hunk_repo("readonly-modes");
    repo.write("two_hunks.rs", &modified);
    repo.commit("second commit");
    repo.write("two_hunks.rs", &modified.replace("let line_10 = 10;\n", "let line_10 = 100;\n"));

    let mut session = new_session(&repo.dir);
    let head = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut().refresh().unwrap_or_else(|e| panic!("refresh failed: {e}"));
        c.git_log().git_log_projection().commits[0].handle
    };
    for mode in [
        DiffCompareMode::HeadVsWorktree,
        DiffCompareMode::RefVsWorktree { git_ref: "HEAD~1".to_owned() },
    ] {
        let row_ids = {
            let mut c = session.controller.borrow_mut();
            c.git_log_mut()
                .open_diff_path("two_hunks.rs", mode.clone())
                .unwrap_or_else(|e| panic!("open diff {mode:?} failed: {e}"));
            c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
            c.sync_diff_active();
            let proj = c.git_log().diff_projection().unwrap_or_else(|| panic!("missing diff"));
            assert!(!proj.allows_stage && !proj.allows_revert);
            hunk_first_rows(&proj.rows).into_keys().map(|idx| proj.rows[idx].id().raw()).collect::<Vec<_>>()
        };
        assert!(!row_ids.is_empty());
        assert_no_stage_checkboxes(&mut session, &row_ids, &format!("read-only mode {mode:?}"));
    }
    let commit_row_ids = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut().select_commit(head).unwrap_or_else(|e| panic!("select commit failed: {e}"));
        c.git_log_mut().open_commit_file_by_index(0).unwrap_or_else(|e| panic!("open commit diff: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
        let proj = c.git_log().diff_projection().unwrap_or_else(|| panic!("missing diff"));
        assert!(proj.is_commit_diff && !proj.allows_revert);
        hunk_first_rows(&proj.rows).into_keys().map(|idx| proj.rows[idx].id().raw()).collect::<Vec<_>>()
    };
    assert_no_stage_checkboxes(&mut session, &commit_row_ids, "CommitVsParent");
}

#[test]
fn dark_and_light_stage_checkbox_contrast_passes_wcag_aa() {
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let (accent_fill, border_fg, check_fg) = hunk_stage_checkbox_colors(colors);
        let checked_ratio = contrast_ratio(check_fg, accent_fill);
        assert!(
            checked_ratio >= 4.5,
            "{theme:?} checked checkmark contrast must be >= 4.5:1, got {checked_ratio:.2}:1"
        );
        let surfaces = [
            ("card", colors.card),
            ("added_band", composite_over(colors.git_a, 34, colors.card)),
            ("removed_band", composite_over(colors.git_d, 34, colors.card)),
            ("modified_band", composite_over(colors.git_m, 28, colors.card)),
        ];
        for (name, bg) in surfaces {
            let ratio = contrast_ratio(border_fg, bg);
            assert!(
                ratio >= 4.5,
                "{theme:?} unchecked checkbox border contrast on {name} must be >= 4.5:1, got {ratio:.2}:1"
            );
        }
    }
}

fn open_sbs_and_get_second_hunk(
    session: &mut WorkbenchSession<HeadlessHost>,
    mode: DiffCompareMode,
) -> (u64, HunkId) {
    let pair = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("two_hunks.rs", mode)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        let starts: Vec<(usize, HunkId, usize)> = hunk_first_rows(&proj.rows)
            .into_iter()
            .map(|(idx, (id, ord))| (idx, id, ord))
            .collect();
        assert_eq!(starts.len(), 2);
        let (r2, id2, ord2) = starts[1];
        assert_eq!(ord2, 2);
        (proj.rows[r2].id().raw(), id2)
    };
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild_frame failed: {e}"));
    pair
}

fn assert_console_has_exit_zero(session: &WorkbenchSession<HeadlessHost>, cmd_label: &str) {
    let c = session.controller.borrow();
    let proj = c.git_log().diff_projection().unwrap_or_else(|| panic!("missing refreshed diff"));
    assert_eq!(proj.hunk_count, 1, "expected only hunk #1 to remain");
    assert!(
        c.git_log()
            .git_log_projection()
            .console_entries
            .iter()
            .any(|entry| entry.command_label == cmd_label && entry.exit_code == Some(0)),
        "expected console record for {cmd_label}"
    );
}

#[test]
fn clicking_second_hunk_checkbox_stages_and_unstages_only_that_hunk() {
    let (repo, _base, _modified) = setup_two_hunk_repo("stage-unstage-hunk2");
    let mut session = new_session(&repo.dir);
    let body = NodeKey::from_str("kode/diff/root").child(4).child(20);

    let (hunk2_row_id, hunk2_id) =
        open_sbs_and_get_second_hunk(&mut session, DiffCompareMode::IndexVsWorktree);
    let state_view =
        WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    let snap = ImpactSnapshot::capture(&state_view);
    let mask = classify_message_impact(&WorkbenchMsg::DiffStageHunk(hunk2_id.raw()), &snap, &snap);
    assert!(mask.contains(RegionMask::EDITOR));
    assert!(mask.contains(RegionMask::TOPBAR));
    assert!(mask.contains(RegionMask::LEFT));

    let cb_key = body.child(hunk2_row_id).child(2).child(3);
    assert!(activate_bound_key(&mut session, cb_key), "expected bound checkbox on hunk #2");

    let (cached, unstaged) = (repo.git(&["diff", "--cached"]), repo.git(&["diff"]));
    assert!(cached.contains("HUNK_TWO") && !cached.contains("HUNK_ONE"));
    assert!(unstaged.contains("HUNK_ONE") && !unstaged.contains("HUNK_TWO"));
    assert_console_has_exit_zero(&session, "git stage hunk");
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    assert_eq!(toasts.first().map(|t| t.severity), Some(ToastSeverity::Success));

    // Stage everything and switch to HeadVsIndex; clicking hunk #2's checkbox must unstage ONLY #2.
    repo.git(&["add", "two_hunks.rs"]);
    let (staged_hunk2_row_id, _) =
        open_sbs_and_get_second_hunk(&mut session, DiffCompareMode::HeadVsIndex);
    let unstage_cb = body.child(staged_hunk2_row_id).child(2).child(3);
    assert!(activate_bound_key(&mut session, unstage_cb), "expected bound unstage checkbox");

    let (cached_after, unstaged_after) = (repo.git(&["diff", "--cached"]), repo.git(&["diff"]));
    assert!(cached_after.contains("HUNK_ONE") && !cached_after.contains("HUNK_TWO"));
    assert!(unstaged_after.contains("HUNK_TWO") && !unstaged_after.contains("HUNK_ONE"));
    assert_console_has_exit_zero(&session, "git unstage hunk");
}
