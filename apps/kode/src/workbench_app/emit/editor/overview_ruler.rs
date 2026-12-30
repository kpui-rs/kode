// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `14px` right-edge editor overview ruler and scrollbar track powered by `kpui::kit::OverviewRuler`.
//!
//! Displays diagnostics (error/warning), active Find-in-file matches, and live Git gutter diff
//! hunks (added/modified/deleted) inside the same single `14px` track as `emit_scrollbar`.
//! Passes `viewport: None` so only ONE draggable scrollbar thumb exists (zero duplicate thumbs).
//! A fixed 64-bucket stack array caps emitted vector marks and hit targets at `<= 64` even on
//! 20,000+ line files in `O(N)` time and `O(1)` extra memory, merging nearby lines by highest
//! severity so clicking always jumps to the most important line in that band.

use kpui::kit::{OverviewMark, OverviewRuler, OverviewRulerStyles};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter};
use kpui::types::Color;

use super::find_bar_layout;
use super::gutter_bars::{GitGutterSnapshot, GitLineStatus};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::theme::ThemeColors;

/// Fixed width of the unified right-edge scrollbar and overview mark track (`14.0 px`).
pub(crate) const OVERVIEW_SCROLLBAR_WIDTH_PX: f32 = 14.0;
/// Maximum bucketed marks emitted per frame so massive files stay bounded (`<= 64`).
pub(crate) const MAX_EDITOR_OVERVIEW_MARKS: usize = 64;
/// Minimum rendered height of one overview mark band in logical pixels.
pub(crate) const MIN_EDITOR_OVERVIEW_MARK_H_PX: f32 = 3.0;
/// Warm gold marker tint for active Find-in-file hits on dark surfaces.
const SEARCH_MATCH_GOLD_DARK: Color = Color::from_rgba8_unpremultiplied(0xE8, 0xB8, 0x4B, 0xFF);
/// Warm amber-gold marker tint for active Find-in-file hits on light surfaces.
const SEARCH_MATCH_GOLD_LIGHT: Color = Color::from_rgba8_unpremultiplied(0xC4, 0x8A, 0x18, 0xFF);

/// Priority-ordered mark categories (later variants win when multiple marks share one bucket).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EditorOverviewMarkKind {
    GitAdded,
    GitModified,
    GitDeleted,
    SearchMatch,
    DiagnosticWarning,
    DiagnosticError,
}

/// Merged mark bucket spanning one or more 1-based document lines within a pixel band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorOverviewBucket {
    pub(crate) start_line: u64,
    pub(crate) end_line: u64,
    pub(crate) kind: EditorOverviewMarkKind,
    pub(crate) count: usize,
}

/// Pure inputs used to construct the live editor `OverviewRuler` without touching frame state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorOverviewInput<'a> {
    pub(crate) total_lines: usize,
    pub(crate) visible_rows: usize,
    pub(crate) total_display_rows: usize,
    pub(crate) track_height_px: f32,
    pub(crate) diagnostics: &'a [ProblemItemView],
    pub(crate) find_active: bool,
    pub(crate) find_match_lines: &'a [u64],
    pub(crate) git_gutter: Option<&'a GitGutterSnapshot>,
}

/// Maps a 1-based document line to a quantized pixel Y offset along `track_height_px`.
#[cfg(test)]
#[must_use]
pub(crate) fn marker_top_px(line: u64, total_lines: usize, track_height_px: f32) -> f32 {
    if line == 0 || total_lines == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return 0.0;
    }
    let ratio = ((line.saturating_sub(1) as f32) / total_lines.max(1) as f32).clamp(0.0, 1.0);
    (ratio * (track_height_px - 2.0).max(0.0)).round()
}

/// Maps a 1-based document line into a bucket index in `0..bucket_count`.
#[inline]
fn line_to_bucket(line: u64, total_lines: usize, bucket_count: usize) -> usize {
    let denom = total_lines.max(1) as f32;
    let frac = ((line.saturating_sub(1) as f32) / denom).clamp(0.0, 1.0);
    let idx = (frac * bucket_count as f32).floor() as usize;
    idx.min(bucket_count.saturating_sub(1))
}

