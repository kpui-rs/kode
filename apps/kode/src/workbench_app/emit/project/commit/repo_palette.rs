// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic multi-repo palette, rounded vector chrome helpers, and custom toolbar icons
//! for the 1:1 Commit panel rework.

use std::f32::consts::FRAC_PI_2;

use kpui::prelude::{NodeKey, SlotWriter};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::widgets::apply_fixed_size;
use crate::workbench_app::emit::common::RenderContext;

/// Shared 10-color repository badge palette kept identical across Commit, Branch Popup, and Git Log.
pub(crate) const GIT_REPO_BADGE_PALETTE: [u32; 10] = [
    0xFF4D8A5A, 0xFF6E63B5, 0xFF3F8E85, 0xFF8C539E, 0xFF8D5E46,
    0xFF8A7643, 0xFF8A566B, 0xFF2B8C5B, 0xFF4C7BBF, 0xFF7D6E5D,
];

/// Exact 1:1 dark surface colors matching the reference Commit panel.
pub(crate) const COMMIT_COMPOSER_BG_DARK: Color = Color::from_rgba8_unpremultiplied(0x1E, 0x1F, 0x22, 0xFF);
pub(crate) const COMMIT_DIVIDER_DARK: Color = Color::from_rgba8_unpremultiplied(0x39, 0x3B, 0x40, 0xFF);
/// Higher-contrast vertical separator inside the Commit toolbar matching ref-1.
pub(crate) const COMMIT_TOOLBAR_DIVIDER_DARK: Color =
    Color::from_rgba8_unpremultiplied(0x52, 0x55, 0x5C, 0xFF);
pub(crate) const COMMIT_FOCUS_BLUE: Color = Color::from_rgba8_unpremultiplied(0x35, 0x74, 0xF0, 0xFF);
pub(crate) const COMMIT_SELECTED_UNFOCUSED_BLUE: Color =
    Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF);
pub(crate) const COMMIT_BRANCH_PILL_BG_DARK: Color =
    Color::from_rgba8_unpremultiplied(0x39, 0x3B, 0x40, 0xFF);

/// Converts an `0xAARRGGBB` literal into an unpremultiplied `Color`.
#[must_use]
pub(crate) const fn color_from_argb(argb: u32) -> Color {
    let a = ((argb >> 24) & 0xFF) as u8;
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    Color::from_rgba8_unpremultiplied(r, g, b, a)
}

/// Computes a deterministic repository badge color strictly from `repo_name` (FNV-1a lowercased).
///
/// Guarantees identical color squares across Commit Panel, Branch Popup, and Git Log regardless
/// of dirty-list filtering or scan order.
#[must_use]
pub(crate) fn repo_badge_color_u32(repo_name: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for b in repo_name.bytes() {
        h ^= u32::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(16_777_619);
    }
    GIT_REPO_BADGE_PALETTE[(h as usize) % GIT_REPO_BADGE_PALETTE.len()]
}

/// Computes a deterministic zero-collision repository badge color by indexing the sorted,
/// deduplicated lowercase workspace repository list (falling back to FNV-1a only when empty
/// or when `repo_name` is absent).
#[must_use]
pub(crate) fn repo_badge_color_for_names_u32(repo_name: &str, workspace_repos: &[&str]) -> u32 {
    if !workspace_repos.is_empty() {
        let mut names: Vec<String> = workspace_repos
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect();
        names.sort();
        names.dedup();
        let target = repo_name.to_ascii_lowercase();
        if let Ok(idx) = names.binary_search(&target) {
            return GIT_REPO_BADGE_PALETTE[idx % GIT_REPO_BADGE_PALETTE.len()];
        }
    }
    repo_badge_color_u32(repo_name)
}

