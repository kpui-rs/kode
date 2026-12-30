// @author kongweiguang
#![deny(unsafe_code)]

//! Word-Diff preview popover (`360..540px`, `RADIUS_ISLAND = 10px`) triggered by clicking
//! a `3.0px` / `7.0px` Git gutter change bar or pressing `F7` / `Shift+F7`.

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::gutter_bars::GitHunkInfo;
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, icon_button_a11y, spacer, text_button};
use crate::workbench_app::i18n::tr;

pub(crate) use crate::workbench_app::chrome::tokens::{
    GUTTER_POPUP_MAX_WIDTH_PX, GUTTER_POPUP_MIN_WIDTH_PX,
};

const POPUP_HEADER_HEIGHT_PX: f32 = 30.0;
const POPUP_LINE_HEIGHT_PX: f32 = 18.0;
const POPUP_CHROME_PADDING_PX: f32 = 20.0;
const POPUP_RIGHT_MARGIN_PX: f32 = 16.0;
const POPUP_VERTICAL_MARGIN_PX: f32 = 8.0;
const POPUP_MAX_DIFF_LINES: usize = 12;

/// Clamped floating geometry for the Gutter Word-Diff popover inside the editor viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GutterPopupRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Toolbar actions bound inside the Gutter Word-Diff popover header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GutterPopupActions {
    pub(crate) prev_hunk: Option<BoundAction>,
    pub(crate) next_hunk: Option<BoundAction>,
    pub(crate) stage_hunk: Option<BoundAction>,
    pub(crate) revert_hunk: Option<BoundAction>,
    pub(crate) show_full_diff: Option<BoundAction>,
    pub(crate) close_popup: Option<BoundAction>,
}

/// Computes the clamped popover width strictly within `[360, 540]` px.
#[must_use]
pub(crate) fn compute_popup_width_px(editor_width_px: f32) -> f32 {
    (editor_width_px - 48.0).clamp(GUTTER_POPUP_MIN_WIDTH_PX, GUTTER_POPUP_MAX_WIDTH_PX)
}

/// Computes a floating popover rect anchored beside/below the hunk without squeezing editor rows.
#[must_use]
pub(crate) fn compute_popup_rect(
    editor_width_px: f32,
    editor_height_px: f32,
    anchor_x_px: f32,
    anchor_y_px: f32,
    hunk: &GitHunkInfo,
) -> GutterPopupRect {
    let safe_w = editor_width_px.max(GUTTER_POPUP_MIN_WIDTH_PX + POPUP_RIGHT_MARGIN_PX);
    let max_fit_w = (safe_w - POPUP_RIGHT_MARGIN_PX - 8.0).max(280.0);
    let width = compute_popup_width_px(safe_w).min(max_fit_w);
    let diff_rows = hunk.removed_lines.len().min(POPUP_MAX_DIFF_LINES)
        + hunk.added_lines.len().min(POPUP_MAX_DIFF_LINES);
    let raw_h = POPUP_HEADER_HEIGHT_PX + POPUP_CHROME_PADDING_PX + diff_rows as f32 * POPUP_LINE_HEIGHT_PX;
    let safe_h = editor_height_px.max(POPUP_HEADER_HEIGHT_PX + POPUP_VERTICAL_MARGIN_PX * 2.0);
    let max_fit_h = (safe_h - POPUP_VERTICAL_MARGIN_PX * 2.0).max(POPUP_HEADER_HEIGHT_PX);
    let height = raw_h.min(max_fit_h);
    let max_x = (safe_w - width - POPUP_RIGHT_MARGIN_PX).max(8.0);
    let x = anchor_x_px.clamp(8.0, max_x);
    let max_y = (safe_h - height - POPUP_VERTICAL_MARGIN_PX).max(POPUP_VERTICAL_MARGIN_PX);
    let y = anchor_y_px.clamp(POPUP_VERTICAL_MARGIN_PX, max_y);
    GutterPopupRect { x, y, width, height }
}

