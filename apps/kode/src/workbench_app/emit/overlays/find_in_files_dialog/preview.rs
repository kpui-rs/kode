// @author kongweiguang
#![deny(unsafe_code)]

//! Thin file context strip and multi-color syntax-highlighted code preview pane for Find/Replace.

use kode_core::search::SearchHit;
use kpui::prelude::{
    NodeKey, SlotWriter, StyleId, TextHighlight, TextHighlightKind, TextPaintSpan,
};

use crate::search_panel::modal_state::{ModalPreviewContext, PreviewTokenKind};
use crate::workbench_app::emit::common::{RenderContext, spacer};

use super::inputs::{apply_fixed_h, apply_fixed_w};

/// Thin `24px` file context bar separating the match list from the code preview.
const CONTEXT_STRIP_H_PX: f32 = 24.0;
/// Single-pixel divider directly below the context strip separating header from code lines.
const CONTEXT_DIVIDER_H_PX: f32 = 1.0;
/// Line height inside the code preview matching monospace readability.
const PREVIEW_LINE_H_PX: f32 = 18.0;

/// Emits Row 6: vertical column with `24px` context strip, `1px` divider, and stacked code lines.
pub(super) fn emit_preview_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    selected: Option<&SearchHit>,
    preview_ctx: Option<&ModalPreviewContext>,
    preview_h: f32,
    suppress_empty_hint: bool,
) {
    // Use the vertical card column (`FlexCol`, zero padding, clip) instead of `editor.surface`
    // (`FlexRow`), which would squash the context strip and code lines onto a single row.
    writer.begin_container(node.child(20), context.styles.shell.editor.card);
    apply_fixed_h(writer, preview_h);
    let Some(hit) = selected else {
        if !suppress_empty_hint {
            let empty = crate::workbench_app::i18n::tr("common-find-no-selection");
            writer.container(node.child(21), context.styles.shell.dock.tree_row, |pw| {
                pw.text_styled(node.child(22), context.styles.text.dim, &empty);
            });
        }
        writer.end();
        return;
    };
    emit_preview_header(writer, context, node, &hit.path);
    if let Some(ctx) = preview_ctx
        && ctx.path == hit.path
        && !ctx.lines.is_empty()
    {
        let max_lines =
            ((preview_h - CONTEXT_STRIP_H_PX - CONTEXT_DIVIDER_H_PX - 6.0) / PREVIEW_LINE_H_PX)
                .floor()
                .max(1.0) as usize;
        for (slot, line) in ctx.lines.iter().take(max_lines).enumerate() {
            let row_node = node.child(200 + slot as u64);
            let row_style = if line.is_target {
                context.styles.shell.editor.row_active
            } else {
                context.styles.shell.editor.row
            };
            writer.begin_container(row_node, row_style);
            apply_fixed_h(writer, PREVIEW_LINE_H_PX);
            let ln = format!("{:>4}  ", line.line_number);
            writer.text_styled(row_node.child(1), context.styles.text.gutter_dim, &ln);

            let spans = build_syntax_paint_spans(context, &line.text, &line.tokens);
            if spans.is_empty() {
                writer.text_styled(row_node.child(2), context.styles.syntax.body, &line.text);
            } else {
                writer.text_spans(row_node.child(2), &line.text, &spans, context.styles.syntax.body);
            }
            if line.is_target
                && let Some((ms, me)) = line.match_bytes
                && me <= line.text.len()
                && line.text.is_char_boundary(ms)
                && line.text.is_char_boundary(me)
                && let (Ok(s), Ok(e)) = (u32::try_from(ms), u32::try_from(me))
                && let Ok(hl) = TextHighlight::new_checked(
                    s,
                    e,
                    context.styles.editor_highlights.find_active_bg,
                    TextHighlightKind::Background,
                )
            {
                writer.text_highlights(&[hl]);
            }
            writer.end();
        }
    } else {
        let body = if hit.snippet.is_empty() {
            hit.matched_text.as_str()
        } else {
            hit.snippet.as_ref()
        };
        writer.container(node.child(23), context.styles.shell.editor.row, |bw| {
            bw.text_styled(node.child(24), context.styles.syntax.body, body);
        });
    }
    writer.end();
}

/// Emits the `24px` file context strip and its `1px` divider above preview code lines.
fn emit_preview_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let (filename, parent_dir) = split_filename_and_parent(path);
    writer.begin_container(node.child(21), context.styles.shell.dock.header);
    apply_fixed_h(writer, CONTEXT_STRIP_H_PX);
    writer.container(node.child(22), context.styles.shell.frame.fit_row, |hw| {
        hw.text_styled(node.child(25), context.styles.text.title, filename);
        if !parent_dir.is_empty() {
            hw.begin_container(node.child(28), context.styles.shell.frame.fit_row);
            apply_fixed_w(hw, 8.0);
            hw.end();
            hw.text_styled(node.child(26), context.styles.text.dim, parent_dir);
        }
    });
    spacer(writer, context, node.child(27));
    writer.end();
    writer.begin_container(node.child(199), context.styles.shell.git_diff.diff_divider_h);
    apply_fixed_h(writer, CONTEXT_DIVIDER_H_PX);
    writer.end();
}