/// Returns the workspace-indexed `Color` badge for `repo_name` using all discovered repos.
#[must_use]
pub(crate) fn repo_badge_color_for_context(context: &RenderContext<'_>, repo_name: &str) -> Color {
    let repo_names: Vec<&str> = context
        .shell
        .w6
        .git_multi
        .repos
        .iter()
        .map(|repo| repo.name.as_str())
        .collect();
    color_from_argb(repo_badge_color_for_names_u32(repo_name, &repo_names))
}

/// Returns the active live left-dock width in logical pixels (defaults to `LEFT_DOCK = 268px`).
#[must_use]
pub(crate) fn effective_commit_panel_width(context: &RenderContext<'_>) -> f32 {
    let fallback = crate::workbench_app::chrome::tokens::LEFT_DOCK;
    let raw = context
        .w10
        .map_or(fallback, |w| w.layout_prefs.left_dock_width_px);
    if raw.is_finite() && raw >= 120.0 {
        raw
    } else {
        fallback
    }
}

/// Builds a closed rounded rectangle polygon suitable for even-odd fills and borders.
#[must_use]
pub(crate) fn rounded_rect_poly(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    close: bool,
) -> Vec<Point<Px>> {
    let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let corners = [
        (x + w - radius, y + radius, -FRAC_PI_2),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, FRAC_PI_2),
        (x + radius, y + radius, FRAC_PI_2 * 2.0),
    ];
    let steps = 3_usize;
    let mut pts = Vec::with_capacity(corners.len() * (steps + 1) + usize::from(close));
    for (cx, cy, start) in corners {
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let angle = start + t * FRAC_PI_2;
            pts.push(Point::new(
                Px(cx + radius * angle.cos()),
                Px(cy + radius * angle.sin()),
            ));
        }
    }
    if close && let Some(&first) = pts.first() {
        pts.push(first);
    }
    pts
}

/// Builds a hollow 1px rounded-rectangle border ring using even-odd winding.
#[must_use]
pub(crate) fn rounded_rect_ring(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    stroke: f32,
) -> Vec<Point<Px>> {
    let outer = rounded_rect_poly(x, y, w, h, r, true);
    let inner = rounded_rect_poly(
        x + stroke,
        y + stroke,
        (w - stroke * 2.0).max(0.0),
        (h - stroke * 2.0).max(0.0),
        (r - stroke * 0.6).max(0.5),
        true,
    );
    let mut ring = Vec::with_capacity(outer.len() + inner.len());
    ring.extend(outer);
    ring.extend(inner.into_iter().rev());
    ring
}

/// Emits a crisp `12x12` rounded color square (`radius: 2px`) uniquely keyed by `repo_name`
/// against the full sorted workspace repository list.
pub(crate) fn emit_repo_color_square(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    repo_name: &str,
) {
    let fill = repo_badge_color_for_context(context, repo_name);
    let cmds = vec![VectorCommand::FillPolygon {
        points: rounded_rect_poly(0.0, 0.0, 12.0, 12.0, 2.0, false),
        color: fill,
    }];
    writer.canvas(node, context.styles.shell.frame.topbar_group, cmds);
    apply_fixed_size(writer, 12.0, 12.0);
}

/// Emits a fixed-width horizontal spacer (`indent_px` wide, `1px` high) for tree indentation.
pub(crate) fn emit_indent_spacer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    indent_px: f32,
) {
    if indent_px <= 0.0 {
        return;
    }
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, indent_px, 1.0);
    writer.end();
}

/// Emits a crisp `1px` horizontal divider spanning the full Commit panel width.
pub(crate) fn emit_hairline_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let color = if context.shell.theme == crate::workbench_app::theme::UiTheme::Dark {
        COMMIT_DIVIDER_DARK
    } else {
        context.shell.theme.colors().divider
    };
    let w = effective_commit_panel_width(context);
    writer.canvas(
        node,
        context.styles.shell.frame.topbar_group,
        vec![VectorCommand::FillRect {
            rect: kpui::types::Rect::from_xywh(0.0, 0.0, w, 1.0),
            color,
        }],
    );
    apply_fixed_size(writer, w, 1.0);
}

