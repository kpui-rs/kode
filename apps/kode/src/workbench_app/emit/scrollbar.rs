// @author kongweiguang
#![deny(unsafe_code)]

//! Overlay proportional scrollbars with hover widen/brighten styles and pure drag geometry.

use kpui::kernel::RegisterError;
use kpui::kit::{LocalOffset, with_alpha};
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, NodeKey, PaintOverride,
    PaintStyle, Px, Sizing, SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState,
    VariantSet,
};
use kpui::style::tokens::RadiusScale;
use kpui::types::{Color, Corners, StateMask};

use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

use crate::workbench_app::chrome::tokens::SCROLLBAR_MIN_TRACK_HEIGHT_PX as MIN_TRACK_HEIGHT_PX;
pub(crate) use crate::workbench_app::chrome::tokens::{
    MIN_THUMB as MIN_THUMB_HEIGHT_PX, SCROLLBAR_HIT as SCROLLBAR_TRACK_WIDTH_PX,
    SCROLLBAR_THUMB_INSET_PX, THUMB_IDLE as SCROLLBAR_THUMB_WIDTH_PX,
};

/// Scrollable workbench panes that host an overlay proportional scrollbar.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ScrollPaneId {
    Editor,
    Explorer,
    Search,
    Commit,
    Outline,
    Diff,
    GitGraph,
    GitDetails,
    Terminal,
}

#[cfg(test)]
impl ScrollPaneId {
    /// All scrollable panes supported by the workbench overlay scrollbar system.
    pub(crate) const ALL: [Self; 9] = [
        Self::Editor,
        Self::Explorer,
        Self::Search,
        Self::Commit,
        Self::Outline,
        Self::Diff,
        Self::GitGraph,
        Self::GitDetails,
        Self::Terminal,
    ];

    /// Returns a stable compact numeric identifier for route payloads.
    #[must_use]
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Editor => 0,
            Self::Explorer => 1,
            Self::Search => 2,
            Self::Commit => 3,
            Self::Outline => 4,
            Self::Diff => 5,
            Self::GitGraph => 6,
            Self::GitDetails => 7,
            Self::Terminal => 8,
        }
    }

    /// Decodes a numeric pane identifier without panicking on unknown values.
    #[must_use]
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Editor),
            1 => Some(Self::Explorer),
            2 => Some(Self::Search),
            3 => Some(Self::Commit),
            4 => Some(Self::Outline),
            5 => Some(Self::Diff),
            6 => Some(Self::GitGraph),
            7 => Some(Self::GitDetails),
            8 => Some(Self::Terminal),
            _ => None,
        }
    }

    /// Returns the stable semantic node key for this pane's overlay track container.
    #[must_use]
    pub(crate) const fn track_key(self) -> NodeKey {
        NodeKey::from_str("kode/scrollbar/track").child(self.raw())
    }

    /// Returns the stable semantic node key for this pane's proportional thumb pill.
    #[must_use]
    pub(crate) const fn thumb_key(self) -> NodeKey {
        NodeKey::from_str("kode/scrollbar/thumb").child(self.raw())
    }
}

/// Wave 8.5 overlay scrollbar track and thumb style IDs for one appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScrollbarStyles {
    pub(crate) track: StyleId,
    pub(crate) thumb: StyleId,
    pub(crate) tick: StyleId,
    /// Overview markers for diagnostics, search hits, Git changes, and the caret line.
    pub(crate) marker_error: StyleId,
    pub(crate) marker_warning: StyleId,
    pub(crate) marker_search: StyleId,
    pub(crate) marker_git: StyleId,
    pub(crate) marker_caret: StyleId,
}