/// Splits a workspace-relative path into `(filename, parent_dir)`.
fn split_filename_and_parent(path: &str) -> (&str, &str) {
    if let Some((parent, name)) = path.rsplit_once(['/', '\\']) {
        (name, parent)
    } else {
        (path, "")
    }
}

/// Converts preview tokens into validated non-overlapping `TextPaintSpan` entries.
fn build_syntax_paint_spans(
    context: &RenderContext<'_>,
    text: &str,
    tokens: &[crate::search_panel::modal_state::ModalPreviewToken],
) -> Vec<TextPaintSpan> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut cursor = 0_usize;
    for tok in tokens {
        if tok.start_byte < cursor
            || tok.start_byte >= tok.end_byte
            || tok.end_byte > text.len()
            || !text.is_char_boundary(tok.start_byte)
            || !text.is_char_boundary(tok.end_byte)
        {
            continue;
        }
        if let (Ok(s), Ok(e)) = (u32::try_from(tok.start_byte), u32::try_from(tok.end_byte)) {
            out.push(TextPaintSpan::new(s, e, token_style(context, tok.kind)));
            cursor = tok.end_byte;
        }
    }
    out
}

/// Maps preview token kinds directly to active theme monospace syntax styles.
fn token_style(context: &RenderContext<'_>, kind: PreviewTokenKind) -> StyleId {
    match kind {
        PreviewTokenKind::Keyword => context.styles.syntax.keyword,
        PreviewTokenKind::StringLit => context.styles.syntax.string,
        PreviewTokenKind::Comment => context.styles.syntax.comment,
        PreviewTokenKind::Number => context.styles.syntax.number,
        PreviewTokenKind::TypeName => context.styles.syntax.type_,
        PreviewTokenKind::Function => context.styles.syntax.function,
    }
}

#[cfg(test)]
mod tests {
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
    use kpui::prelude::{DisplayMode, NodeKey, Px, ScaleFactor, Size, WindowId};

    #[derive(Debug)]
    struct ReplaceTestHost {
        window_id: WindowId,
        viewport: Size<Px>,
        platform: MockPlatformHost,
    }

