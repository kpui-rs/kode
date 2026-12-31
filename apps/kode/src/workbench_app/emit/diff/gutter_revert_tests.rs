// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Tests for Side-by-Side center-gutter `>>` per-hunk revert arrows, contrast, and live revert.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::i18n::ArgValue;
use kode_core::WorkbenchSettings;
use kode_git::{DiffCompareMode, DiffViewLayout, HunkId};
use kpui::prelude::{Color, HeadlessHost, LocalNodeKey, NodeKey, Px, SemanticRole, Size, Slot, WindowId};

use super::center_gutter::{format_hunk_revert_label, hunk_arrow_color};
use super::panes::hunk_first_rows;
use crate::fixture::{WorkbenchSession, create_workbench_runtime};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::impact::{ImpactSnapshot, classify_message_impact};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::services::notifications::ToastSeverity;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    dir: PathBuf,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kode-w45-diff-arrows-{label}-{}-{}",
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

fn slot_a11y(session: &WorkbenchSession<HeadlessHost>, target: NodeKey) -> Option<(SemanticRole, String)> {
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
fn worktree_sbs_emits_revert_arrow_on_every_hunk_with_indexed_a11y_and_local_offset() {
    let (repo, _base, _modified) = setup_two_hunk_repo("emit-all");
    let mut session = new_session(&repo.dir);
    let hunk_rows = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("two_hunks.rs", DiffCompareMode::IndexVsWorktree)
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
            .map(|(row_idx, (hunk_id, ord))| (proj.rows[row_idx].id().raw(), hunk_id, ord))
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
    for (row_id, _hunk_id, ordinal) in hunk_rows {
        let btn_key = body.child(row_id).child(2).child(2);
        let ov = kernel
            .committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(btn_key))
            .unwrap_or_else(|| panic!("missing LocalOffset on hunk #{ordinal} revert arrow"));
        assert!(ov.has_local_offset() && !ov.is_overlay());
        assert!((0.0..=108.0).contains(&ov.offset_x_px()));
        assert!((0.0..=22.0).contains(&ov.offset_y_px()));

        let expected_name = tr_args(
            "git-diff-revert-hunk-n",
            &[("index", ArgValue::Int(ordinal as i64))],
        );
        let (role, name) = slot_a11y(&session, btn_key)
            .unwrap_or_else(|| panic!("missing a11y on hunk #{ordinal} revert arrow"));
        assert_eq!(role, SemanticRole::Button);
        assert_eq!(name, expected_name);
    }
    assert_eq!(format_hunk_revert_label(0, false), tr("git-diff-revert-hunk"));
    assert_eq!(format_hunk_revert_label(0, true), tr("git-diff-unstage-hunk"));
}

#[test]
fn readonly_commit_diff_never_emits_gutter_revert_arrows() {
    let (repo, _base, modified) = setup_two_hunk_repo("readonly-commit");
    repo.write("two_hunks.rs", &modified);
    repo.commit("second commit");

    let mut session = new_session(&repo.dir);
    let hunk_row_ids = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .refresh()
            .unwrap_or_else(|e| panic!("refresh failed: {e}"));
        let head = c.git_log().git_log_projection().commits[0].handle;
        c.git_log_mut()
            .select_commit(head)
            .unwrap_or_else(|e| panic!("select commit failed: {e}"));
        c.git_log_mut()
            .open_commit_file_by_index(0)
            .unwrap_or_else(|e| panic!("open commit diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        assert!(proj.is_commit_diff && !proj.allows_revert);
        hunk_first_rows(&proj.rows)
            .into_keys()
            .map(|row_idx| proj.rows[row_idx].id().raw())
            .collect::<Vec<_>>()
    };
    assert_eq!(hunk_row_ids.len(), 2);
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
    for row_id in hunk_row_ids {
        let btn_key = body.child(row_id).child(2).child(2);
        assert!(
            !slots.iter().any(|slot| slot.key == btn_key),
            "read-only commit diff must never emit center-gutter >> revert arrow"
        );
    }
}

#[test]
fn dark_and_light_gutter_arrow_contrast_passes_wcag_aa() {
    let presets = std::iter::once(crate::theme::KodeThemeId::KodeDark)
        .chain(crate::theme::KodeThemeId::for_polarity(false));
    for preset in presets {
        let colors = crate::workbench_app::theme::theme_colors_for_preset(preset);
        let fg = hunk_arrow_color(colors);
        let surfaces = [
            ("card", colors.card),
            ("added_band", composite_over(colors.git_a, 34, colors.card)),
            ("removed_band", composite_over(colors.git_d, 34, colors.card)),
            ("modified_band", composite_over(colors.git_m, 28, colors.card)),
        ];
        for (name, bg) in surfaces {
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 4.5,
                "{preset:?} >> chevron contrast on {name} must be >= 4.5:1, got {ratio:.2}:1"
            );
        }
    }
}

