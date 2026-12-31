// @author kongweiguang

//! Exact v7 layout-style types and independent registration entry points.

mod controls;
pub(crate) mod docks;
mod editor;
mod frame;
mod frame_mounts;
mod git_diff;
mod preview_styles;
pub(crate) mod settings_styles;

pub(crate) use self::editor::register_row_tier;
pub(in crate::workbench_app::chrome) use self::editor::{
    tab_layout, tab_underline_layout, tabbar_layout,
};
pub(crate) use self::frame::TOPBAR_MENU_BUTTON_WIDTH_PX;
pub(crate) use self::frame_mounts::MountStyles;
pub(crate) use self::git_diff::GitDiffStyles;
pub(crate) use self::preview_styles::PreviewStyles;
#[cfg(test)]
pub(crate) use self::preview_styles::compute_preview_palette;
pub(crate) use self::settings_styles::SettingsStyles;

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, StyleId, ValueState};

use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// One deterministic badge palette entry pre-interned for project names.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProjectBadgeStyles {
    pub(crate) container: StyleId,
    pub(crate) text: StyleId,
}

/// Complete layout-style bundle used by all emission regions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellStyles {
    pub(crate) frame: FrameStyles,
    pub(crate) dock: DockStyles,
    pub(crate) editor: EditorStyles,
    pub(crate) controls: ControlStyles,
    pub(crate) git_diff: GitDiffStyles,
    pub(crate) preview: PreviewStyles,
    pub(crate) settings: SettingsStyles,
    pub(crate) project_badges: [ProjectBadgeStyles; 8],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameStyles {
    pub(crate) root_stack: StyleId,
    pub(crate) root: StyleId,
    pub(crate) workbench: StyleId,
    pub(crate) topbar: StyleId,
    pub(crate) topbar_leading: StyleId,
    pub(crate) topbar_menu_bar: StyleId,
    pub(crate) topbar_menu: StyleId,
    pub(crate) topbar_menu_active: StyleId,
    pub(crate) topbar_drag_space: StyleId,
    pub(crate) topbar_group: StyleId,
    pub(crate) topbar_caption_group: StyleId,
    pub(crate) topbar_pill: StyleId,
    pub(crate) fit_row: StyleId,
    pub(crate) body: StyleId,
    pub(crate) stripe: StyleId,
    pub(crate) stripe_zone: StyleId,
    pub(crate) stripe_button: StyleId,
    pub(crate) stripe_button_active: StyleId,
    /// Inheriting ink style sized to `STRIPE_ICON_PX` so active/inactive stripe icons stay crisp and high-contrast.
    pub(crate) stripe_icon: StyleId,
    pub(crate) spacer: StyleId,
    pub(crate) mounts: MountStyles,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DockStyles {
    pub(crate) left: StyleId,
    pub(crate) right: StyleId,
    pub(crate) bottom: StyleId,
    #[allow(
        dead_code,
        reason = "Retained for maximize-panel single-surface toggle"
    )]
    pub(crate) full: StyleId,
    pub(crate) header: StyleId,
    pub(crate) body: StyleId,
    /// Full-bleed transparent flex container centering its single child on both axes.
    pub(crate) centered_body: StyleId,
    /// Calm editor recovery banner bar with vertical room to center standard pill buttons.
    pub(crate) banner_bar: StyleId,
    pub(crate) input: StyleId,
    pub(crate) commit_bar: StyleId,
    pub(crate) commit_footer: StyleId,
    /// Transparent dock tool tab (inactive) with no underline, used for terminal session tabs.
    pub(crate) tool_tab: StyleId,
    /// Active dock tool tab: same metrics with a thin `2px` accent bottom underline.
    pub(crate) tool_tab_active: StyleId,
    pub(crate) tree_row: StyleId,
    pub(crate) tree_row_selected: StyleId,
    /// Rounded pill style for the active selected Explorer row (pure quad, zero canvas).
    pub(crate) explorer_row_selected: StyleId,
    /// Rounded pill style for an unselected Explorer row matching the open editor tab.
    pub(crate) explorer_row_current: StyleId,
    /// Zero-gap recessed inline rename box spanning the Explorer row label region.
    pub(crate) explorer_rename_input: StyleId,
    /// Fit-content selection highlight hugging active glyphs inside Explorer inline rename.
    pub(crate) explorer_rename_selection: StyleId,
    /// Fixed centered slot housing the `6x6` dirty-directory dot.
    pub(crate) explorer_dirty_dot_slot: StyleId,
    /// Pure SDF-rounded `6x6` accent circle for dirty directories (zero canvas barrier).
    pub(crate) explorer_dirty_dot: StyleId,
    /// High-contrast white `6x6` dirty-directory dot on dark blue selected rows.
    pub(crate) explorer_dirty_dot_white: StyleId,
    pub(crate) scrollbar_track: StyleId,
    pub(crate) scrollbar_thumb: StyleId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorStyles {
    pub(crate) area: StyleId,
    pub(crate) card: StyleId,
    pub(crate) tabbar: StyleId,
    pub(crate) tabs_scroll: StyleId,
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
    pub(crate) tab_active_inactive: StyleId,
    pub(crate) tab_accent: StyleId,
    pub(crate) tab_accent_inactive: StyleId,
    pub(crate) tab_accent_idle: StyleId,
    pub(crate) tab_content: StyleId,
    pub(crate) tab_label: StyleId,
    pub(crate) tab_label_italic: StyleId,
    pub(crate) tab_close: StyleId,
    pub(crate) tab_dirty_dot: StyleId,
    pub(crate) tab_divider: StyleId,
    pub(crate) tab_nav_btn: StyleId,
    pub(crate) tab_actions: StyleId,
    pub(crate) seg_track: StyleId,
    pub(crate) seg_btn: StyleId,
    pub(crate) seg_btn_active: StyleId,
    pub(crate) seg_btn_disabled: StyleId,
    pub(crate) rename_input: StyleId,
    pub(crate) mru_card: StyleId,
    pub(crate) mru_row: StyleId,
    pub(crate) mru_row_selected: StyleId,
    pub(crate) surface: StyleId,
    pub(crate) lines_col: StyleId,
    pub(crate) row: StyleId,
    pub(crate) row_active: StyleId,
    pub(crate) code_layer: StyleId,
    pub(crate) caret: StyleId,
    pub(crate) caret_block: StyleId,
    pub(crate) caret_underline: StyleId,
    pub(crate) selection_bg: StyleId,
    pub(crate) find_bar: StyleId,
    pub(crate) find_bar_row: StyleId,
    pub(crate) find_bar_replace_row: StyleId,
    pub(crate) find_bar_input: StyleId,
    pub(crate) find_bar_input_focused: StyleId,
    pub(crate) find_bar_leading_slot: StyleId,
    pub(crate) find_bar_chip: StyleId,
    pub(crate) find_bar_chip_active: StyleId,
    pub(crate) find_bar_btn: StyleId,
    pub(crate) find_bar_error_row: StyleId,
    pub(crate) indent_guide: StyleId,
    pub(crate) indent_guide_active: StyleId,
    pub(crate) column_ruler: StyleId,
    pub(crate) overview_ruler_track: StyleId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ControlStyles {
    pub(crate) scrim: StyleId,
    pub(crate) popup_scrim: StyleId,
    pub(crate) popup_anchor_menu: StyleId,
    pub(crate) popup_anchor_project: StyleId,
    pub(crate) popup_anchor_branch: StyleId,
    pub(crate) popup_anchor_explorer: StyleId,
    pub(crate) popup_anchor_tab_overflow: StyleId,
    pub(crate) popup_anchor_stripe_left: StyleId,
    pub(crate) popup_anchor_stripe_right: StyleId,
    pub(crate) toast_card: StyleId,
    pub(crate) settings_card: StyleId,
    pub(crate) settings_body: StyleId,
    pub(crate) dialog: StyleId,
    pub(crate) wide_dialog: StyleId,
    pub(crate) quick_open_dialog: StyleId,
    pub(crate) menu: StyleId,
    pub(crate) button: StyleId,
    pub(crate) button_tiers: [StyleId; 6],
    pub(crate) button_primary_tiers: [StyleId; 6],
    pub(crate) icon_button: StyleId,
    pub(crate) icon_button_active: StyleId,
    pub(crate) header_icon_button: StyleId,
    pub(crate) window_button_min: StyleId,
    pub(crate) window_button_max: StyleId,
    pub(crate) window_close_button: StyleId,
    pub(crate) menu_item: StyleId,
    pub(crate) menu_item_active: StyleId,
    pub(crate) menu_separator: StyleId,
    pub(crate) project_row: StyleId,
    pub(crate) project_text: StyleId,
    pub(crate) badge: StyleId,
}

/// Fixed-width tiers matching pill label measurements under DirectWrite CJK rendering.
pub(crate) use crate::workbench_app::chrome::tokens::BUTTON_WIDTH_TIERS;

impl ControlStyles {
    /// Picks a pill button style wide enough to prevent right-edge clipping of CJK labels.
    pub(crate) fn button_for(&self, label: &str, primary: bool) -> StyleId {
        let estimated = estimate_pill_width(label);
        let tiers = if primary {
            self.button_primary_tiers
        } else {
            self.button_tiers
        };
        for (index, width) in BUTTON_WIDTH_TIERS.iter().enumerate() {
            if estimated <= *width {
                return tiers[index];
            }
        }
        tiers[tiers.len() - 1]
    }
}

/// Estimates pill button width using DirectWrite-measured UI character advances plus padding.
fn estimate_pill_width(label: &str) -> f32 {
    let font_size = super::tokens::font_scale().sm().0;
    let content: f32 = label
        .chars()
        .map(|ch| crate::workbench_app::font_metrics::ui_char_width_px(font_size, ch.is_ascii()))
        .sum();
    content + 40.0
}

/// Registers independent style groups to keep each construction path small and auditable.
#[cold]
#[inline(never)]
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ShellStyles, RegisterError> {
    Ok(ShellStyles {
        frame: frame::register(setup, colors)?,
        dock: docks::register(setup, colors)?,
        editor: editor::register(setup, colors)?,
        controls: controls::register(setup, colors)?,
        git_diff: git_diff::register(setup, colors)?,
        preview: preview_styles::register(setup, colors)?,
        settings: settings_styles::register(setup, colors)?,
        project_badges: controls::register_project_badges(setup, colors)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::workbench_app::geometry::{STRIPE_W, TOP_BAR};
    use crate::workbench_app::theme::DARK;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    /// Ensures flat surfaces leave each boundary to exactly one 1px divider owner.
    #[test]
    fn flat_surfaces_use_single_owner_one_pixel_dividers() {
        let dir = std::env::temp_dir().join(format!("kode-b1-dividers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("fixture build failed: {e}"));
        let quads = session.runtime.frame_plan().quads();

        // The editor card must not draw its own border; adjacent docks and tabbar own dividers.
        let card_quads: Vec<_> = quads
            .iter()
            .filter(|q| q.bg_color_a == DARK.card.0 && q.bounds[2] > 200.0 && q.bounds[3] > 200.0)
            .collect();
        assert!(
            !card_quads.is_empty(),
            "expected a recessed editor card quad"
        );
        for quad in card_quads {
            assert!(
                quad.border_widths_q2.iter().all(|&w| w == 0),
                "editor card must not draw borders that double dock dividers: {:?}",
                quad.border_widths_q2
            );
        }

        // Left stripe borders only its right edge toward the left dock (outer edge stays clean).
        let left_stripe = quads
            .iter()
            .find(|q| {
                q.bounds[0].abs() <= 1.0
                    && (q.bounds[2] - STRIPE_W).abs() <= 1.0
                    && q.bounds[1] >= TOP_BAR - 1.0
                    && q.bounds[3] > 200.0
                    && q.bg_color_a == DARK.frame.0
            })
            .unwrap_or_else(|| panic!("expected left stripe quad"));
        assert_eq!(
            left_stripe.border_widths_q2[3], 0,
            "left stripe outer edge must have no border"
        );
        assert!(
            left_stripe.border_widths_q2[1] >= 4 && left_stripe.border_color == DARK.divider.0,
            "left stripe must own the single 1px divider toward the left dock"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