/// Emits a crisp `1px` vertical divider (`16px` tall) between Commit toolbar button groups.
pub(crate) fn emit_toolbar_v_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let color = if context.shell.theme == crate::workbench_app::theme::UiTheme::Dark {
        COMMIT_TOOLBAR_DIVIDER_DARK
    } else {
        context.shell.theme.colors().border_hover
    };
    writer.canvas(
        node,
        context.styles.shell.frame.topbar_group,
        vec![VectorCommand::FillRect {
            rect: kpui::types::Rect::from_xywh(3.0, 0.0, 1.0, 16.0),
            color,
        }],
    );
    apply_fixed_size(writer, 7.0, 16.0);
}

/// Returns crisp `16x16` tray-with-down-arrow Shelve/Stash icon strokes matching the reference toolbar.
#[must_use]
pub(crate) fn shelve_icon_commands(color: Color) -> Vec<VectorCommand> {
    vec![
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(2.5), Px(9.5)),
                Point::new(Px(2.5), Px(12.5)),
                Point::new(Px(13.5), Px(12.5)),
                Point::new(Px(13.5), Px(9.5)),
            ],
            stroke_width: Px(1.3),
            color,
        },
        VectorCommand::Line {
            from: Point::new(Px(8.0), Px(3.0)),
            to: Point::new(Px(8.0), Px(9.5)),
            stroke_width: Px(1.3),
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(5.2), Px(6.8)),
                Point::new(Px(8.0), Px(9.6)),
                Point::new(Px(10.8), Px(6.8)),
            ],
            stroke_width: Px(1.3),
            color,
        },
    ]
}

/// Returns crisp `16x16` clock-history icon strokes for the composer mini-toolbar.
#[must_use]
pub(crate) fn history_clock_commands(color: Color) -> Vec<VectorCommand> {
    let steps = 16_usize;
    let mut ring = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let angle = (i as f32 / steps as f32) * std::f32::consts::TAU;
        ring.push(Point::new(
            Px(8.0 + 5.2 * angle.cos()),
            Px(8.0 + 5.2 * angle.sin()),
        ));
    }
    vec![
        VectorCommand::StrokePolyline {
            points: ring,
            stroke_width: Px(1.25),
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(8.0), Px(5.0)),
                Point::new(Px(8.0), Px(8.3)),
                Point::new(Px(10.4), Px(9.6)),
            ],
            stroke_width: Px(1.25),
            color,
        },
    ]
}

/// Returns crisp `16x16` pre-commit checks/reformat icon strokes for the composer mini-toolbar.
#[must_use]
pub(crate) fn checks_icon_commands(color: Color) -> Vec<VectorCommand> {
    vec![
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(3.0), Px(6.5)),
                Point::new(Px(4.8), Px(4.5)),
                Point::new(Px(6.6), Px(6.5)),
            ],
            stroke_width: Px(1.2),
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(4.8), Px(4.8)),
                Point::new(Px(4.8), Px(10.2)),
                Point::new(Px(8.2), Px(10.2)),
            ],
            stroke_width: Px(1.2),
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(13.0), Px(9.5)),
                Point::new(Px(11.2), Px(11.5)),
                Point::new(Px(9.4), Px(9.5)),
            ],
            stroke_width: Px(1.2),
            color,
        },
        VectorCommand::Line {
            from: Point::new(Px(11.2), Px(5.8)),
            to: Point::new(Px(11.2), Px(11.2)),
            stroke_width: Px(1.2),
            color,
        },
    ]
}

/// Estimates compact pixel width for a label using Kode's UI font advance metrics.
#[must_use]
pub(crate) fn estimate_label_width(label: &str, font_size: f32) -> f32 {
    label
        .chars()
        .map(|ch| crate::workbench_app::font_metrics::ui_char_width_px(font_size, ch.is_ascii()))
        .sum()
}