impl ScrollbarStyles {
    /// Registers an overlay track and hover-widening/brightening proportional thumb style.
    #[allow(
        clippy::too_many_lines,
        reason = "Flat scrollbar surface registration pass"
    )]
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let rad = RadiusScale::default();
        // Rest state is intentionally faint so the scrollbar recedes; hover/scroll (ACTIVE)
        // lifts it back to a clearly visible thumb without changing its layout geometry.
        let thumb_rest = with_alpha(colors.text_muted, 92.0 / 255.0);
        let thumb_hover = with_alpha(colors.text_muted, 205.0 / 255.0);
        let thumb_active = with_alpha(colors.text_body, 235.0 / 255.0);
        let track_hover = with_alpha(colors.text_muted, 40.0 / 255.0);

        let track = intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::Overlay)
                        .with_width(Sizing::Fixed(Px(SCROLLBAR_TRACK_WIDTH_PX)))
                        .with_height(Sizing::Grow {
                            weight: 1.0,
                            min: Some(Px(0.0)),
                            max: None,
                        }),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(thumb_rest))
                        .with_corner_radii(Corners::all(rad.sm())),
                )
                .with_variants(
                    VariantSet::new().with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(track_hover))
                            .with_foreground(ColorVal::literal(thumb_hover)),
                    ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?;

        // Adding a 1px matching border on hover visually widens the 4px thumb to 6px
        // without displacing sibling flow inside the 8px overlay track.
        let thumb = intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::FlexCol)
                        .with_width(Sizing::Fixed(Px(SCROLLBAR_THUMB_WIDTH_PX)))
                        .with_height(Sizing::Fixed(Px(MIN_THUMB_HEIGHT_PX))),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(thumb_rest))
                        .with_foreground(ColorVal::INHERIT)
                        .with_border_color(ColorVal::literal(thumb_rest))
                        .with_border_widths(Edges::all(Px(0.0)))
                        .with_corner_radii(Corners::all(rad.pill())),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(thumb_hover))
                                .with_border_color(ColorVal::literal(thumb_hover))
                                .with_border_widths(Edges::all(Px(1.0))),
                        )
                        .with_rule(
                            StateMask::ACTIVE,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(thumb_active))
                                .with_border_color(ColorVal::literal(thumb_active))
                                .with_border_widths(Edges::all(Px(1.0))),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?;

        let tick = register_marker(setup, colors.accent, 0.82)?;
        Ok(Self {
            track,
            thumb,
            tick,
            marker_error: register_marker(setup, colors.err, 0.9)?,
            marker_warning: register_marker(setup, colors.warn, 0.9)?,
            marker_search: register_marker(setup, colors.accent, 0.9)?,
            marker_git: register_marker(setup, colors.git_m, 0.9)?,
            marker_caret: register_marker(setup, colors.text_body, 0.9)?,
        })
    }
}

/// One clickable overview marker positioned at a document line on the scrollbar track.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollMarker {
    pub(crate) top_px: f32,
    pub(crate) style: StyleId,
    pub(crate) action: Option<kpui::prelude::BoundAction>,
}

/// Registers one `2px` high overview marker tinted with `color` at `alpha`.
fn register_marker(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
    alpha: f32,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_display(DisplayMode::Overlay)
                    .with_width(Sizing::Fixed(Px((SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(2.0))))
                    .with_height(Sizing::Fixed(
                        crate::workbench_app::chrome::tokens::TIGHT_GAP,
                    )),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(with_alpha(color, alpha)))
                    .with_corner_radii(Corners::all(Px(1.0))),
            ),
    )
}

/// Pure proportional thumb metrics shared by emission, track clicks, and drag gestures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollbarThumb {
    pub(crate) top_px: f32,
    pub(crate) height_px: f32,
    pub(crate) max_offset: usize,
    pub(crate) max_travel_px: f32,
}

/// Computes the proportional thumb geometry, returning `None` when content fits in view.
#[must_use]
pub(crate) fn compute_thumb(
    offset: usize,
    visible_rows: usize,
    total_rows: usize,
    track_height_px: f32,
) -> Option<ScrollbarThumb> {
    let visible = visible_rows.max(1);
    if total_rows <= visible
        || !track_height_px.is_finite()
        || track_height_px <= MIN_TRACK_HEIGHT_PX
    {
        return None;
    }
    let max_offset = total_rows.saturating_sub(visible);
    let ratio = (visible as f32 / total_rows as f32).clamp(0.0, 1.0);
    let min_thumb = MIN_THUMB_HEIGHT_PX.min(track_height_px);
    let height_px = (track_height_px * ratio).clamp(min_thumb, track_height_px);
    let max_travel_px = (track_height_px - height_px).max(0.0);
    let progress = (offset.min(max_offset) as f32 / max_offset.max(1) as f32).clamp(0.0, 1.0);
    let top_px = max_travel_px * progress;
    Some(ScrollbarThumb {
        top_px,
        height_px,
        max_offset,
        max_travel_px,
    })
}

/// Computes the page-step target row offset when clicking above or below the thumb.
#[cfg(test)]
#[must_use]
pub(crate) fn track_click_target_offset(
    click_y_px: f32,
    thumb: ScrollbarThumb,
    visible_rows: usize,
    current_offset: usize,
) -> usize {
    let clamped_current = current_offset.min(thumb.max_offset);
    if !click_y_px.is_finite() || thumb.max_offset == 0 {
        return clamped_current;
    }
    let page = visible_rows.max(1);
    if click_y_px < thumb.top_px {
        clamped_current.saturating_sub(page)
    } else if click_y_px > thumb.top_px + thumb.height_px {
        clamped_current.saturating_add(page).min(thumb.max_offset)
    } else {
        clamped_current
    }
}