/// Emits the Gutter Word-Diff popover as a floating overlay anchored to the active hunk line.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hunk: &GitHunkInfo,
    hunk_index: usize,
    total_hunks: usize,
    actions: GutterPopupActions,
) {
    let editor_w = super::helpers::compute_editor_surface_width(context);
    let editor_h = context.view.pane_heights.editor_surface_height_px(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
    );
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let gutter_w = super::guides::gutter_width_px(context.view.editor_total_lines, cell_w);
    let row_h = context.editor_font_tier.row_height_px.max(16.0);
    let first_visible = context.view.editor_lines.first().map_or(1, |l| l.number);
    let rel_line = hunk.start_line.saturating_sub(first_visible) as f32;
    let anchor_y = (rel_line + 1.0) * row_h + 4.0;
    let rect = compute_popup_rect(editor_w, editor_h, gutter_w + 8.0, anchor_y, hunk);
    let counter = format!("{}/{}", hunk_index.saturating_add(1), total_hunks.max(1));
    writer.begin_container(node, context.styles.shell.dock.commit_footer);
    // Floating overlay placement prevents the popover from squeezing editor lines horizontally.
    let _ = Anchored::apply_box(writer, rect.x, rect.y, rect.width, rect.height);
    writer.container(node.child(1), context.styles.shell.dock.banner_bar, |hw| {
        hw.text_styled(node.child(2), context.styles.text.dim, &counter);
        // Use compact chip pills so every localized action and Close fit cleanly inside `<=540px`.
        let chip_normal = context.styles.shell.git_diff.log_chip;
        let chip_primary = context.styles.shell.git_diff.log_chip_active;
        for (idx, (label_key, act, primary)) in [
            ("git-hunk-prev", actions.prev_hunk, false),
            ("git-hunk-next", actions.next_hunk, false),
            ("git-diff-stage-hunk", actions.stage_hunk, true),
            ("git-diff-revert-hunk", actions.revert_hunk, false),
            ("git-hunk-show-full-diff", actions.show_full_diff, false),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(bound) = act {
                let btn = node.child(10 + idx as u64);
                let label = tr(label_key);
                let container_style = if primary { chip_primary } else { chip_normal };
                let label_style = if primary {
                    context.styles.text.accent
                } else {
                    context.styles.text.body
                };
                text_button(hw, btn, container_style, &label, label_style, bound);
            }
        }
        spacer(hw, context, node.child(19));
        if let Some(close_act) = actions.close_popup {
            let close_label = tr("common-close");
            icon_button_a11y(
                hw,
                node.child(20),
                context.styles.shell.controls.header_icon_button,
                KodeIcon::Close,
                context.styles.text.muted,
                close_act,
                (SemanticRole::Button, &close_label),
            );
        }
    });
    for (idx, removed) in hunk.removed_lines.iter().take(POPUP_MAX_DIFF_LINES).enumerate() {
        let line = format!("- {removed}");
        writer.text_styled(node.child(100 + idx as u64), context.styles.text.git_d, &line);
    }
    for (idx, added) in hunk.added_lines.iter().take(POPUP_MAX_DIFF_LINES).enumerate() {
        let line = format!("+ {added}");
        writer.text_styled(node.child(200 + idx as u64), context.styles.text.git_a, &line);
    }
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::i18n::{set_app_locale, tr};

    #[test]
    fn gutter_popup_width_clamps_to_blueprint_bounds() {
        assert_eq!(compute_popup_width_px(300.0), GUTTER_POPUP_MIN_WIDTH_PX);
        assert_eq!(compute_popup_width_px(1200.0), GUTTER_POPUP_MAX_WIDTH_PX);
        assert!((compute_popup_width_px(500.0) - 452.0).abs() < f32::EPSILON);
    }

    #[test]
    fn gutter_popup_rect_stays_clamped_inside_editor_viewport() {
        let hunk = GitHunkInfo {
            start_line: 3,
            end_line: 5,
            status: super::super::gutter_bars::GitLineStatus::Modified,
            removed_lines: vec!["old".to_owned()],
            added_lines: vec!["new".to_owned()],
        };
        let wide = compute_popup_rect(960.0, 480.0, 56.0, 90.0, &hunk);
        assert!(wide.x >= 8.0);
        assert!(wide.x + wide.width <= 960.0 - POPUP_RIGHT_MARGIN_PX + 0.01);
        assert!(wide.y + wide.height <= 480.0 - POPUP_VERTICAL_MARGIN_PX + 0.01);
        assert_eq!(wide.width, GUTTER_POPUP_MAX_WIDTH_PX);

        let narrow = compute_popup_rect(420.0, 120.0, 200.0, 110.0, &hunk);
        assert!(narrow.x >= 8.0);
        assert!(narrow.x + narrow.width <= 420.0 - POPUP_RIGHT_MARGIN_PX + 0.01);
        assert!(narrow.y + narrow.height <= 120.0 - POPUP_VERTICAL_MARGIN_PX + 0.01);
    }

    #[derive(Debug)]
    struct TestQueueHost {
        inner: kpui::prelude::HeadlessHost,
        events: std::collections::VecDeque<kpui::platform::PlatformEvent>,
    }

    impl kpui::host::RuntimeHost for TestQueueHost {
        fn window_id(&self) -> Option<kpui::prelude::WindowId> {
            self.inner.window_id()
        }
        fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
            self.inner.viewport()
        }
        fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
            self.inner.scale_factor()
        }
        fn capabilities(&self) -> kpui::host::HostCapabilities {
            self.inner.capabilities()
        }
        fn next_event(
            &mut self,
        ) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
            Ok(self.events.pop_front())
        }
    }

    impl crate::fixture::host::HitTestHostExt for TestQueueHost {}

    fn open_gutter_a11y_session(
        dir: &std::path::Path,
    ) -> crate::fixture::WorkbenchSession<TestQueueHost> {
        use std::collections::VecDeque;

        use kpui::platform::PlatformEvent;
        use kpui::prelude::{HeadlessHost, Point, Px, Size, WindowId};

        use crate::workbench_app::messages::WorkbenchMsg;

        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let init = std::process::Command::new("git")
            .current_dir(dir)
            .args(["init"])
            .output()
            .unwrap_or_else(|e| panic!("git init: {e}"));
        assert!(init.status.success(), "git init failed");
        std::fs::write(dir.join("main.rs"), "fn main() {}\n")
            .unwrap_or_else(|e| panic!("write: {e}"));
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
        let mut session =
            crate::fixture::create_workbench_runtime(&settings, host, dir, WindowId::INVALID)
                .unwrap_or_else(|e| panic!("init: {e}"));
        set_app_locale(kode_core::i18n::LocaleId::EnUs);
        let file_id = {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("st: {e}"));
            super::super::gutter_diff::enqueue_head_blob_for_test(&st.0, "main.rs", "fn old() {}\n");
            st.0.paths.borrow_mut().intern("main.rs")
        };
        session
            .dispatch_message(WorkbenchMsg::OpenFile(file_id))
            .unwrap_or_else(|e| panic!("open: {e}"));
        // Pump one `PointerMoved` through the event loop so `poll_gutter_async` builds the snapshot.
        session
            .runtime
            .run_until_close()
            .unwrap_or_else(|e| panic!("pump: {e}"));
        session
    }

    #[test]
    fn gutter_popup_emits_button_a11y_for_all_actions() {
        use crate::workbench_app::messages::{WorkbenchMsg, chrome_layout::W10Msg};

        let dir = std::env::temp_dir().join(format!("kode-w20-gutter-a11y-{}", std::process::id()));
        let mut session = open_gutter_a11y_session(&dir);
        session
            .dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(1000)))
            .unwrap_or_else(|e| panic!("open popup: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

        let button_names = collect_editor_button_labels(&session);
        for key in [
            "git-hunk-prev",
            "git-hunk-next",
            "git-diff-stage-hunk",
            "git-diff-revert-hunk",
            "git-hunk-show-full-diff",
            "common-close",
        ] {
            let expected = tr(key);
            assert!(
                button_names.contains(&expected),
                "missing button a11y label `{expected}` (key `{key}`); got: {button_names:?}"
            );
        }

        // Closing via op 5 removes the popover buttons from REGION_EDITOR on the very next frame.
        session
            .dispatch_message(WorkbenchMsg::W10(W10Msg::GutterPopupOp(5)))
            .unwrap_or_else(|e| panic!("close popup: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild after close failed: {e}"));
        let after_close = collect_editor_button_labels(&session);
        assert!(
            !after_close.contains(&tr("git-diff-stage-hunk")),
            "popover buttons must disappear after close; got: {after_close:?}"
        );
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn collect_editor_button_labels<H: crate::fixture::host::HitTestHostExt>(
        session: &crate::fixture::WorkbenchSession<H>,
    ) -> Vec<String> {
        let kernel = session.runtime.kernel();
        let slots = kernel
            .committed_scope_slots(session.scopes.editor)
            .unwrap_or_else(|| panic!("missing editor scope slots"));
        slots
            .iter()
            .enumerate()
            .filter_map(|(idx, _)| {
                let (role, name) = kernel.committed_a11y(session.scopes.editor, idx as u32)?;
                (role == SemanticRole::Button).then_some(name.to_owned())
            })
            .collect()
    }
}
