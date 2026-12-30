// @author kongweiguang
#![deny(unsafe_code)]

//! Clipped, row-budgeted match-list emitter for the floating `Find in Files` dialog.

use kpui::prelude::{NodeKey, SlotWriter};

use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_modal_row_replace_preview,
};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::geometry::{PANEL_HEADER_H, TREE_ROW};

use super::grouped::{self, FindResultRow};
use super::inputs::apply_fixed_h;
use super::{FindDialogActions, FindInFilesDialogState};

/// Vertical padding above and below rows so no item touches the adjacent divider lines.
pub(super) const RESULTS_PAD_Y_PX: f32 = 4.0;

/// Returns exact `(file_header_h, hit_row_h)` matching `chrome::layout::docks`.
#[must_use]
pub(super) fn results_row_heights_px(ui_font_size: u8) -> (f32, f32) {
    let metrics = tokens::ui_scale_metrics(ui_font_size);
    let header_h = PANEL_HEADER_H.max(f32::from(metrics.ui_font_px) + 18.0);
    let hit_h = TREE_ROW.max(metrics.tree_row_height_px);
    (header_h, hit_h)
}

/// Counts how many leading grouped rows fit strictly inside `results_h` without clipping across
/// the preview divider line.
///
/// Uses the actual registered heights of `dock.header` and `dock.tree_row` (rather than a single
/// averaged constant) and reserves top/bottom padding so rows never bleed into the divider.
#[must_use]
pub(super) fn compute_visible_rows(
    rows: &[FindResultRow<'_>],
    results_h: f32,
    ui_font_size: u8,
) -> usize {
    if rows.is_empty() || !results_h.is_finite() {
        return 0;
    }
    let (header_h, hit_h) = results_row_heights_px(ui_font_size);
    let available_h = (results_h - RESULTS_PAD_Y_PX * 2.0).max(0.0);
    let mut used_h = 0.0_f32;
    let mut count = 0_usize;
    for row in rows {
        let row_h = match row {
            FindResultRow::FileHeader { .. } => header_h,
            FindResultRow::Hit { .. } => hit_h,
        };
        if used_h + row_h > available_h + 0.01 {
            break;
        }
        used_h += row_h;
        count += 1;
    }
    // Avoid rendering an orphaned file header at the bottom edge when its first hit cannot fit.
    if count > 0
        && count < rows.len()
        && matches!(rows[count - 1], FindResultRow::FileHeader { .. })
    {
        count -= 1;
    }
    count
}

/// Emits the clipped match-list viewport with exact row-height budgeting and vertical padding.
pub(super) fn emit_dialog_results(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
    results_h: f32,
) {
    let list_style = if state.view_state.refreshing || state.results_stale {
        context.styles.search_panel.dimmed_results
    } else {
        context.styles.shell.dock.body
    };
    writer.begin_container(node.child(10), list_style);
    apply_fixed_h(writer, results_h);
    emit_vertical_spacer(writer, context, node.child(98), RESULTS_PAD_Y_PX);
    if state.hits.is_empty() {
        writer.container(node.child(100), context.styles.shell.dock.tree_row, |rw| {
            let empty = crate::workbench_app::i18n::tr("common-find-empty");
            rw.text_styled(node.child(101), context.styles.text.dim, &empty);
        });
        emit_vertical_spacer(writer, context, node.child(99), RESULTS_PAD_Y_PX);
        writer.end();
        return;
    }
    let ui_font_size = context.shell.settings.v5.ui_font_size;
    let rows = grouped::build_grouped_result_rows(state.hits);
    let visible = compute_visible_rows(&rows, results_h, ui_font_size);
    let replacement = state.view_state.replace.replacement.as_str();
    for (slot, row) in rows.iter().take(visible).enumerate() {
        let row_node = node.child(100 + slot as u64);
        match row {
            FindResultRow::FileHeader { path, count } => {
                writer.container(row_node, context.styles.shell.dock.header, |rw| {
                    rw.text_styled(row_node.child(1), context.styles.text.title, path);
                    let badge = format!("({count})");
                    rw.text_styled(row_node.child(2), context.styles.text.dim, &badge);
                });
            }
            FindResultRow::Hit { hit, ordinal } => {
                emit_hit_row(writer, context, row_node, hit, *ordinal, state, actions, replacement);
            }
        }
    }
    emit_vertical_spacer(writer, context, node.child(99), RESULTS_PAD_Y_PX);
    writer.end();
}

/// Emits one clipped, ellipsized Find in Files hit row with optional replace preview.
#[allow(clippy::too_many_arguments, reason = "Direct row emission inputs without heap props")]
fn emit_hit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    hit: &kode_core::search::SearchHit,
    ordinal: usize,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
    replacement: &str,
) {
    let row_style = if ordinal == state.selected_index {
        context.styles.search_panel.find_result_row_selected
    } else {
        context.styles.search_panel.find_result_row
    };
    let snippet = if hit.snippet.is_empty() {
        hit.matched_text.as_str()
    } else {
        hit.snippet.as_ref()
    };
    let loc = format!("{}:{}", hit.path, hit.line);
    writer.begin_container(row_node, row_style);
    if let Some(route) = actions.open_location_route {
        let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
        writer.on_click(route.bind(loc_id));
    }
    writer.text_styled(
        row_node.child(1),
        context.styles.search_panel.find_result_loc,
        &loc,
    );
    writer.text_styled(
        row_node.child(2),
        context.styles.search_panel.find_result_snippet,
        snippet,
    );
    if state.replace_mode {
        let preview = build_modal_row_replace_preview(
            state.query,
            replacement,
            &hit.matched_text,
            ReplacePreviewOptions {
                case_sensitive: context.shell.search_case_sensitive,
                is_regex: context.shell.search_regex,
                preserve_case: state.view_state.replace.preserve_case,
            },
        );
        let old_lbl = format!("  {} → ", preview.old_text);
        writer.text_styled(row_node.child(3), context.styles.text.error, &old_lbl);
        writer.text_styled(
            row_node.child(4),
            context.styles.text.accent,
            &preview.new_text,
        );
    }
    writer.end();
}