/// Measures the exact shaped advance width of `label` for button sizing without trailing-dot clips.
///
/// Uses DirectWrite shaping of the literal string on Windows (since average glyph width
/// underestimates strings with wide capitals and ellipses such as `Commit and Push...`) and
/// falls back to [`estimate_label_width`] on non-Windows targets.
#[must_use]
pub(crate) fn measure_button_label_width(label: &str, font_size: f32) -> f32 {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
        static BACKEND: OnceLock<Option<kpui::text_windows::DirectWriteBackend>> = OnceLock::new();
        let backend = BACKEND
            .get_or_init(|| {
                let fonts = crate::font_bundle::application_fonts();
                kpui::text_windows::DirectWriteBackend::try_new_with_fonts_lenient(&fonts)
                    .ok()
                    .map(|(b, _)| b)
            })
            .as_ref();
        if let Some(dwrite) = backend {
            let req = ParagraphRequest::new(label, TextSpanStyle::new(Px(font_size)))
                .with_font_family_spec(FontFamily::UiSans);
            if let Ok(layout) = dwrite.layout_paragraph(&req) {
                let width = layout.metrics().advance_bounds().width.0;
                if width.is_finite() && width > 0.0 {
                    return width;
                }
            }
        }
    }
    estimate_label_width(label, font_size)
}

/// Returns the rounded branch pill surface color tuned for Dark and Light themes.
#[must_use]
pub(crate) fn branch_pill_bg(context: &RenderContext<'_>) -> Color {
    if context.shell.theme == crate::workbench_app::theme::UiTheme::Dark {
        COMMIT_BRANCH_PILL_BG_DARK
    } else {
        kpui::kit::mix(context.shell.theme.colors().dock, context.shell.theme.colors().divider, 0.55)
    }
}

/// Formats a compact localized file-count label (`N files`).
#[must_use]
pub(crate) fn files_count_label(count: usize) -> String {
    crate::workbench_app::i18n::tr_count("git-commit-files-count", count as i64)
}

/// Formats a directory path for compact display matching the reference backslash style on Windows.
#[must_use]
pub(crate) fn format_compacted_dir_display(path: &str) -> String {
    path.replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_badge_palette_is_deterministic_and_case_insensitive() {
        let kpui_c = repo_badge_color_u32("kpui");
        let kode_c = repo_badge_color_u32("kode");
        assert_eq!(kpui_c, repo_badge_color_u32("KPUI"));
        assert_eq!(kode_c, repo_badge_color_u32("Kode"));
        assert!(GIT_REPO_BADGE_PALETTE.contains(&kpui_c));
        assert!(GIT_REPO_BADGE_PALETTE.contains(&kode_c));
        assert_eq!(repo_badge_color_for_names_u32("kpui", &[]), kpui_c);
        assert_eq!(
            format_compacted_dir_display("src/main/java/io/github"),
            "src\\main\\java\\io\\github"
        );
    }

    #[test]
    fn repo_badge_palette_assigns_zero_collision_sorted_workspace_colors() {
        let repos = ["kpui-docs", "Kode", ".GITHUB", "kpui", "kode"];
        let c_dot_github = repo_badge_color_for_names_u32(".github", &repos);
        let c_kode = repo_badge_color_for_names_u32("kode", &repos);
        let c_kpui = repo_badge_color_for_names_u32("kpui", &repos);
        let c_docs = repo_badge_color_for_names_u32("kpui-docs", &repos);
        assert_eq!(c_dot_github, 0xFF4D8A5A);
        assert_eq!(c_kode, 0xFF6E63B5);
        assert_eq!(c_kpui, 0xFF3F8E85);
        assert_eq!(c_docs, 0xFF8C539E);
        assert_eq!(repo_badge_color_for_names_u32("KODE", &repos), c_kode);
        assert_eq!(
            repo_badge_color_for_names_u32("missing-repo", &repos),
            repo_badge_color_u32("missing-repo")
        );
    }
}