/// Maps a thumb drag pointer position and grab offset inside the thumb to a clamped row offset.
#[cfg(test)]
#[must_use]
pub(crate) fn drag_thumb_to_offset(
    grab_y_px: f32,
    pointer_y_px: f32,
    thumb: ScrollbarThumb,
    total_rows: usize,
    visible_rows: usize,
) -> usize {
    let max_offset = total_rows.saturating_sub(visible_rows.max(1));
    if !grab_y_px.is_finite()
        || !pointer_y_px.is_finite()
        || max_offset == 0
        || thumb.max_travel_px <= f32::EPSILON
    {
        return 0;
    }
    let desired_top = (pointer_y_px - grab_y_px).clamp(0.0, thumb.max_travel_px);
    let progress = (desired_top / thumb.max_travel_px).clamp(0.0, 1.0);
    (progress * max_offset as f32)
        .round()
        .clamp(0.0, max_offset as f32) as usize
}

/// Emits a parent-relative overlay track and proportional thumb via `kpui::kit::LocalOffset`.
pub(crate) fn emit_overlay_scrollbar(
    writer: &mut SlotWriter,
    styles: &ScrollbarStyles,
    track_key: NodeKey,
    thumb: ScrollbarThumb,
    track_offset_x_px: f32,
    track_height_px: f32,
) {
    emit_overlay_scrollbar_with_ticks(writer, styles, track_key, thumb, track_offset_x_px, track_height_px, &[]);
}

/// Emits a parent-relative scrollbar with optional quantized Find match tick markers (`FR-06`).
pub(crate) fn emit_overlay_scrollbar_with_ticks(
    writer: &mut SlotWriter,
    styles: &ScrollbarStyles,
    track_key: NodeKey,
    thumb: ScrollbarThumb,
    track_offset_x_px: f32,
    track_height_px: f32,
    tick_offsets_px: &[f32],
) {
    emit_overlay_scrollbar_with_markers(writer, styles, track_key, thumb, track_offset_x_px, track_height_px, tick_offsets_px, &[]);
}

