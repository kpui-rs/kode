// @author kongweiguang
#![deny(unsafe_code)]

//! Exhaustive message-to-region impact matrix for D6 scoped re-emission.
//!
//! Combines an explicit per-`WorkbenchMsg` static mask (zero `_ =>` catch-all) with a lightweight
//! generation/scalar delta captured around `reduce_workbench` so neither missed updates nor
//! unnecessary sibling re-emits can happen silently.

#[path = "impact_table.rs"]
mod impact_table;
#[cfg(test)]
#[path = "impact_tests.rs"]
mod tests;

use kpui::prelude::{Px, Size};

use super::WorkbenchMsg;
use super::WorkbenchState;
use crate::workbench_app::i18n::app_locale_revision;
use crate::workbench_app::model::RegionVersions;
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::{
    ActiveInput, DockArea, DrawerMode, PanelId, PopupKind, ShellState, SideDockVisibility,
    effective_side_docks,
};
use crate::workbench_app::theme::UiTheme;

/// Cheap scalar and generation snapshot captured before and after reducer execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImpactSnapshot {
    pub(crate) versions: RegionVersions,
    pub(crate) theme: UiTheme,
    pub(crate) selected_theme_id_hash: u64,
    pub(crate) locale_rev: u64,
    pub(crate) font_size: u8,
    pub(crate) ui_scale_pct: u8,
    pub(crate) ui_font_size: u8,
    pub(crate) scale_bits: u32,
    pub(crate) tab_size: u8,
    pub(crate) word_wrap: bool,
    pub(crate) line_numbers: bool,
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) bottom_open: bool,
    pub(crate) left_active: PanelId,
    pub(crate) right_active: PanelId,
    pub(crate) bottom_active: PanelId,
    pub(crate) drawer: DrawerMode,
    pub(crate) docks: SideDockVisibility,
    pub(crate) diff_toolbar: bool,
    pub(crate) diff_options_open: bool,
    pub(crate) has_commit_changes: bool,
    pub(crate) window_focused: bool,
    pub(crate) window_maximized: bool,
    pub(crate) menu_expanded: bool,
    pub(crate) active_input: ActiveInput,
    pub(crate) panel_focus: Option<PanelId>,
    pub(crate) explorer_dock: DockArea, pub(crate) search_dock: DockArea,
    pub(crate) commit_dock: DockArea, pub(crate) git_dock: DockArea,
    pub(crate) terminal_dock: DockArea, pub(crate) problems_dock: DockArea,
    pub(crate) outline_dock: DockArea, pub(crate) output_dock: DockArea,
    pub(crate) layout_prefs_sig: [u32; 7],
    pub(crate) overlay_sig: u64,
    pub(crate) git_popup_open: bool, pub(crate) find_in_files_open: bool,
    pub(crate) lsp_popup_open: bool, pub(crate) branch_or_push_popup_open: bool,
    pub(crate) unread_notifications: usize,
    pub(crate) output_sig: u64, pub(crate) git_console: bool,
    pub(crate) problems_project: bool, pub(crate) preview_active: bool,
    pub(crate) explorer_filter_sig: u64,
    pub(crate) explorer_rename_sig: u64,
    pub(crate) commit_ui_sig: u64,
    pub(crate) search_ui_sig: u64,
    pub(crate) tab_ui_sig: u64,
    pub(crate) settings_cat: usize,
    pub(crate) git_ui_sig: u64,
    pub(crate) terminal_menu_open: bool,
    pub(crate) find_bar_sig: u64, pub(crate) inlay_sig: u64, pub(crate) hover_link_sig: u64,
    pub(crate) multicursor_sig: u64,
    pub(crate) git_gutter_sig: u64, pub(crate) gutter_popup_sig: u64,
    pub(crate) outline_ui_sig: u64, pub(crate) missing_on_disk_sig: u64,
}

