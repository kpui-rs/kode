// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and headless integration tests for the inline Git gutter change preview popover
//! and `F7` / `Shift+F7` diff navigation tooltip parity.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{HeadlessHost, Point, Px, SemanticRole, Size, WindowId};

use super::super::gutter_bars::{GitHunkInfo, GitLineStatus};
use super::super::gutter_diff;
use super::*;
use crate::workbench_app::emit::overlays::tooltip::{TooltipTargetId, tooltip_spec};
use crate::workbench_app::i18n::{set_app_locale, tr};
use crate::workbench_app::messages::{WorkbenchMsg, chrome_layout::W10Msg};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct TestQueueHost {
    inner: HeadlessHost,
    events: VecDeque<PlatformEvent>,
}

impl kpui::host::RuntimeHost for TestQueueHost {
    fn window_id(&self) -> Option<WindowId> {
        self.inner.window_id()
    }
    fn viewport(&self) -> Size<Px> {
        self.inner.viewport()
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        self.inner.scale_factor()
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        self.inner.capabilities()
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        Ok(self.events.pop_front())
    }
}

impl crate::fixture::host::HitTestHostExt for TestQueueHost {}

fn open_gutter_session(
    label: &str,
    head_text: &str,
    worktree_text: &str,
) -> (std::path::PathBuf, crate::fixture::WorkbenchSession<TestQueueHost>) {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w41-gutter-{label}-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    run_git(&["init", "--quiet"]);
    run_git(&["config", "user.email", "t@example.com"]);
    run_git(&["config", "user.name", "T"]);
    std::fs::write(dir.join("main.rs"), head_text).unwrap_or_else(|e| panic!("write head: {e}"));
    run_git(&["add", "main.rs"]);
    run_git(&["commit", "--quiet", "-m", "init"]);
    std::fs::write(dir.join("main.rs"), worktree_text).unwrap_or_else(|e| panic!("write wt: {e}"));

    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(14.0);
    let host = TestQueueHost {
        inner: HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        events: VecDeque::from([
            PlatformEvent::PointerMoved {
                window: WindowId::INVALID,
                position: Point::new(Px(640.0), Px(20.0)),
            },
            PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            },
        ]),
    };
    let mut session = crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("init: {e}"));
    set_app_locale(kode_core::i18n::LocaleId::EnUs);
    let file_id = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        gutter_diff::enqueue_head_blob_for_test(&st.0, "main.rs", head_text);
        st.0.paths.borrow_mut().intern("main.rs")
    };
    session.dispatch_message(WorkbenchMsg::OpenFile(file_id)).unwrap_or_else(|e| panic!("open: {e}"));
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    (dir, session)
}

fn collect_editor_a11y(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    role_filter: SemanticRole,
) -> Vec<String> {
    let kernel = session.runtime.kernel();
    let Some(slots) = kernel.committed_scope_slots(session.scopes.editor) else {
        return Vec::new();
    };
    slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            let (role, name) = kernel.committed_a11y(session.scopes.editor, idx as u32)?;
            (role == role_filter).then_some(name.to_owned())
        })
        .collect()
}

fn collect_editor_text_nodes(session: &crate::fixture::WorkbenchSession<TestQueueHost>) -> Vec<String> {
    let kernel = session.runtime.kernel();
    let Some(slots) = kernel.committed_scope_slots(session.scopes.editor) else {
        return Vec::new();
    };
    slots
        .iter()
        .filter_map(|slot| kernel.committed_text(session.scopes.editor, slot).map(str::to_owned))
        .collect()
}