    impl kpui::host::RuntimeHost for ReplaceTestHost {
        fn window_id(&self) -> Option<WindowId> {
            Some(self.window_id)
        }
        fn viewport(&self) -> Size<Px> {
            self.viewport
        }
        fn scale_factor(&self) -> ScaleFactor {
            ScaleFactor::STANDARD_1X
        }
        fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
            Some(&mut self.platform)
        }
        fn capabilities(&self) -> kpui::host::HostCapabilities {
            kpui::host::HostCapabilities {
                platform_events: true,
                text_shaping: false,
                frame_presentation: false,
            }
        }
    }

    impl crate::fixture::host::HitTestHostExt for ReplaceTestHost {}

    fn poll_hits(
        session: &mut crate::fixture::WorkbenchSession<ReplaceTestHost>,
        min_hits: usize,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let ready = {
                let mut c = session.controller.borrow_mut();
                let _ = c.poll_async_services();
                c.search_hit_count() >= min_hits
            };
            if ready {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn snapped_rect(
        session: &crate::fixture::WorkbenchSession<ReplaceTestHost>,
        snapshot: &kpui::runtime::DerivedFrameSnapshot,
        slots: &[kpui::prelude::Slot],
        key: NodeKey,
    ) -> kpui::types::Rect<kpui::types::DevicePx> {
        let idx = slots
            .iter()
            .position(|slot| slot.key == key)
            .unwrap_or_else(|| panic!("missing slot {key:?}"));
        let node_id = session
            .runtime
            .kernel()
            .committed_scope_node_id(session.scopes.overlay, idx)
            .unwrap_or_else(|| panic!("missing node id for {key:?}"));
        snapshot
            .snapped_bounds()
            .iter()
            .find(|(id, _)| *id == node_id)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("missing snapped rect for {key:?}"))
    }

    fn assert_replace_preview_layout(
        session: &crate::fixture::WorkbenchSession<ReplaceTestHost>,
        root_key: NodeKey,
    ) {
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or_else(|| panic!("missing overlay slots"));
        let preview_slot = slots
            .iter()
            .find(|s| s.key == root_key.child(20))
            .unwrap_or_else(|| panic!("missing preview slot"));
        let preview_style = session
            .runtime
            .style_table()
            .get(preview_slot.style)
            .unwrap_or_else(|e| panic!("missing preview style: {e}"));
        assert_eq!(preview_style.layout().display(), DisplayMode::FlexCol);

        let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let scopes = session.scopes.all();
        let palette = state.0.shell.theme.palette();
        let input = kpui::runtime::CommittedFrameInput::new(
            session.runtime.kernel(),
            &scopes,
            session.runtime.style_table(),
            &palette,
            Size::new(Px(1280.0), Px(820.0)),
            ScaleFactor::STANDARD_1X,
        );
        let mut pipeline = kpui::runtime::FramePipeline::default();
        let snapshot = pipeline
            .project_snapshot(&input)
            .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"));

        let ctx_rect = snapped_rect(session, &snapshot, slots, root_key.child(21));
        let div_rect = snapped_rect(session, &snapshot, slots, root_key.child(199));
        let div_slot = slots
            .iter()
            .find(|s| s.key == root_key.child(199))
            .unwrap_or_else(|| panic!("missing preview divider slot"));
        let div_style = session
            .runtime
            .style_table()
            .get(div_slot.style)
            .unwrap_or_else(|e| panic!("missing divider style: {e}"));
        assert_eq!(
            div_style.paint().background(),
            kpui::prelude::ColorVal::literal(crate::workbench_app::theme::DARK.divider),
            "preview context divider must use explicit theme divider color"
        );
        assert!(div_rect.origin.y.0 >= ctx_rect.origin.y.0 + ctx_rect.size.height.0 - 1);
        assert_eq!(div_rect.size.height.0, 1);
        let first_body_key = if slots.iter().any(|s| s.key == root_key.child(200)) {
            let line0 = snapped_rect(session, &snapshot, slots, root_key.child(200));
            if slots.iter().any(|s| s.key == root_key.child(201)) {
                let line1 = snapped_rect(session, &snapshot, slots, root_key.child(201));
                assert!(line1.origin.y.0 >= line0.origin.y.0 + line0.size.height.0 - 1);
                assert!((line0.origin.x.0 - line1.origin.x.0).abs() <= 1);
            }
            root_key.child(200)
        } else {
            root_key.child(23)
        };
        let first_body = snapped_rect(session, &snapshot, slots, first_body_key);
        assert!(
            first_body.origin.y.0 >= div_rect.origin.y.0 + div_rect.size.height.0 - 1,
            "preview code body must sit strictly beneath the 1px context divider"
        );

        assert_row_location_alignment(session, &snapshot, slots, root_key);
    }

    fn assert_row_location_alignment(
        session: &crate::fixture::WorkbenchSession<ReplaceTestHost>,
        snapshot: &kpui::runtime::DerivedFrameSnapshot,
        slots: &[kpui::prelude::Slot],
        root_key: NodeKey,
    ) {
        let loc_row0 = snapped_rect(session, snapshot, slots, root_key.child(100).child(1));
        let loc_row1 = snapped_rect(session, snapshot, slots, root_key.child(101).child(1));
        let right0 = loc_row0.origin.x.0 + loc_row0.size.width.0;
        let right1 = loc_row1.origin.x.0 + loc_row1.size.width.0;
        assert!(
            (right0 - right1).abs() <= 1,
            "selected row location right edge {right0} != unselected row right edge {right1}"
        );
        let snip0 = slots
            .iter()
            .find(|s| s.key == root_key.child(100).child(2))
            .unwrap_or_else(|| panic!("missing row 0 snippet"));
        let snip1 = slots
            .iter()
            .find(|s| s.key == root_key.child(101).child(2))
            .unwrap_or_else(|| panic!("missing row 1 snippet"));
        assert_eq!(
            snip0.style, snip1.style,
            "selected and unselected rows must share find_result_snippet layout style"
        );
    }

    #[test]
    fn replace_preview_stacks_vertically_and_selected_row_right_aligns_location() {
        let dir =
            std::env::temp_dir().join(format!("kode-w28-rep-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(
            dir.join("regex_target.rs"),
            "pub fn alpha_old() -> i32 { 1 }\npub fn beta_old() -> i32 { 2 }\npub fn keep_me() -> i32 { 3 }\n",
        );

        let mut platform = MockPlatformHost::new();
        let window = platform
            .create_window(WindowConfig::new(
                "replace-preview",
                Size::new(Px(1280.0), Px(820.0)),
            ))
            .unwrap_or_else(|e| panic!("window create failed: {e}"));
        let host = ReplaceTestHost {
            window_id: window,
            viewport: Size::new(Px(1280.0), Px(820.0)),
            platform: platform.clone(),
        };
        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            host,
            &dir,
            window,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

        // Ctrl+Shift+H opens Replace in Files; type `old` and wait for hits.
        platform.push_event(PlatformEvent::KeyInput {
            window,
            virtual_key: 0x48,
            pressed: true,
            modifiers: 0x0003,
        });
        platform.push_event(PlatformEvent::TextInput {
            window,
            text: "old".to_owned(),
            from_ime: false,
        });
        platform.push_event(PlatformEvent::CloseRequested { window });
        session
            .runtime
            .run_until_close()
            .unwrap_or_else(|e| panic!("run failed: {e}"));
        poll_hits(&mut session, 2);
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

        let root_key = crate::workbench_app::emit::common::key("kode/overlay/find_in_files");
        assert_replace_preview_layout(&session, root_key);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