impl ImpactSnapshot {
    /// Captures all lightweight scalars and monotonic versions without scanning document text.
    #[allow(clippy::too_many_lines, reason = "Flat snapshot capture reading scalar fields once")]
    pub(crate) fn capture(state: &WorkbenchState) -> Self {
        let shell = &state.shell;
        let viewport = Size::new(Px(shell.viewport_width), Px(shell.viewport_height));
        let docks = effective_side_docks(
            viewport.width.0,
            SideDockVisibility {
                left: shell.left.open,
                right: shell.right.open,
            },
        );
        let (versions, diff_toolbar, has_commit_changes, git_popup_open, has_close, terminal_menu, missing_on_disk_sig) =
            state.controller.try_borrow().map_or_else(
                |_| (RegionVersions::default(), false, false, false, false, false, 0),
                |c| {
                    let diff = c.is_diff_toolbar_active();
                    let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff);
                    (
                        c.region_versions(shell, docks, drawer),
                        diff,
                        !c.git_commit_entries().is_empty(),
                        c.git_log().has_active_popup(),
                        c.pending_close_report().is_some(),
                        c.terminal_slot().is_menu_open()
                            || c.terminal_slot().is_profile_menu_open()
                            || c.terminal_slot().pending_close().is_some()
                            || c.terminal_slot().pending_paste().is_some(),
                        c.missing_on_disk_signature(),
                    )
                },
            );
        let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
        let prefs = &state.w10.layout_prefs;
        let lsp_popup_open = crate::workbench_app::region_frame::overlay_needs_folding(&state.lsp_bridge);
        let branch_or_push_popup_open = matches!(shell.open_popup, Some(PopupKind::Branch)) || shell.push_preview_open;
        let inlay_sig = { let intel = state.lsp_bridge.intel(); intel.inlay_doc_rev.rotate_left(17) ^ (intel.inlay_hints.len() as u64) };
        Self {
            versions,
            theme: shell.theme,
            selected_theme_id_hash: hash_bytes(shell.settings.v5.selected_theme_id.as_bytes()),
            locale_rev: app_locale_revision(),
            font_size: shell.settings.font_size,
            ui_scale_pct: shell.settings.v5.ui_scale_pct,
            ui_font_size: shell.settings.v5.ui_font_size,
            scale_bits: (shell.scale_factor * 100.0).round().max(0.0) as u32,
            tab_size: shell.settings.tab_size,
            word_wrap: shell.settings.word_wrap,
            line_numbers: shell.settings.line_numbers,
            left_open: shell.left.open,
            right_open: shell.right.open,
            bottom_open: shell.bottom.open,
            left_active: shell.left.active,
            right_active: shell.right.active,
            bottom_active: shell.bottom.active,
            drawer,
            docks,
            diff_toolbar,
            diff_options_open: shell.diff_options_open,
            has_commit_changes,
            window_focused: shell.window_focused,
            window_maximized: shell.window_maximized,
            menu_expanded: shell.menu_bar.expanded,
            active_input: shell.active_input,
            panel_focus: shell.panel_focus,
            explorer_dock: shell.placement(PanelId::Project).zone.dock_area(),
            search_dock: shell.placement(PanelId::Search).zone.dock_area(),
            commit_dock: shell.placement(PanelId::Commit).zone.dock_area(),
            git_dock: shell.placement(PanelId::Git).zone.dock_area(),
            terminal_dock: shell.placement(PanelId::Terminal).zone.dock_area(),
            problems_dock: shell.placement(PanelId::Problems).zone.dock_area(),
            outline_dock: shell.placement(PanelId::Outline).zone.dock_area(),
            output_dock: shell.placement(PanelId::Output).zone.dock_area(),
            layout_prefs_sig: [
                prefs.left_dock_width_px.to_bits(),
                prefs.right_dock_width_px.to_bits(),
                prefs.bottom_drawer_height_px.to_bits(),
                prefs.terminal_height_px.to_bits(),
                prefs.git_log_height_px.to_bits(),
                prefs.git_refs_width_px.to_bits(),
                prefs.git_details_width_px.to_bits(),
            ],
            overlay_sig: overlay_signature(state, OverlayFlags { has_close, terminal_menu }),
            git_popup_open,
            find_in_files_open: shell.w6.find_in_files_open,
            lsp_popup_open,
            branch_or_push_popup_open,
            unread_notifications: shell.notifications.unread_count(),
            output_sig: hash_output(shell),
            git_console: shell.git_console,
            problems_project: shell.problems_project,
            preview_active: shell.preview_active,
            explorer_filter_sig: hash_bytes(shell.w6.explorer_filter_query.as_bytes())
                ^ u64::from(shell.w6.explorer_filter_open) ^ (u64::from(shell.w6.explorer_filter_focused) << 1)
                ^ (u64::from(shell.show_ignored_files) << 2) ^ (u64::from(shell.w6.explorer_view_options.sort_mode as u8) << 3)
                ^ (u64::from(shell.w6.explorer_view_options.show_dotfiles) << 4) ^ (u64::from(shell.settings.explorer_auto_reveal) << 5),
            explorer_rename_sig: shell.w6.explorer_rename_prompt.as_ref().map_or(0, |(t, d)| {
                1 ^ hash_bytes(t.as_bytes()).rotate_left(7) ^ hash_bytes(d.as_bytes()).rotate_left(19)
            }) ^ shell.new_entry_prompt.as_ref().map_or(0, |p| {
                (1_u64 << 32) ^ hash_bytes(p.input.as_bytes()).rotate_left(37)
            }) ^ crate::workbench_app::emit::project::explorer::new_popup::inline_create_impact_hash() ^ impact_table::explorer_drag_signature(shell),
            commit_ui_sig: hash_bytes(shell.commit_message.as_bytes())
                ^ u64::from(shell.commit_amend)
                ^ (shell.commit_collapsed_folders.len() as u64).rotate_left(17)
                ^ (u64::from(shell.commit_group as u8) << 40) ^ shell.branch_flow.w23.ui_rev.rotate_left(9),
            search_ui_sig: hash_bytes(shell.search_query.as_bytes())
                ^ u64::from(shell.search_case_sensitive)
                ^ (u64::from(shell.search_whole_word) << 1)
                ^ (u64::from(shell.search_regex) << 2)
                ^ (shell.w6.scroll.search as u64).rotate_left(19),
            tab_ui_sig: ((shell.w6.tabs_ui.scroll_offset as u64) << 16)
                ^ (u64::from(shell.w6.tabs_ui.mru_overlay_open) << 48)
                ^ shell.w6.tabs_ui.pinning_signature(),
            settings_cat: shell.settings_category,
            git_ui_sig: u64::from(shell.git_tree_collapsed)
                ^ (u64::from(shell.git_filter_bar_open) << 1)
                ^ (u64::from(shell.git_options_open) << 2) ^ (u64::from(shell.branch_flow.w23.reflog_active) << 3) ^ shell.branch_flow.w23.ui_rev.rotate_left(9),
            terminal_menu_open: terminal_menu,
            // Mirror `emit/editor.rs` modal suppression so closing Settings/Quick Open re-emits Find Bar.
            find_bar_sig: impact_table::find_bar_signature(shell) ^ ((u64::from(shell.w6.find_replace.option_bits()) | (u64::from(shell.w6.find_replace.focus_replace) << 4) | (u64::from(shell.w6.find_replace.in_selection) << 5) | (u64::from(shell.w6.find_replace.error.is_some()) << 6)) << 56),
            inlay_sig, multicursor_sig: hash_multicursor(shell),
            hover_link_sig: state.lsp_bridge.pointer_hover().map_or(0, |h| (h.start.wrapping_mul(31) ^ h.end) | 1),
            git_gutter_sig: impact_table::git_gutter_signature(shell) ^ crate::workbench_app::emit::editor::gutter_diff::blame_gutter_impact_hash(shell).rotate_left(17),
            gutter_popup_sig: impact_table::gutter_popup_signature(shell), outline_ui_sig: crate::workbench_app::emit::project::outline::outline_ui_signature(state),
            missing_on_disk_sig,
        }
    }

    /// Returns the mask for a dock if `panel` is currently visible and active inside it.
    pub(crate) fn visible_dock_for(&self, panel: PanelId) -> RegionMask {
        let dock = match panel {
            PanelId::Project => self.explorer_dock,
            PanelId::Search => self.search_dock,
            PanelId::Commit => self.commit_dock,
            PanelId::Git => self.git_dock,
            PanelId::Terminal => self.terminal_dock,
            PanelId::Problems => self.problems_dock,
            PanelId::Outline => self.outline_dock,
            PanelId::Output => self.output_dock,
            PanelId::Notifications | PanelId::Plugins | PanelId::Preview => return RegionMask::NONE,
        };
        let visible_active = match dock {
            DockArea::Left => self.docks.left && self.left_active == panel,
            DockArea::Right => self.docks.right && self.right_active == panel,
            DockArea::Bottom => self.drawer != DrawerMode::Hidden && self.bottom_active == panel,
        };
        if visible_active {
            RegionMask::for_dock_area(dock)
        } else {
            RegionMask::NONE
        }
    }
}

