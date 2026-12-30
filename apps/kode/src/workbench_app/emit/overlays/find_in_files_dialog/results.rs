// @author kongweiguang
#![deny(unsafe_code)]

//! Dense single-line match list emitter for the compact Find/Replace in Files modal.
//!
//! Renders flat `24px` rows with trimmed snippets, crisp amber/gold match highlight boxes, optional
//! inline `-> replacement` previews, right-aligned shortened `relative/path  lineNum` metadata,
//! and a full-width solid accent selection bar on the active row.

use kode_core::search::SearchHit;
use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextHighlightKind, TextPaintSpan};

use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_modal_row_replace_preview,
};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::geometry::TREE_ROW;

use super::inputs::apply_fixed_h;
use super::{FindDialogActions, FindInFilesDialogState, is_results_updating};

/// Vertical padding above and below rows so no item touches the adjacent divider lines.
pub(super) const RESULTS_PAD_Y_PX: f32 = 4.0;
/// Maximum character budget for right-aligned relative paths before middle-ellipsis shortening.
const MAX_RIGHT_PATH_CHARS: usize = 32;
/// Maximum leading characters kept before the match pill when windowing long lines.
const MAX_LEAD_CHARS: usize = 40;

/// Returns the fixed dense single-line hit row height matching `chrome::layout::docks`.
#[must_use]
pub(super) fn results_row_height_px(ui_font_size: u8) -> f32 {
    let metrics = tokens::ui_scale_metrics(ui_font_size);
    TREE_ROW.max(metrics.tree_row_height_px)
}

/// Counts how many `24px` single-line hit rows fit strictly inside `results_h`.
#[must_use]
pub(super) fn compute_visible_rows(total_hits: usize, results_h: f32, ui_font_size: u8) -> usize {
    if total_hits == 0 || !results_h.is_finite() {
        return 0;
    }
    let row_h = results_row_height_px(ui_font_size);
    let available_h = (results_h - RESULTS_PAD_Y_PX * 2.0).max(0.0);
    let fit = ((available_h + 0.01) / row_h).floor().max(0.0) as usize;
    fit.min(total_hits)
}

/// Shortens long workspace-relative paths with a middle ellipsis (`dir/.../file.rs`).
#[must_use]
pub(super) fn shorten_relative_path(path: &str, max_chars: usize) -> String {
    let norm = path.replace('\\', "/");
    if norm.chars().count() <= max_chars {
        return norm;
    }
    let mut parts = norm.split('/');
    let first = parts.next().unwrap_or("");
    let last = norm.rsplit('/').next().unwrap_or(&norm);
    if first != last && !first.is_empty() {
        let candidate = format!("{first}/…/{last}");
        if candidate.chars().count() <= max_chars {
            return candidate;
        }
    }
    let keep = max_chars.saturating_sub(1);
    let tail: String = last
        .chars()
        .rev()
        .take(keep)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{tail}")
}

/// Trims leading whitespace and windows long lines around `match_bytes` so the match pill stays visible.
#[must_use]
pub(super) fn prepare_snippet(
    raw_snippet: &str,
    match_bytes: std::ops::Range<usize>,
) -> (String, Option<(usize, usize)>) {
    let trimmed_start = raw_snippet.len() - raw_snippet.trim_start().len();
    let base = raw_snippet.trim_start();
    let adj = if match_bytes.start >= trimmed_start
        && match_bytes.end <= raw_snippet.len()
        && match_bytes.start < match_bytes.end
    {
        let s = match_bytes.start - trimmed_start;
        let e = match_bytes.end - trimmed_start;
        (base.is_char_boundary(s) && base.is_char_boundary(e)).then_some((s, e))
    } else {
        None
    };
    let Some((ms, me)) = adj else {
        return (base.to_owned(), None);
    };
    let lead_chars = base[..ms].chars().count();
    if lead_chars <= MAX_LEAD_CHARS {
        return (base.to_owned(), Some((ms, me)));
    }
    let skip_chars = lead_chars - MAX_LEAD_CHARS;
    let cut_byte = base
        .char_indices()
        .nth(skip_chars)
        .map_or(0, |(idx, _)| idx);
    let prefix = "…";
    let out = format!("{prefix}{}", &base[cut_byte..]);
    let new_s = prefix.len() + (ms - cut_byte);
    let new_e = prefix.len() + (me - cut_byte);
    (out, Some((new_s, new_e)))
}