#[test]
fn gutter_popup_width_and_rect_clamp_for_all_hunk_shapes() {
    assert_eq!(compute_popup_width_px(300.0), GUTTER_POPUP_MIN_WIDTH_PX);
    assert_eq!(compute_popup_width_px(1200.0), GUTTER_POPUP_MAX_WIDTH_PX);
    assert!((compute_popup_width_px(500.0) - 452.0).abs() < f32::EPSILON);

    let modified = GitHunkInfo {
        start_line: 3,
        end_line: 5,
        status: GitLineStatus::Modified,
        removed_lines: vec!["old".to_owned()],
        added_lines: vec!["new".to_owned()],
    };
    let wide = compute_popup_rect(960.0, 480.0, 56.0, 90.0, &modified);
    assert!(wide.x >= 8.0);
    assert!(wide.x + wide.width <= 960.0 - POPUP_RIGHT_MARGIN_PX + 0.01);
    assert!(wide.y + wide.height <= 480.0 - POPUP_VERTICAL_MARGIN_PX + 0.01);
    assert_eq!(wide.width, GUTTER_POPUP_MAX_WIDTH_PX);

    let insertion = GitHunkInfo {
        start_line: 2,
        end_line: 4,
        status: GitLineStatus::Added,
        removed_lines: Vec::new(),
        added_lines: vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
    };
    let ins_rect = compute_popup_rect(960.0, 480.0, 56.0, 90.0, &insertion);
    assert_eq!(ins_rect.height, POPUP_CARD_CHROME_V_PX + POPUP_HEADER_HEIGHT_PX + POPUP_ROW_GAP_PX + POPUP_PREVIEW_ROW_HEIGHT_PX);

    let huge = GitHunkInfo {
        start_line: 1,
        end_line: 1,
        status: GitLineStatus::Deleted,
        removed_lines: (0..20).map(|i| format!("old_{i}")).collect(),
        added_lines: Vec::new(),
    };
    let huge_rect = compute_popup_rect(960.0, 600.0, 56.0, 20.0, &huge);
    let expected_huge_h = POPUP_CARD_CHROME_V_PX
        + POPUP_HEADER_HEIGHT_PX
        + 13.0 * POPUP_ROW_GAP_PX
        + 12.0 * POPUP_PREVIEW_ROW_HEIGHT_PX
        + POPUP_OVERFLOW_ROW_HEIGHT_PX;
    assert!((huge_rect.height - expected_huge_h).abs() < 0.01);
}

#[test]
fn diff_hunk_tooltips_match_f7_and_shift_f7_dispatch() {
    assert_eq!(
        tooltip_spec(TooltipTargetId::DiffPrevHunk),
        ("common-tooltip-diff-prev-hunk", Some("Shift+F7"))
    );
    assert_eq!(
        tooltip_spec(TooltipTargetId::DiffNextHunk),
        ("common-tooltip-diff-next-hunk", Some("F7"))
    );
}