/// Emits a parent-relative scrollbar with Find ticks plus clickable overview markers.
///
/// Uses `LocalOffset` instead of `Anchored` so the track, markers, and thumb stay clipped
/// inside their parent scroll pane and never enter the deferred overlay queue.
#[allow(
    clippy::too_many_arguments,
    reason = "One overlay scrollbar geometry pass"
)]
pub(crate) fn emit_overlay_scrollbar_with_markers(
    writer: &mut SlotWriter,
    styles: &ScrollbarStyles,
    track_key: NodeKey,
    thumb: ScrollbarThumb,
    track_offset_x_px: f32,
    track_height_px: f32,
    tick_offsets_px: &[f32],
    markers: &[ScrollMarker],
) {
    writer.begin_container(track_key, styles.track);
    if !LocalOffset::apply_box(writer, track_offset_x_px, 0.0, SCROLLBAR_TRACK_WIDTH_PX, track_height_px) {
        writer.end();
        return;
    }
    let tick_w = (SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(2.0);
    for (idx, &tick_y) in tick_offsets_px.iter().take(64).enumerate() {
        writer.begin_container(track_key.child(100 + idx as u64), styles.tick);
        let _ = LocalOffset::apply_box(writer, 1.0, tick_y, tick_w, 2.0);
        writer.end();
    }
    for (idx, marker) in markers.iter().take(64).enumerate() {
        writer.begin_container(track_key.child(200 + idx as u64), marker.style);
        if let Some(action) = marker.action {
            writer.on_click(action);
        }
        let _ = LocalOffset::apply_box(writer, 1.0, marker.top_px, tick_w, 2.0);
        writer.end();
    }
    writer.begin_container(track_key.child(1), styles.thumb);
    LocalOffset::apply_fixed_height(writer, SCROLLBAR_THUMB_INSET_PX, thumb.top_px, thumb.height_px);
    writer.end();
    writer.end();
}

fn intern(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    entry: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_pane_id_round_trips_and_keys_are_unique() {
        let mut keys = std::collections::HashSet::new();
        for pane in ScrollPaneId::ALL {
            assert_eq!(ScrollPaneId::from_raw(pane.raw()), Some(pane));
            assert!(keys.insert(pane.track_key()));
            assert!(keys.insert(pane.thumb_key()));
        }
        assert_eq!(ScrollPaneId::from_raw(99), None);
    }

    #[test]
    fn compute_thumb_handles_fit_overflow_and_invalid_inputs() {
        assert!(compute_thumb(0, 20, 20, 200.0).is_none());
        assert!(compute_thumb(0, 20, 10, 200.0).is_none());
        assert!(compute_thumb(0, 10, 100, f32::NAN).is_none());
        assert!(compute_thumb(0, 10, 100, 12.0).is_none());

        let mid = compute_thumb(40, 20, 100, 200.0)
            .unwrap_or_else(|| panic!("expected thumb for overflow"));
        assert!((mid.height_px - 40.0).abs() < 0.01);
        assert_eq!(mid.max_offset, 80);
        assert!((mid.max_travel_px - 160.0).abs() < 0.01);
        assert!((mid.top_px - 80.0).abs() < 0.01);

        // Huge document enforces minimum 24px thumb height (v5 MIN_THUMB).
        let tiny = compute_thumb(99_999, 10, 10_000, 200.0)
            .unwrap_or_else(|| panic!("expected min-height thumb"));
        assert!((tiny.height_px - MIN_THUMB_HEIGHT_PX).abs() < 0.01);
        assert!((tiny.top_px - 176.0).abs() < 0.01);
    }

    #[test]
    fn track_click_and_thumb_drag_map_offsets_accurately() {
        let thumb = compute_thumb(40, 20, 100, 200.0)
            .unwrap_or_else(|| panic!("expected thumb for interaction tests"));
        // Click above thumb pages up by visible_rows (20).
        assert_eq!(track_click_target_offset(10.0, thumb, 20, 40), 20);
        // Click inside thumb leaves offset unchanged.
        assert_eq!(track_click_target_offset(95.0, thumb, 20, 40), 40);
        // Click below thumb pages down and clamps at max_offset (80).
        assert_eq!(track_click_target_offset(190.0, thumb, 20, 70), 80);

        // Dragging thumb to top, midpoint, and beyond bottom maps to 0, 40, and 80.
        assert_eq!(drag_thumb_to_offset(10.0, 0.0, thumb, 100, 20), 0);
        assert_eq!(drag_thumb_to_offset(10.0, 90.0, thumb, 100, 20), 40);
        assert_eq!(drag_thumb_to_offset(10.0, 400.0, thumb, 100, 20), 80);
        assert_eq!(drag_thumb_to_offset(f32::NAN, 50.0, thumb, 100, 20), 0);
    }

    #[test]
    fn emitted_scrollbar_uses_local_offset_never_overlay_offset() {
        let registry = kpui::kernel::Registry::new();
        let mut writer = SlotWriter::for_registry(registry.registry_id());
        let styles = ScrollbarStyles {
            track: StyleId::DEFAULT, thumb: StyleId::DEFAULT, tick: StyleId::DEFAULT,
            marker_error: StyleId::DEFAULT, marker_warning: StyleId::DEFAULT,
            marker_search: StyleId::DEFAULT, marker_git: StyleId::DEFAULT, marker_caret: StyleId::DEFAULT,
        };
        let track = NodeKey::from_str("kode/test/scrollbar");
        let thumb = ScrollbarThumb { top_px: 30.0, height_px: 48.0, max_offset: 80, max_travel_px: 152.0 };
        let markers = [ScrollMarker { top_px: 12.0, style: StyleId::DEFAULT, action: None }];
        writer.begin_container(NodeKey::from_str("kode/test/pane"), StyleId::DEFAULT);
        emit_overlay_scrollbar_with_markers(&mut writer, &styles, track, thumb, 200.0, 200.0, &[6.0], &markers);
        writer.end();
        let chunk = writer.finish().unwrap_or_else(|e| panic!("finish failed: {e:?}"));
        let overrides: std::collections::HashMap<kpui::types::LocalNodeKey, _> = chunk.payloads().layout_overrides().iter().copied().collect();
        for (key, x, y) in [(track, 200.0, 0.0), (track.child(100), 1.0, 6.0), (track.child(200), 1.0, 12.0), (track.child(1), SCROLLBAR_THUMB_INSET_PX, 30.0)] {
            let ov = overrides.get(&kpui::types::LocalNodeKey::semantic(key)).unwrap_or_else(|| panic!("missing override for {key:?}"));
            assert!(ov.has_local_offset() && !ov.is_overlay(), "expected LOCAL_OFFSET on {key:?}");
            assert!((ov.offset_x_px() - x).abs() < f32::EPSILON && (ov.offset_y_px() - y).abs() < f32::EPSILON);
        }
    }
}