/// Classifies the exact affected regions for one dispatched `WorkbenchMsg`.
///
/// Matches every `WorkbenchMsg` variant explicitly (zero `_ =>` fallback) and unions the static
/// declaration with the snapshot delta so hidden/unchanged regions never re-emit.
pub(crate) fn classify_message_impact(
    msg: &WorkbenchMsg,
    before: &ImpactSnapshot,
    after: &ImpactSnapshot,
) -> RegionMask {
    let delta = diff_impact_snapshots(before, after);
    if delta.is_all() {
        return RegionMask::ALL;
    }
    let static_mask = impact_table::static_message_mask(msg, before, after);
    if static_mask.is_all() {
        return RegionMask::ALL;
    }
    static_mask.union(delta)
}

/// Returns the delta mask derived solely from comparing `before` and `after` snapshots.
#[allow(clippy::too_many_lines, reason = "Flat scalar comparison across all eight regions")]
pub(crate) fn diff_impact_snapshots(before: &ImpactSnapshot, after: &ImpactSnapshot) -> RegionMask {
    if before.theme != after.theme
        || before.selected_theme_id_hash != after.selected_theme_id_hash
        || before.locale_rev != after.locale_rev
        || before.font_size != after.font_size
        || before.ui_scale_pct != after.ui_scale_pct
        || before.ui_font_size != after.ui_font_size
        || before.scale_bits != after.scale_bits
        || before.versions.topbar.workspace_gen != after.versions.topbar.workspace_gen
    {
        return RegionMask::ALL;
    }
    let mut mask = RegionMask::NONE;
    if before.left_open != after.left_open
        || before.right_open != after.right_open
        || before.bottom_open != after.bottom_open
        || before.docks != after.docks
        || before.drawer != after.drawer
        || before.diff_toolbar != after.diff_toolbar
        || before.has_commit_changes != after.has_commit_changes
        || before.unread_notifications != after.unread_notifications
        || before.layout_prefs_sig[..5] != after.layout_prefs_sig[..5]
        || before.panel_focus != after.panel_focus
        || before.left_active != after.left_active
        || before.right_active != after.right_active
        || before.bottom_active != after.bottom_active
    {
        mask = mask.union(RegionMask::ROOT);
    }
    if before.left_active != after.left_active || before.docks.left != after.docks.left {
        mask = mask.union(RegionMask::LEFT);
    }
    if before.right_active != after.right_active || before.docks.right != after.docks.right {
        mask = mask.union(RegionMask::RIGHT);
    }
    if before.bottom_active != after.bottom_active || before.drawer != after.drawer {
        mask = mask.union(RegionMask::BOTTOM);
    }
    if before.versions.topbar != after.versions.topbar
        || before.window_focused != after.window_focused
        || before.window_maximized != after.window_maximized
        || before.menu_expanded != after.menu_expanded
    {
        mask = mask.union(RegionMask::TOPBAR);
    }
    if before.versions.topbar.git_gen != after.versions.topbar.git_gen
        || before.versions.topbar.repo_op_state_tag != after.versions.topbar.repo_op_state_tag
    {
        mask = mask
            .union(RegionMask::TOPBAR)
            .union(RegionMask::LEFT)
            .union(RegionMask::EDITOR)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git));
        if before.branch_or_push_popup_open || after.branch_or_push_popup_open {
            mask = mask.union(RegionMask::OVERLAY);
        }
    }
    if before.versions.editor != after.versions.editor
        || before.tab_size != after.tab_size
        || before.word_wrap != after.word_wrap
        || before.line_numbers != after.line_numbers
        || before.preview_active != after.preview_active
        || before.diff_toolbar != after.diff_toolbar
        || before.diff_options_open != after.diff_options_open
        || before.tab_ui_sig != after.tab_ui_sig
        || before.find_bar_sig != after.find_bar_sig
        || before.inlay_sig != after.inlay_sig || before.hover_link_sig != after.hover_link_sig
        || before.multicursor_sig != after.multicursor_sig
        || before.git_gutter_sig != after.git_gutter_sig
        || before.gutter_popup_sig != after.gutter_popup_sig
        || before.missing_on_disk_sig != after.missing_on_disk_sig
    {
        mask = mask.union(RegionMask::EDITOR);
    }
    if before.versions.status != after.versions.status
        || before.tab_size != after.tab_size
        || before.multicursor_sig != after.multicursor_sig
        || before.versions.editor.active_doc_gen != after.versions.editor.active_doc_gen
    {
        mask = mask.union(RegionMask::STATUS);
    }
    if before.versions.left.explorer_gen != after.versions.left.explorer_gen
        || before.versions.left.scroll_offset != after.versions.left.scroll_offset
        || before.explorer_filter_sig != after.explorer_filter_sig
        || before.explorer_rename_sig != after.explorer_rename_sig
    {
        mask = mask.union(after.visible_dock_for(PanelId::Project));
    }
    if before.versions.bottom.terminal_gen != after.versions.bottom.terminal_gen
        || (before.active_input == ActiveInput::Terminal)
            != (after.active_input == ActiveInput::Terminal)
    {
        mask = mask.union(after.visible_dock_for(PanelId::Terminal));
    }
    if before.versions.bottom.git_log_stamp != after.versions.bottom.git_log_stamp
        || before.git_console != after.git_console
        || before.git_ui_sig != after.git_ui_sig
        || before.layout_prefs_sig[5..] != after.layout_prefs_sig[5..]
    {
        mask = mask.union(after.visible_dock_for(PanelId::Git));
        if before.output_sig != after.output_sig {
            mask = mask.union(after.visible_dock_for(PanelId::Output));
        }
        if before.git_popup_open || after.git_popup_open {
            mask = mask.union(RegionMask::OVERLAY);
        }
    }
    if before.versions.left.search_gen != after.versions.left.search_gen
        || before.search_ui_sig != after.search_ui_sig
    {
        mask = mask.union(after.visible_dock_for(PanelId::Search));
        if before.find_in_files_open || after.find_in_files_open {
            mask = mask.union(RegionMask::OVERLAY);
        }
    }
    if before.versions.right.outline_gen != after.versions.right.outline_gen || before.outline_ui_sig != after.outline_ui_sig {
        mask = mask.union(after.visible_dock_for(PanelId::Outline));
    }
    if before.versions.bottom.diag_gen != after.versions.bottom.diag_gen
        || before.problems_project != after.problems_project
    {
        mask = mask
            .union(RegionMask::STATUS)
            .union(RegionMask::EDITOR)
            .union(after.visible_dock_for(PanelId::Problems));
    }
    if before.commit_ui_sig != after.commit_ui_sig {
        mask = mask.union(after.visible_dock_for(PanelId::Commit));
    }
    if before.output_sig != after.output_sig {
        mask = mask.union(after.visible_dock_for(PanelId::Output));
    }
    if before.overlay_sig != after.overlay_sig
        || before.settings_cat != after.settings_cat
        || before.terminal_menu_open != after.terminal_menu_open
        || (before.lsp_popup_open || after.lsp_popup_open)
            && (before.versions.editor.active_doc_gen != after.versions.editor.active_doc_gen
                || before.versions.editor.cursor_line != after.versions.editor.cursor_line
                || before.versions.editor.cursor_column != after.versions.editor.cursor_column)
    {
        mask = mask.union(RegionMask::OVERLAY);
    }
    mask
}