#[test]
fn clicking_second_hunk_revert_arrow_reverts_only_second_hunk_reloads_buffer_and_toasts() {
    let (repo, _base, _modified) = setup_two_hunk_repo("click-hunk2");
    let mut session = new_session(&repo.dir);
    let (hunk2_row_id, hunk2_id, seq_before) = {
        let mut c = session.controller.borrow_mut();
        c.open_file("two_hunks.rs")
            .unwrap_or_else(|e| panic!("open tab failed: {e}"));
        c.git_log_mut()
            .open_diff_path("two_hunks.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        let starts: Vec<(usize, HunkId, usize)> = hunk_first_rows(&proj.rows)
            .into_iter()
            .map(|(row_idx, (hunk_id, ord))| (row_idx, hunk_id, ord))
            .collect();
        assert_eq!(starts.len(), 2);
        let (r2, id2, ord2) = starts[1];
        assert_eq!(ord2, 2);
        (proj.rows[r2].id().raw(), id2, c.git_log().version_stamp().2)
    };
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild_frame failed: {e}"));

    // Verify REGION_EDITOR invalidation mask directly on DiffRevertHunk.
    let state_view = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    let snap = ImpactSnapshot::capture(&state_view);
    let mask = classify_message_impact(&WorkbenchMsg::DiffRevertHunk(hunk2_id.raw()), &snap, &snap);
    assert!(
        mask.contains(RegionMask::EDITOR),
        "DiffRevertHunk must invalidate REGION_EDITOR immediately"
    );

    let btn_key = NodeKey::from_str("kode/diff/root")
        .child(4)
        .child(20)
        .child(hunk2_row_id)
        .child(2)
        .child(2);
    assert!(
        activate_bound_key(&mut session, btn_key),
        "expected clickable bound >> revert button on hunk #2"
    );

    let disk = fs::read_to_string(repo.dir.join("two_hunks.rs"))
        .unwrap_or_else(|e| panic!("read disk failed: {e}"));
    assert!(disk.contains("HUNK_ONE"), "hunk #1 must stay intact on disk");
    assert!(!disk.contains("HUNK_TWO"), "hunk #2 must be reverted on disk");

    let (buf_text, seq_after, hunk_count_after) = {
        let c = session.controller.borrow();
        let text = c
            .active_document_snapshot()
            .map(|(t, _)| t)
            .unwrap_or_default();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing refreshed diff projection"));
        (text, c.git_log().version_stamp().2, proj.hunk_count)
    };
    assert!(buf_text.contains("HUNK_ONE"));
    assert!(!buf_text.contains("HUNK_TWO"), "open editor tab must reload reverted hunk");
    assert!(seq_after > seq_before, "diff snapshot sequence must advance after revert");
    assert_eq!(hunk_count_after, 1, "only hunk #1 should remain in refreshed diff");

    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    let toast = toasts
        .first()
        .unwrap_or_else(|| panic!("expected Success toast after reverting hunk #2"));
    assert_eq!(toast.severity, ToastSeverity::Success);
}

#[test]
fn dirty_open_tab_rejects_gutter_revert_with_error_toast() {
    let (repo, _base, _modified) = setup_two_hunk_repo("dirty-guard");
    let mut session = new_session(&repo.dir);
    let hunk2_id = {
        let mut c = session.controller.borrow_mut();
        c.open_file("two_hunks.rs")
            .unwrap_or_else(|e| panic!("open tab failed: {e}"));
        c.insert_text_at_cursor("// unsaved\n")
            .unwrap_or_else(|e| panic!("dirty edit failed: {e}"));
        c.git_log_mut()
            .open_diff_path("two_hunks.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        hunk_first_rows(&proj.rows)
            .into_values()
            .nth(1)
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("missing hunk #2"))
    };

    session
        .dispatch_message(WorkbenchMsg::DiffRevertHunk(hunk2_id.raw()))
        .unwrap_or_else(|e| panic!("dispatch failed unexpectedly: {e}"));
    let disk = fs::read_to_string(repo.dir.join("two_hunks.rs"))
        .unwrap_or_else(|e| panic!("read disk failed: {e}"));
    assert!(disk.contains("HUNK_TWO"), "disk must remain unchanged after rejected revert");

    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    let toast = toasts
        .first()
        .unwrap_or_else(|| panic!("expected Error toast on rejected revert"));
    assert_eq!(toast.severity, ToastSeverity::Error);
    assert!(
        toast.body.contains("unsaved changes") || toast.title.contains("unsaved changes"),
        "expected unsaved-changes guard message, got title={:?} body={:?}",
        toast.title,
        toast.body
    );
}