/// Emits a non-clipping vertical padding spacer inside the match-list column.
fn emit_vertical_spacer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    spacer_node: NodeKey,
    height_px: f32,
) {
    writer.begin_container(spacer_node, context.styles.shell.frame.spacer);
    apply_fixed_h(writer, height_px);
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::search::SearchHit;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
    use kpui::style::{Overflow, OverflowAxes};
    use std::sync::Arc;

    fn mk_hit(path: &str, line: u64) -> SearchHit {
        SearchHit {
            path: path.to_owned(),
            line,
            column: 1,
            matched_text: "check".to_owned(),
            snippet: Arc::from("Updated readme for summarize check."),
            snippet_match_bytes: 29..34,
        }
    }

    #[test]
    fn visible_rows_respect_exact_header_and_hit_heights_across_ui_fonts() {
        let hits = vec![
            mk_hit("notes.txt", 1),
            mk_hit("README.md", 3),
            mk_hit("src/a.rs", 5),
            mk_hit("src/b.rs", 7),
            mk_hit("src/c.rs", 9),
        ];
        let rows = grouped::build_grouped_result_rows(&hits);
        for ui_font in 12_u8..=16 {
            let (header_h, hit_h) = results_row_heights_px(ui_font);
            for results_h in [100.0_f32, 160.0, 197.0, 220.0] {
                let count = compute_visible_rows(&rows, results_h, ui_font);
                let total_h: f32 = rows
                    .iter()
                    .take(count)
                    .map(|row| match row {
                        FindResultRow::FileHeader { .. } => header_h,
                        FindResultRow::Hit { .. } => hit_h,
                    })
                    .sum();
                assert!(
                    total_h + RESULTS_PAD_Y_PX * 2.0 <= results_h + 0.01,
                    "ui_font={ui_font} results_h={results_h}: {total_h} + pad exceeded viewport"
                );
                if count > 0 && count < rows.len() {
                    assert!(
                        matches!(rows[count - 1], FindResultRow::Hit { .. }),
                        "ui_font={ui_font} results_h={results_h}: trailing orphan header"
                    );
                }
            }
        }
    }

    #[derive(Debug)]
    struct ClipTestHost {
        window_id: WindowId,
        viewport: Size<Px>,
        platform: kpui::platform::MockPlatformHost,
    }

    impl kpui::host::RuntimeHost for ClipTestHost {
        fn window_id(&self) -> Option<WindowId> {
            Some(self.window_id)
        }
        fn viewport(&self) -> Size<Px> {
            self.viewport
        }
        fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
            kpui::prelude::ScaleFactor::STANDARD_1X
        }
        fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> {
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

    impl crate::fixture::host::HitTestHostExt for ClipTestHost {}

    fn poll_search_hits(session: &mut crate::fixture::WorkbenchSession<ClipTestHost>, min_hits: usize) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let done = {
                let mut c = session.controller.borrow_mut();
                let _ = c.poll_async_services();
                c.search_hit_count() >= min_hits
            };
            if done {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn find_results_container_clips_overflow_in_both_normal_and_stale_states() {
        use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};

        let dir = std::env::temp_dir().join(format!("kode-w11-find-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        for name in ["notes.txt", "a.txt", "b.txt", "c.txt", "README.md"] {
            let _ = std::fs::write(dir.join(name), "Updated readme for summarize check.\n");
        }
        let mut platform = MockPlatformHost::new();
        let window = platform
            .create_window(WindowConfig::new("find-clip", Size::new(Px(1280.0), Px(820.0))))
            .unwrap_or_else(|e| panic!("window create failed: {e}"));
        let host = ClipTestHost {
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

        platform.push_event(PlatformEvent::KeyInput { window, virtual_key: 0x46, pressed: true, modifiers: 0x0003 });
        platform.push_event(PlatformEvent::TextInput { window, text: "check".to_owned(), from_ime: false });
        platform.push_event(PlatformEvent::CloseRequested { window });
        session.runtime.run_until_close().unwrap_or_else(|e| panic!("run failed: {e}"));
        poll_search_hits(&mut session, 5);
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));

        let root_key = crate::workbench_app::emit::common::key("kode/overlay/find_in_files");
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or_else(|| panic!("missing overlay slots"));
        let results_slot = slots
            .iter()
            .find(|slot| slot.key == root_key.child(10))
            .unwrap_or_else(|| panic!("missing find results slot"));
        let style = session
            .runtime
            .style_table()
            .get(results_slot.style)
            .unwrap_or_else(|e| panic!("missing style: {e}"));
        assert_eq!(style.layout().overflow(), OverflowAxes::all(Overflow::Clip));

        let emitted_rows = slots
            .iter()
            .filter(|slot| (0_u64..20).any(|i| slot.key == root_key.child(100 + i)))
            .count();
        let geom = super::super::FindDialogGeometry::default_for_viewport(1280.0, 820.0);
        let results_h = ((geom.height.min(560.0) - 123.0).max(160.0) * super::super::RESULTS_SPLIT_RATIO).floor();
        let hits: Vec<SearchHit> = ["notes.txt", "a.txt", "b.txt", "c.txt", "README.md"]
            .into_iter()
            .map(|p| mk_hit(p, 1))
            .collect();
        let expected_rows = compute_visible_rows(&grouped::build_grouped_result_rows(&hits), results_h, 13);
        assert!(emitted_rows <= expected_rows);
        assert!(slots.iter().any(|s| s.key == root_key.child(98)) && slots.iter().any(|s| s.key == root_key.child(99)));
        assert_hit_row_clipped_and_ellipsized(slots, session.runtime.style_table(), root_key);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn assert_hit_row_clipped_and_ellipsized(
        slots: &[kpui::kernel::Slot],
        table: &kpui::style::StyleTable,
        root_key: NodeKey,
    ) {
        let hit_row_slot = slots
            .iter()
            .find(|s| {
                (0_u64..20).any(|i| s.key == root_key.child(100 + i))
                    && slots
                        .iter()
                        .find(|c| c.key == s.key.child(2))
                        .and_then(|c| table.get(c.style).ok())
                        .is_some_and(|st| {
                            st.layout().text_overflow() == kpui::style::TextOverflow::Ellipsis
                        })
            })
            .unwrap_or_else(|| panic!("expected clipped ellipsized Find in Files hit row"));
        let hit_row_style = table
            .get(hit_row_slot.style)
            .unwrap_or_else(|e| panic!("missing hit row style: {e}"));
        assert_eq!(hit_row_style.layout().overflow(), OverflowAxes::all(Overflow::Clip));
        assert!(
            hit_row_style.layout().padding().right.0 >= 8.0,
            "Find in Files hit row must reserve right padding: {:?}",
            hit_row_style.layout().padding()
        );
        let snippet_slot = slots
            .iter()
            .find(|s| s.key == hit_row_slot.key.child(2))
            .unwrap_or_else(|| panic!("missing snippet slot"));
        let snippet_style = table
            .get(snippet_slot.style)
            .unwrap_or_else(|e| panic!("missing snippet style: {e}"));
        assert_eq!(snippet_style.layout().overflow(), OverflowAxes::all(Overflow::Clip));
        assert_eq!(
            snippet_style.layout().text_overflow(),
            kpui::style::TextOverflow::Ellipsis
        );
        assert_eq!(
            snippet_style.paint().white_space(),
            kpui::types::WhiteSpace::NoWrap
        );
    }

    #[test]
    fn dimmed_results_style_has_flex_col_and_overflow_clip() {
        let dir = std::env::temp_dir().join(format!("kode-w11-dim-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("a.rs"), "fn check() {}\n");
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let dimmed_count = (0..session.runtime.style_table().len())
            .filter_map(|i| session.runtime.style_table().get(kpui::prelude::StyleId(i as u32)).ok())
            .filter(|entry| {
                (entry.paint().opacity() - crate::search_panel::view_state::SEARCH_DIM_OPACITY).abs()
                    < 0.01
            })
            .map(|entry| {
                assert_eq!(
                    entry.layout().overflow(),
                    OverflowAxes::all(Overflow::Clip),
                    "dimmed_results style must set Overflow::Clip"
                );
                assert_eq!(
                    entry.layout().display(),
                    kpui::prelude::DisplayMode::FlexCol,
                    "dimmed_results style must use FlexCol"
                );
            })
            .count();
        assert!(dimmed_count >= 1, "expected dimmed_results style in style table");
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