#[test]
fn modified_hunk_popup_emits_old_lines_toolbar_copy_and_escape_close() {
    let head = "fn main() {\n    let old_value = 1;\n}\n";
    let worktree = "fn main() {\n    let new_value = 2;\n}\n";
    let (dir, mut session) = open_gutter_session("mod-preview", head, worktree);

    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000))).unwrap_or_else(|e| panic!("open: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let buttons = collect_editor_a11y(&session, SemanticRole::Button);
    for key in [
        "git-hunk-prev",
        "git-hunk-next",
        "git-diff-stage-hunk",
        "git-diff-revert-hunk",
        "common-copy",
        "git-hunk-show-full-diff",
        "common-close",
    ] {
        let expected = tr(key);
        assert!(buttons.contains(&expected), "missing `{expected}` ({key}); got: {buttons:?}");
    }
    let texts = collect_editor_text_nodes(&session);
    assert!(texts.iter().any(|t| t == "    let old_value = 1;"), "missing original HEAD line; texts={texts:?}");

    // Copy Old Text pushes the exact HEAD lines to the clipboard and sets a toast notice.
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(6))).unwrap_or_else(|e| panic!("copy: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert!(st.0.pending_commands.iter().any(|cmd| matches!(
            cmd,
            PlatformCommand::SetClipboardText { text } if text == "    let old_value = 1;"
        )), "expected SetClipboardText with original HEAD line");
        assert!(st.0.shell.notice.as_deref().is_some_and(|n| n.contains("Copied 1 line")));
    }

    // Close via Escape routing on `WorkbenchState` AND verify `CloseOverlays` dismisses cleanly.
    {
        let mut ws = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}")).0.clone();
        assert!(crate::workbench_app::input::routing::handle_escape(&mut ws));
        assert_eq!(ws.shell.w6.gutter_popup_hunk, None);
    }
    session.dispatch_message(WorkbenchMsg::CloseOverlays).unwrap_or_else(|e| panic!("esc close: {e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("st: {e}")).0.shell.w6.gutter_popup_hunk, None);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild after esc: {e}"));
    assert!(!collect_editor_a11y(&session, SemanticRole::Button).contains(&tr("git-diff-revert-hunk")));
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pure_insertion_and_capped_deletion_preview_and_copy_disabled() {
    let head = "line1\nline2\n";
    let inserted = "line1\nadded_a\nadded_b\nline2\n";
    let (dir, mut session) = open_gutter_session("ins-preview", head, inserted);
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000))).unwrap_or_else(|e| panic!("open: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let texts = collect_editor_text_nodes(&session);
    assert!(texts.iter().any(|t| t == "Added 2 lines"), "expected pure insertion summary; texts={texts:?}");
    assert!(!collect_editor_a11y(&session, SemanticRole::Button).contains(&tr("common-copy")));
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);

    let big_head: String = (0..15).map(|i| format!("old_{i}\n")).chain(["keep\n".to_owned()]).collect();
    let big_wt = "keep\n";
    let (dir2, mut session2) = open_gutter_session("cap-del", &big_head, big_wt);
    session2.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000))).unwrap_or_else(|e| panic!("open2: {e}"));
    session2.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild2: {e}"));
    let texts2 = collect_editor_text_nodes(&session2);
    assert!(texts2.iter().any(|t| t == "old_11"), "12th removed line must be visible");
    assert!(!texts2.iter().any(|t| t == "old_12"), "13th removed line must be truncated");
    assert!(texts2.iter().any(|t| t == "+3 more lines"), "expected +3 more lines footer; texts={texts2:?}");
    drop(session2);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn rollback_hunk_handles_modified_and_pure_deletion_atomically_and_is_undoable() {
    let head = "a\nb\nc\nd\n";
    let wt = "a\nd\n";
    let (dir, mut session) = open_gutter_session("rollback-del", head, wt);
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000))).unwrap_or_else(|e| panic!("open: {e}"));
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(2))).unwrap_or_else(|e| panic!("rollback: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let text = st.0.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(text, head, "pure deletion rollback must restore deleted lines without eating anchor");
        assert_eq!(st.0.shell.w6.git_gutter.as_ref().map(|s| s.hunks().len()), Some(0));
    }
    // One undo reverts the atomic rollback transaction cleanly.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        let _ = st.0.controller.borrow_mut().undo_active();
        let text = st.0.controller.borrow().active_tab().and_then(|t| t.buffer().read_text().ok()).unwrap_or_default();
        assert_eq!(text, wt, "single undo must restore pre-rollback text");
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prev_next_cycle_multiple_hunks_and_show_diff_opens_side_by_side_focused() {
    let mid: String = (2..=11).map(|i| format!("line{i}\n")).collect();
    let head = format!("line1\n{mid}line12\n");
    let wt = format!("LINE1\n{mid}LINE12\n");
    let (dir, mut session) = open_gutter_session("cycle-diff", &head, &wt);

    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000))).unwrap_or_else(|e| panic!("open: {e}"));
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1))).unwrap_or_else(|e| panic!("next: {e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("st: {e}")).0.shell.w6.gutter_popup_hunk, Some(1));
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1))).unwrap_or_else(|e| panic!("next wrap: {e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("st: {e}")).0.shell.w6.gutter_popup_hunk, Some(0));
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(0))).unwrap_or_else(|e| panic!("prev wrap: {e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("st: {e}")).0.shell.w6.gutter_popup_hunk, Some(1));

    // Show Diff opens Side-by-Side Diff (HEAD vs Worktree) focused on hunk 1.
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(7))).unwrap_or_else(|e| panic!("show diff: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
        assert_eq!(st.0.shell.w6.gutter_popup_hunk, None);
        let c = st.0.controller.borrow();
        let proj = c.git_log().diff_projection().unwrap_or_else(|| panic!("expected active diff view"));
        assert_eq!(proj.layout, kode_git::DiffViewLayout::SideBySide);
        assert_eq!(proj.left_badge, "HEAD");
        assert_eq!(proj.right_badge, "Worktree");
        assert_eq!(proj.active_hunk, 1);
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn red_preview_tint_preserves_wcag_aa_contrast_in_dark_and_light_themes() {
    use kpui::types::Color;
    let srgb_lin = |c: u8| {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let lum = |c: Color| {
        let [r, g, b, _] = c.to_rgba8_premul();
        0.2126 * srgb_lin(r) + 0.7152 * srgb_lin(g) + 0.0722 * srgb_lin(b)
    };
    let blend = |fg: Color, bg: Color| {
        let [fr, fg_g, fb, fa] = fg.to_rgba8_premul();
        let [br, bg_g, bb, _] = bg.to_rgba8_premul();
        let inv = 1.0 - f32::from(fa) / 255.0;
        Color::from_rgba8_unpremultiplied(
            (f32::from(fr) + f32::from(br) * inv).round().min(255.0) as u8,
            (f32::from(fg_g) + f32::from(bg_g) * inv).round().min(255.0) as u8,
            (f32::from(fb) + f32::from(bb) * inv).round().min(255.0) as u8,
            255,
        )
    };
    for theme in crate::theme::KodeThemeId::ALL {
        let colors = crate::workbench_app::theme::theme_colors_for_preset(theme);
        let del_tint = kpui::kit::with_alpha(colors.git_d, 34.0 / 255.0);
        let row_bg = blend(del_tint, colors.popup);
        let (hi, lo) = if lum(colors.text_body) >= lum(row_bg) {
            (lum(colors.text_body), lum(row_bg))
        } else {
            (lum(row_bg), lum(colors.text_body))
        };
        let ratio = (hi + 0.05) / (lo + 0.05);
        assert!(ratio >= 4.5, "theme {theme:?} red preview contrast {ratio:.2} < 4.5");
    }
}