/// Emits the clipped dense single-line match-list viewport with scroll window anchored to selection.
pub(super) fn emit_dialog_results(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
    results_h: f32,
    card_w: f32,
) {
    let list_style = if is_results_updating(context.view.search.state, state) {
        context.styles.search_panel.dimmed_results
    } else {
        context.styles.shell.dock.body
    };
    writer.begin_container(node.child(10), list_style);
    apply_fixed_h(writer, results_h);
    emit_vertical_spacer(writer, context, node.child(98), RESULTS_PAD_Y_PX);
    if state.hits.is_empty() {
        if state.regex_error.is_none() {
            writer.container(node.child(100), context.styles.shell.dock.tree_row, |rw| {
                let empty = crate::workbench_app::i18n::tr("common-find-empty");
                rw.text_styled(node.child(101), context.styles.text.dim, &empty);
            });
        }
        emit_vertical_spacer(writer, context, node.child(99), RESULTS_PAD_Y_PX);
        writer.end();
        return;
    }
    let ui_font_size = context.shell.settings.v5.ui_font_size;
    let row_h = results_row_height_px(ui_font_size);
    let visible = compute_visible_rows(state.hits.len(), results_h, ui_font_size).max(1);
    let start = if state.selected_index >= visible {
        (state.selected_index + 1 - visible).min(state.hits.len().saturating_sub(visible))
    } else {
        0
    };
    let replacement = state.view_state.replace.replacement.as_str();
    for (slot, (ordinal, hit)) in state
        .hits
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .enumerate()
    {
        emit_hit_row(
            writer,
            context,
            node.child(100 + slot as u64),
            hit,
            ordinal,
            state,
            actions,
            replacement,
            row_h,
            card_w,
        );
    }
    emit_vertical_spacer(writer, context, node.child(99), RESULTS_PAD_Y_PX);
    writer.end();
}

/// Emits one dense `24px` match row: snippet + amber match pill on left, shortened `path  line` on right.
#[allow(clippy::too_many_arguments, reason = "Direct row emission inputs without heap props")]
fn emit_hit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    hit: &SearchHit,
    ordinal: usize,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
    replacement: &str,
    row_h: f32,
    card_w: f32,
) {
    let selected = ordinal == state.selected_index;
    let row_style = if selected {
        context.styles.search_panel.find_result_row_selected
    } else {
        context.styles.search_panel.find_result_row
    };
    writer.begin_container(row_node, row_style);
    apply_fixed_h(writer, row_h);
    if let Some(route) = actions.open_location_route {
        let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
        writer.on_click(route.bind(loc_id));
    }
    // Paint a full-width edge-to-edge solid blue selection bar behind the active row contents.
    if selected {
        let bar_node = row_node.child(9);
        writer.begin_container(bar_node, context.styles.shell.editor.seg_btn_active);
        let _ = kpui::kit::LocalOffset::apply_box(writer, -12.0, 0.0, card_w + 28.0, row_h);
        writer.end();
    }
    let raw_snippet = if hit.snippet.is_empty() {
        hit.matched_text.as_str()
    } else {
        hit.snippet.as_ref()
    };
    let (base_snippet, match_span) = prepare_snippet(raw_snippet, hit.snippet_match_bytes.clone());
    let mut display_snippet = base_snippet;
    if state.replace_mode && !replacement.is_empty() {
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
        display_snippet.push_str("  → ");
        display_snippet.push_str(&preview.new_text);
    }
    emit_snippet_text(writer, context, row_node.child(2), &display_snippet, match_span, selected);
    let short_path = shorten_relative_path(&hit.path, MAX_RIGHT_PATH_CHARS);
    let loc_label = format!("{short_path}  {}", hit.line);
    writer.text_styled(
        row_node.child(1),
        if selected {
            context.styles.text.white
        } else {
            context.styles.text.muted
        },
        &loc_label,
    );
    writer.end();
}