fn hash_multicursor(shell: &ShellState) -> u64 {
    let carets = &shell.w6.editor_extra_carets;
    let sels = &shell.w6.editor_extra_selections;
    let mut h = (shell.w6.multi_cursor_count.max(1) as u64)
        ^ ((carets.len() as u64) << 16) ^ ((sels.len() as u64) << 32);
    for &c in carets { h = h.rotate_left(7) ^ c; }
    for &(s, e) in sels { h = h.rotate_left(9) ^ s ^ e.rotate_left(17); }
    h
}

pub(super) fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes { hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3_u64); }
    hash
}

fn hash_output(shell: &ShellState) -> u64 {
    let hub = &shell.output_hub;
    let mut h = u64::from(hub.active_channel as u8) ^ (u64::from(hub.word_wrap) << 8) ^ (u64::from(hub.tail_lock) << 9);
    for ch in crate::workbench_app::services::output::OutputChannel::ALL {
        h ^= (hub.filtered_lines(ch, &[]).len() as u64).rotate_left((ch as u32) * 5);
    }
    h
}

struct OverlayFlags { has_close: bool, terminal_menu: bool }

fn overlay_signature(state: &WorkbenchState, flags: OverlayFlags) -> u64 {
    let has_close = flags.has_close;
    let terminal_menu = flags.terminal_menu;
    let s = &state.shell;
    let mut h = 0_u64;
    h ^= s.open_popup.map_or(0, |p| 1 + p as u64);
    h ^= s.overflow_zone.map_or(0, |z| 1 + z as u64) << 4;
    h ^= u64::from(s.settings_open) << 8;
    h ^= u64::from(s.new_entry_prompt.is_some()) << 9;
    h ^= u64::from(s.w6.quick_open.open) << 10;
    h ^= u64::from(s.w6.floating_picker.open) << 11;
    h ^= u64::from(s.w6.find_in_files_open) << 12;
    h ^= u64::from(s.w6.rebase_dialog.is_some()) << 13;
    h ^= u64::from(s.w6.tab_menu.is_open()) << 14;
    h ^= u64::from(s.w6.explorer_menu_target.is_some()) << 15;
    h ^= u64::from(s.w6.explorer_rename_prompt.is_some()) << 16;
    h ^= u64::from(s.w6.explorer_trash_confirm.is_some()) << 17;
    h ^= u64::from(state.w10.shortcuts_modal.is_open()) << 18;
    h ^= u64::from(state.w10.stripe_menu.is_open()) << 19;
    h ^= u64::from(s.plugin_gui.consent_dialog_open) << 20;
    h ^= u64::from(s.push_preview_open) << 21;
    h ^= u64::from(s.w6.tabs_ui.mru_overlay_open) << 22;
    h ^= u64::from(s.commit_prompt.is_some()) << 23;
    h ^= u64::from(s.update_prompt.is_some()) << 24;
    h ^= u64::from(s.new_branch_open) << 25;
    h ^= u64::from(has_close) << 26;
    h ^= u64::from(terminal_menu) << 27;
    h ^= u64::from(s.w6.editor_context_menu.is_some()) << 28;
    if let Some((x, y)) = s.w6.editor_context_menu {
        h ^= (u64::from(x.to_bits()) << 1).rotate_left(13) ^ u64::from(y.to_bits()).rotate_left(29);
    }
    h ^= u64::from(s.notifications.drawer_open) << 29;
    h ^= s.statusbar_picker.impact_hash().rotate_left(30);
    h ^= u64::from(state.w10.tooltip.active().is_some()) << 31;
    h ^= s.settings.open_dropdown.map_or(0, |id| 1 + id as u64) << 32;
    let (toasts, _) = s.notifications.visible_toasts();
    h = h.rotate_left(7) ^ (toasts.len() as u64);
    if let Some(top) = toasts.first() { h = h.rotate_left(5) ^ top.id; }
    if let Some(notice) = s.notice.as_deref() { h = h.rotate_left(3) ^ hash_bytes(notice.as_bytes()); }
    if let Some(menu_ref) = s.w6.branch_menu_ref.as_deref() { h = h.rotate_left(11) ^ hash_bytes(menu_ref.as_bytes()); }
    if let Some(t) = state.w10.tooltip.active() {
        let a = t.anchor();
        let rect_h = u64::from(a.origin.x.0.to_bits()) ^ u64::from(a.origin.y.0.to_bits()).rotate_left(16) ^ u64::from(a.size.width.0.to_bits()).rotate_left(32) ^ u64::from(a.size.height.0.to_bits()).rotate_left(48);
        h = h.rotate_left(5) ^ t.shown_gen() ^ hash_bytes(t.label_key().as_bytes()) ^ t.dynamic_text().map_or(0, |s| hash_bytes(s.as_bytes())) ^ rect_h;
    }
    if let Some(prompt) = s.new_entry_prompt.as_ref() { h = h.rotate_left(3) ^ hash_bytes(prompt.input.as_bytes()); }
    // Track breadcrumb dropdown transitions so async wake polls invalidate `REGION_OVERLAY`.
    let bc = &s.breadcrumb_dropdown;
    let mut bc_hash = u64::from(bc.open) | (u64::from(bc.loading) << 1) | (u64::from(bc.error.is_some()) << 2);
    bc_hash = bc_hash.rotate_left(5) ^ (bc.entries.len() as u64);
    bc_hash = bc_hash.rotate_left(5) ^ (bc.selected as u64);
    bc_hash = bc_hash.rotate_left(5) ^ bc.focused_index.map_or(0, |i| 1 + i as u64);
    if let Some(dir) = bc.target_dir.as_ref() { bc_hash = bc_hash.rotate_left(5) ^ hash_bytes(dir.to_string_lossy().as_bytes()); }
    if let Some(err) = bc.error.as_deref() { bc_hash = bc_hash.rotate_left(3) ^ hash_bytes(err.as_bytes()); }
    h = h.rotate_left(7) ^ bc_hash;
    if let Ok(c) = state.controller.try_borrow() { h = h.rotate_left(3) ^ c.git_log().overlay_impact_hash(); }
    h = h.rotate_left(3) ^ hash_bytes(s.branch_filter.as_bytes());
    h = h.rotate_left(3) ^ hash_bytes(s.new_branch_name.as_bytes());
    h = h.rotate_left(3) ^ hash_bytes(s.w6.quick_open.query.as_bytes());
    h = h.rotate_left(3) ^ s.w6.recent_files.impact_hash() ^ s.w6.file_structure.impact_hash().rotate_left(11) ^ s.w6.compare_branch.impact_hash().rotate_left(23);
    h = h.rotate_left(3) ^ (s.tab_overflow_page as u64) ^ (s.w6.settings_body_scroll as u64).rotate_left(17) ^ (s.w6.settings_tree_scroll as u64).rotate_left(31);
    h = h.rotate_left(3) ^ state.lsp_bridge.overlay_impact_hash();
    h ^ crate::workbench_app::emit::project::explorer::new_popup::new_popup_impact_hash() ^ crate::workbench_app::emit::overlays::gutter_menu::gutter_menu_impact_hash(s).rotate_left(13) ^ crate::workbench_app::emit::overlays::blame_popover::blame_popover_impact_hash(s).rotate_left(29) ^ crate::workbench_app::emit::overlays::branch::branch_popup_impact_hash(state).rotate_left(17) ^ s.settings.search_impact_hash().rotate_left(23)
}