/// Computes the 1-based inclusive line range belonging to `bucket` within `total_lines`.
#[inline]
fn bucket_line_bounds(bucket: usize, total_lines: usize, bucket_count: usize) -> (u64, u64) {
    let total = total_lines.max(1) as u64;
    let start = ((bucket as u64 * total) / bucket_count as u64).saturating_add(1).min(total);
    let end = (((bucket as u64 + 1) * total) / bucket_count as u64)
        .max(start)
        .min(total);
    (start, end)
}

/// Inserts a 1-based line range into the fixed 64-bucket array, upgrading by priority.
fn insert_range(
    buckets: &mut [Option<EditorOverviewBucket>; MAX_EDITOR_OVERVIEW_MARKS],
    start_line: u64,
    end_line: u64,
    kind: EditorOverviewMarkKind,
    total_lines: usize,
) {
    if total_lines == 0 || start_line == 0 {
        return;
    }
    let max_line = total_lines as u64;
    let s = start_line.clamp(1, max_line);
    let e = end_line.max(s).clamp(s, max_line);
    let b0 = line_to_bucket(s, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
    let b1 = line_to_bucket(e, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
    for (bucket_idx, slot) in buckets.iter_mut().enumerate().take(b1 + 1).skip(b0) {
        let (bs, be) = bucket_line_bounds(bucket_idx, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
        let seg_s = if bucket_idx == b0 { s } else { bs };
        let seg_e = if bucket_idx == b1 { e } else { be };
        match slot {
            None => {
                *slot = Some(EditorOverviewBucket {
                    start_line: seg_s,
                    end_line: seg_e,
                    kind,
                    count: 1,
                });
            }
            Some(existing) => {
                existing.count = existing.count.saturating_add(1);
                if kind > existing.kind {
                    existing.kind = kind;
                    existing.start_line = seg_s;
                    existing.end_line = seg_e;
                } else if kind == existing.kind {
                    existing.start_line = existing.start_line.min(seg_s);
                    existing.end_line = existing.end_line.max(seg_e);
                }
            }
        }
    }
}

/// Buckets diagnostics, active Find matches, and Git gutter hunks into `<= 64` merged marks.
#[must_use]
pub(crate) fn bucket_overview_marks(input: &EditorOverviewInput<'_>) -> Vec<EditorOverviewBucket> {
    if input.total_lines == 0 || !input.track_height_px.is_finite() || input.track_height_px <= 0.0 {
        return Vec::new();
    }
    let mut buckets: [Option<EditorOverviewBucket>; MAX_EDITOR_OVERVIEW_MARKS] =
        [None; MAX_EDITOR_OVERVIEW_MARKS];

    if let Some(snapshot) = input.git_gutter {
        let hunks = snapshot.hunks();
        if !hunks.is_empty() {
            for hunk in hunks {
                insert_range(&mut buckets, hunk.start_line, hunk.end_line, git_status_mark_kind(hunk.status), input.total_lines);
            }
        } else {
            for (line, status) in snapshot.lines_with_status() {
                insert_range(&mut buckets, line, line, git_status_mark_kind(status), input.total_lines);
            }
        }
    }
    if input.find_active {
        for &line in input.find_match_lines {
            insert_range(&mut buckets, line, line, EditorOverviewMarkKind::SearchMatch, input.total_lines);
        }
    }
    for diagnostic in input.diagnostics {
        let kind = if diagnostic.is_error { EditorOverviewMarkKind::DiagnosticError } else { EditorOverviewMarkKind::DiagnosticWarning };
        insert_range(&mut buckets, diagnostic.line, diagnostic.line, kind, input.total_lines);
    }

    buckets.into_iter().flatten().collect()
}

/// Resolves a Git gutter status to its overview ruler mark priority category.
#[inline]
const fn git_status_mark_kind(status: GitLineStatus) -> EditorOverviewMarkKind {
    match status {
        GitLineStatus::Added => EditorOverviewMarkKind::GitAdded,
        GitLineStatus::Modified => EditorOverviewMarkKind::GitModified,
        GitLineStatus::Deleted => EditorOverviewMarkKind::GitDeleted,
    }
}

/// Returns whether the active theme palette represents a dark appearance.
#[inline]
fn is_dark_theme(colors: ThemeColors) -> bool {
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    luma < 128.0
}

/// Maps an editor overview mark kind onto its theme-aware indicator color.
#[must_use]
pub(crate) fn overview_mark_color(kind: EditorOverviewMarkKind, colors: ThemeColors) -> Color {
    match kind {
        EditorOverviewMarkKind::DiagnosticError => colors.err,
        EditorOverviewMarkKind::DiagnosticWarning => colors.warn,
        EditorOverviewMarkKind::SearchMatch => {
            if is_dark_theme(colors) {
                SEARCH_MATCH_GOLD_DARK
            } else {
                SEARCH_MATCH_GOLD_LIGHT
            }
        }
        EditorOverviewMarkKind::GitAdded => colors.git_a,
        EditorOverviewMarkKind::GitModified => colors.git_m,
        EditorOverviewMarkKind::GitDeleted => colors.git_d,
    }
}

/// Formats a concise screen-reader label describing one clickable overview mark.
fn format_mark_a11y(bucket: EditorOverviewBucket) -> String {
    let noun = match bucket.kind {
        EditorOverviewMarkKind::DiagnosticError => "Error",
        EditorOverviewMarkKind::DiagnosticWarning => "Warning",
        EditorOverviewMarkKind::SearchMatch => "Match",
        EditorOverviewMarkKind::GitAdded => "Added",
        EditorOverviewMarkKind::GitModified => "Modified",
        EditorOverviewMarkKind::GitDeleted => "Deleted",
    };
    if bucket.count > 1 {
        format!("{noun} line {} ({} marks)", bucket.start_line, bucket.count)
    } else {
        format!("{noun} line {}", bucket.start_line)
    }
}

/// Builds the live editor `OverviewRuler` model, returning `None` when a calm file has no marks
/// and fits entirely inside the viewport.
#[must_use]
pub(crate) fn build_editor_overview_ruler(
    input: &EditorOverviewInput<'_>,
    colors: ThemeColors,
    jump_route: Route<u64>,
) -> Option<OverviewRuler> {
    let buckets = bucket_overview_marks(input);
    if buckets.is_empty() && input.total_display_rows <= input.visible_rows {
        return None;
    }
    if input.total_lines == 0 || !input.track_height_px.is_finite() || input.track_height_px <= 0.0
    {
        return None;
    }
    let denom = input.total_lines.max(1) as f32;
    let marks = buckets
        .into_iter()
        .map(|bucket| {
            let start_frac = (bucket.start_line.saturating_sub(1) as f32 / denom).clamp(0.0, 1.0);
            let end_frac = (bucket.end_line as f32 / denom).clamp(start_frac, 1.0);
            OverviewMark::new(
                start_frac,
                end_frac,
                overview_mark_color(bucket.kind, colors),
            )
            .with_a11y_label(format_mark_a11y(bucket))
            .with_action(jump_route.bind(bucket.start_line))
        })
        .collect();

    // Omit `OverviewViewport` so `emit_scrollbar` owns the single draggable thumb in this track.
    Some(
        OverviewRuler::new(marks)
            .with_a11y_label("Editor overview ruler")
            .with_width_px(OVERVIEW_SCROLLBAR_WIDTH_PX)
            .with_min_mark_height_px(MIN_EDITOR_OVERVIEW_MARK_H_PX),
    )
}

/// Emits the unified `14px` track background, `1px` left divider hairline, and clickable marks.
pub(super) fn emit_editor_overview_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    visible_lines: usize,
    total_rows: usize,
) {
    let total_lines = context.view.editor_total_lines as usize;
    let track_h =
        (visible_lines.max(1) as f32 * context.editor_font_tier.row_height_px.max(12.0)).max(24.0);
    let active_view_raw = context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .map_or(u64::MAX, |tab| tab.view_id.raw());
    let find_active = (context.shell.w6.find_replace.open || context.shell.w6.find_open)
        && find_bar_layout::status_matches_active_view(
            context.shell.w6.find_replace.match_view_raw,
            active_view_raw,
        );
    let input = EditorOverviewInput {
        total_lines,
        visible_rows: visible_lines,
        total_display_rows: total_rows,
        track_height_px: track_h,
        diagnostics: &context.view.problems_current,
        find_active,
        find_match_lines: &context.shell.w6.find_replace.match_lines,
        git_gutter: super::gutter_diff::active_git_gutter(context),
    };
    let colors = context.shell.theme.colors();
    let Some(ruler) = build_editor_overview_ruler(&input, colors, context.routes.jump_to_line)
    else {
        return;
    };
    let fit_style = context.styles.shell.frame.fit_row;
    let track_style = context.styles.shell.editor.overview_ruler_track;
    let ruler_styles = OverviewRulerStyles::uniform(fit_style)
        .with_container(fit_style)
        .with_mark_hit(fit_style)
        .with_mark_canvas(fit_style)
        .with_viewport_canvas(fit_style);

    writer.begin_container(parent, track_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        OVERVIEW_SCROLLBAR_WIDTH_PX,
        track_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    if !ruler.marks().is_empty() || ruler.viewport().is_some() {
        ruler.emit(writer, parent.child(2), track_h, ruler_styles);
    }
    writer.end();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::workbench_app::emit::editor::gutter_bars::GitHunkInfo;
    use crate::workbench_app::theme::UiTheme;

    fn diag(line: u64, is_error: bool) -> ProblemItemView {
        ProblemItemView {
            path: "big.rs".to_owned(),
            line,
            column: 1,
            message: "msg".to_owned(),
            is_error,
            severity: if is_error {
                crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Error
            } else {
                crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Warning
            },
        }
    }

    fn test_route() -> Route<u64> {
        let mut registry = kpui::kernel::Registry::new();
        let domain = registry
            .domain(
                kpui::kernel::ValueState(0_u64),
                (|_: &mut kpui::kernel::ValueState<u64>, _: u64, _: &mut kpui::kernel::Tx| Ok(()))
                    as kpui::kernel::Reducer<kpui::kernel::ValueState<u64>, u64>,
            )
            .unwrap_or_else(|e| panic!("domain: {e:?}"));
        registry
            .route(domain.mailbox(), |v: u64| v)
            .unwrap_or_else(|e| panic!("route: {e:?}"))
    }

    #[test]
    fn marker_positions_are_monotonic_and_bounded() {
        let y0 = marker_top_px(1, 100, 202.0);
        let y1 = marker_top_px(51, 100, 202.0);
        let y2 = marker_top_px(100, 100, 202.0);
        assert_eq!(y0, 0.0);
        assert!(y0 < y1 && y1 < y2);
        assert!(y2 <= 200.0);
        assert_eq!(marker_top_px(0, 100, 202.0), 0.0);
        assert_eq!(marker_top_px(10, 0, 202.0), 0.0);
        assert_eq!(marker_top_px(10, 100, f32::NAN), 0.0);
    }

    #[test]
    fn perf_20000_marks_bucket_under_cap_with_priority_and_click_routing() {
        let total = 20_000_usize;
        let diags: Vec<ProblemItemView> = (1..=200)
            .map(|i| diag(i * 100, i == 50))
            .collect();
        let finds: Vec<u64> = (1..=5_000).map(|i| i * 4).collect();
        let mut statuses = BTreeMap::new();
        for line in (1_u64..=20_000).step_by(10) {
            statuses.insert(line, GitLineStatus::Added);
        }
        let hunk = GitHunkInfo {
            start_line: 10,
            end_line: 20,
            status: GitLineStatus::Modified,
            removed_lines: vec!["old".to_owned()],
            added_lines: vec!["new".to_owned()],
        };
        let snap = GitGutterSnapshot::new(0, 0, statuses).with_hunks(vec![hunk]);
        let input = EditorOverviewInput {
            total_lines: total,
            visible_rows: 40,
            total_display_rows: total,
            track_height_px: 800.0,
            diagnostics: &diags,
            find_active: true,
            find_match_lines: &finds,
            git_gutter: Some(&snap),
        };
        let route = test_route();
        let dark = UiTheme::Dark.colors();
        let ruler = build_editor_overview_ruler(&input, dark, route)
            .unwrap_or_else(|| panic!("expected overview ruler"));
        assert!(ruler.marks().len() <= MAX_EDITOR_OVERVIEW_MARKS);
        assert_eq!(ruler.width_px(), OVERVIEW_SCROLLBAR_WIDTH_PX);
        assert!(
            ruler.marks().iter().any(|m| m.color() == dark.err && m.action() == Some(route.bind(5_000))),
            "expected highest-priority red error mark to preserve jump target line 5000"
        );
        assert!(
            ruler.viewport().is_none(),
            "editor overview ruler must omit viewport thumb so only emit_scrollbar renders one thumb"
        );
    }

    #[test]
    fn inactive_find_bar_hides_search_marks_and_clean_small_file_omits_ruler() {
        let finds = vec![5_u64, 15, 25];
        let route = test_route();
        let dark = UiTheme::Dark.colors();
        let inactive = EditorOverviewInput {
            total_lines: 30,
            visible_rows: 40,
            total_display_rows: 30,
            track_height_px: 600.0,
            diagnostics: &[],
            find_active: false,
            find_match_lines: &finds,
            git_gutter: None,
        };
        assert!(build_editor_overview_ruler(&inactive, dark, route).is_none());

        let active = EditorOverviewInput {
            find_active: true,
            ..inactive
        };
        let ruler = build_editor_overview_ruler(&active, dark, route)
            .unwrap_or_else(|| panic!("expected ruler when Find Bar is active"));
        assert_eq!(ruler.marks().len(), 3);
        assert!(ruler.marks().iter().all(|m| m.color() == SEARCH_MATCH_GOLD_DARK));
        assert_eq!(ruler.marks()[1].action(), Some(route.bind(15)));
    }

    #[test]
    fn unified_editor_right_edge_emits_single_14px_track_and_single_thumb() {
        use kpui::prelude::{HeadlessHost, LocalNodeKey, Px, Size, WindowId};
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w28-unified-{}-{nonce}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let src: String = (1..=200).map(|i| format!("let line_{i} = {i};\n")).collect();
        std::fs::write(dir.join("long.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(), crate::workbench_app::shell_state::SettingsState::default(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), &dir, WindowId::INVALID,
        ).unwrap_or_else(|e| panic!("{e}"));
        let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("long.rs");
        session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("{e}"));
        session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FocusEditor).unwrap_or_else(|e| panic!("{e}"));
        let surface = NodeKey::from_str("kode/editor/surface");
        let (sb_key, ruler_key) = (surface.child(30), surface.child(31));
        let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing editor slots"));
        assert!(slots.iter().any(|s| s.key == sb_key), "missing scrollbar track");
        assert!(slots.iter().any(|s| s.key == sb_key.child(1)), "missing single scrollbar thumb");
        assert!(slots.iter().any(|s| s.key == ruler_key), "missing unified 14px track");
        assert!(!slots.iter().any(|s| s.key == ruler_key.child(2).child(1)), "duplicate OverviewViewport thumb must not exist");
        let sb_ov = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(sb_key)).unwrap_or_else(|| panic!("missing scrollbar override"));
        let r_ov = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(ruler_key)).unwrap_or_else(|| panic!("missing ruler override"));
        assert!((r_ov.width_px() - OVERVIEW_SCROLLBAR_WIDTH_PX).abs() <= 0.5, "track width {} != 14.0", r_ov.width_px());
        let track_q = session.runtime.frame_plan().quads().iter().find(|q| (q.bounds[2] - OVERVIEW_SCROLLBAR_WIDTH_PX).abs() <= 0.5 && q.bounds[3] >= 100.0).map(|q| q.bounds).unwrap_or_else(|| panic!("missing 14px unified track quad"));
        let surface_x = crate::theme::metrics::STRIPE_W + crate::theme::metrics::LEFT_DOCK;
        let sb_abs_left = surface_x + sb_ov.offset_x_px();
        let sb_abs_right = sb_abs_left + sb_ov.width_px();
        assert!(sb_abs_left >= track_q[0] - 2.0 && sb_abs_right <= track_q[0] + track_q[2] + 2.0, "sb [{sb_abs_left}..{sb_abs_right}] outside 14px track [{}, {}]", track_q[0], track_q[0] + track_q[2]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