/// Emits the growing, clipped snippet node with crisp foreground contrast and match highlight.
fn emit_snippet_text(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    display_snippet: &str,
    match_span: Option<(usize, usize)>,
    selected: bool,
) {
    // Keep child(2) on `find_result_snippet` for both selected and unselected rows so the
    // snippet always grows, clips, and ellipsizes identically, pinning `path  line` right.
    let snippet_style = context.styles.search_panel.find_result_snippet;
    let fg_override = if selected {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    if let Ok(end) = u32::try_from(display_snippet.len())
        && end > 0
    {
        let span = [TextPaintSpan::new(0, end, fg_override)];
        writer.text_spans(node, display_snippet, &span, snippet_style);
    } else {
        writer.text_styled(node, snippet_style, display_snippet);
    }
    // Selected rows use a crisp white underline instead of a translucent amber pill so the
    // active accent fill never turns muddy and keeps WCAG AA contrast across all 12 themes.
    let (hl_style, hl_kind) = if selected {
        (context.styles.text.white, TextHighlightKind::Underline)
    } else {
        (
            context.styles.search_panel.match_highlight_bg,
            TextHighlightKind::Background,
        )
    };
    if let Some((ms, me)) = match_span
        && me <= display_snippet.len()
        && display_snippet.is_char_boundary(ms)
        && display_snippet.is_char_boundary(me)
        && let (Ok(s), Ok(e)) = (u32::try_from(ms), u32::try_from(me))
        && let Ok(hl) = TextHighlight::new_checked(s, e, hl_style, hl_kind)
    {
        writer.text_highlights(&[hl]);
    }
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
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
    use kpui::style::{Overflow, OverflowAxes};
    use std::sync::Arc;

    fn mk_hit(path: &str, line: u64) -> SearchHit {
        SearchHit {
            path: path.to_owned(),
            line,
            column: 1,
            matched_text: "check".to_owned(),
            snippet: Arc::from("    Updated readme for summarize check."),
            snippet_match_bytes: 33..38,
        }
    }

    #[test]
    fn visible_rows_fit_dense_single_line_hits_across_ui_fonts() {
        for ui_font in 12_u8..=16 {
            let row_h = results_row_height_px(ui_font);
            for results_h in [100.0_f32, 160.0, 172.0, 220.0] {
                let count = compute_visible_rows(20, results_h, ui_font);
                assert!(
                    (count as f32) * row_h + RESULTS_PAD_Y_PX * 2.0 <= results_h + 0.01,
                    "ui_font={ui_font} results_h={results_h}: {count} rows exceeded viewport"
                );
            }
        }
    }

    #[test]
    fn shorten_path_and_prepare_snippet_preserve_match_pill_visibility() {
        assert_eq!(shorten_relative_path("src/lib.rs", 32), "src/lib.rs");
        let shortened = shorten_relative_path("crates/very/deep/nested/folder/module/file_name.rs", 28);
        assert!(shortened.contains("…") && shortened.ends_with("file_name.rs"), "{shortened}");

        let (trimmed, span) = prepare_snippet("    let check = 1;", 8..13);
        assert_eq!(trimmed, "let check = 1;");
        let (s, e) = span.expect("match span");
        assert_eq!(&trimmed[s..e], "check");

        let long = format!("{}target_tok end", "x".repeat(80));
        let (win, wspan) = prepare_snippet(&long, 80..90);
        assert!(win.starts_with('…'));
        let (ws, we) = wspan.expect("windowed span");
        assert_eq!(&win[ws..we], "target_tok");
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
    fn find_results_emit_dense_single_line_clipped_rows_without_file_headers() {
        use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};

        let dir = std::env::temp_dir().join(format!("kode-w27-find-clip-{}", std::process::id()));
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

        // Exactly 5 dense hit rows (zero separate file header rows!).
        let emitted_rows = slots
            .iter()
            .filter(|slot| (0_u64..20).any(|i| slot.key == root_key.child(100 + i)))
            .count();
        assert_eq!(emitted_rows, 5, "expected 5 flat dense rows without file headers");
        // Active selected row (row 0) emits solid blue selection background bar at child(9).
        assert!(
            slots.iter().any(|s| s.key == root_key.child(100).child(9)),
            "selected row must emit full-width solid selection background bar"
        );
        // Spacers remain present.
        assert!(slots.iter().any(|s| s.key == root_key.child(98)) && slots.iter().any(|s| s.key == root_key.child(99)));
        let _ = mk_hit("a.rs", 1);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dimmed_results_style_has_flex_col_and_overflow_clip() {
        let dir = std::env::temp_dir().join(format!("kode-w27-dim-clip-{}", std::process::id()));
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
                assert_eq!(entry.layout().overflow(), OverflowAxes::all(Overflow::Clip));
                assert_eq!(entry.layout().display(), kpui::prelude::DisplayMode::FlexCol);
            })
            .count();
        assert!(dimmed_count >= 1, "expected dimmed_results style in style table");
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
