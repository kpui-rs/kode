// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Explorer drag lifecycle, reachable inline filter toggle, and view options.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::WindowId;

use super::{
    encode_drag_begin, encode_drag_drop, encode_drag_hover, encode_drag_hover_clear,
    encode_drag_release, encode_filter_toggle, encode_toggle_dotfiles, encode_toggle_sort_mode,
    reduce_explorer_drag,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::project::explorer::view_options::{
    ExplorerSortMode, ExplorerViewOptions,
};
use crate::workbench_app::input::dismiss_overlays;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kode-drag-msg-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_state(root: &Path) -> WorkbenchState {
    let controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("{e}"));
    let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::new(1, win_gen))
}

#[test]
fn reducer_handles_drag_move_hover_reject_and_escape_cancel() {
    let tmp = Scratch::new("lifecycle");
    let _ = fs::create_dir_all(tmp.0.join("src/nested"));
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let _ = fs::write(tmp.0.join("src/item.rs"), "fn f() {}\n");

    let mut state = make_state(&tmp.0);
    let src_id = state.paths.borrow_mut().intern("src/item.rs");
    let dir_src_id = state.paths.borrow_mut().intern("src");
    let nested_id = state.paths.borrow_mut().intern("src/nested");
    let dst_id = state.paths.borrow_mut().intern("dst");

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(nested_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("src/nested"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_some());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover_clear(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(tmp.0.join("src/item.rs").exists());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.controller.borrow().explorer_ops().drag_is_active());
    assert!(dismiss_overlays(&mut state));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("dst"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(tmp.0.join("dst/item.rs").exists());
    assert!(!tmp.0.join("src/item.rs").exists());
}

#[test]
fn normal_folder_click_cancels_silently_without_notice() {
    let tmp = Scratch::new("folder-click");
    let _ = fs::create_dir_all(tmp.0.join("crates"));
    let mut state = make_state(&tmp.0);
    let dir_id = state.paths.borrow_mut().intern("crates");

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_drop(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("crates").is_dir());

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("crates").is_dir());
}

#[test]
fn normal_file_click_does_not_leave_sticky_drag() {
    let tmp = Scratch::new("file-click");
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let _ = fs::write(tmp.0.join("Cargo.toml"), "[package]\n");
    let mut state = make_state(&tmp.0);
    let file_id = state.paths.borrow_mut().intern("Cargo.toml");
    let dst_id = state.paths.borrow_mut().intern("dst");

    reduce_explorer_drag(&mut state, encode_drag_begin(file_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());

    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("Cargo.toml").exists());
    assert!(!tmp.0.join("dst/Cargo.toml").exists());
}

#[test]
fn more_menu_toggles_filter_bar_sort_mode_and_dotfiles_and_dismisses_popup() {
    let tmp = Scratch::new("more-menu");
    let mut state = make_state(&tmp.0);
    assert_eq!(state.shell.w6.explorer_view_options, ExplorerViewOptions::default());
    assert_eq!(
        state.controller.borrow().explorer_view_options(),
        ExplorerViewOptions::default()
    );

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_filter_toggle()).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_filter_open);
    assert!(state.shell.w6.explorer_filter_focused);
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_filter_toggle()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.w6.explorer_filter_open);

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_toggle_sort_mode()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_view_options.sort_mode, ExplorerSortMode::Type);
    assert_eq!(
        state.controller.borrow().explorer_view_options().sort_mode,
        ExplorerSortMode::Type
    );
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_toggle_sort_mode()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_view_options.sort_mode, ExplorerSortMode::Name);
    assert_eq!(
        state.controller.borrow().explorer_view_options().sort_mode,
        ExplorerSortMode::Name
    );

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_toggle_dotfiles()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.w6.explorer_view_options.show_dotfiles);
    assert!(!state.controller.borrow().explorer_view_options().show_dotfiles);
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_toggle_dotfiles()).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_view_options.show_dotfiles);
    assert!(state.controller.borrow().explorer_view_options().show_dotfiles);
}

#[test]
fn drag_move_of_file_and_folder_updates_open_tabs_preserving_dirty_cursor_and_scroll() {
    let tmp = Scratch::new("tab-sync");
    let _ = fs::create_dir_all(tmp.0.join("src/sub"));
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let initial = (0..40).map(|i| format!("line {i}\n")).collect::<String>();
    let _ = fs::write(tmp.0.join("src/moved.rs"), &initial);
    let _ = fs::write(tmp.0.join("src/sub/deep.rs"), &initial);

    let mut state = make_state(&tmp.0);
    {
        let mut c = state.controller.borrow_mut();
        let _ = c.open_file("src/moved.rs").unwrap_or_else(|e| panic!("{e}"));
        let _ = c.open_file("src/sub/deep.rs").unwrap_or_else(|e| panic!("{e}"));
        c.jump_to_line_col(12, 1);
        c.scroll_active_vertical(5);
        c.insert_text_at_cursor("// unsaved\n").unwrap_or_else(|e| panic!("{e}"));
    }
    let (saved_line, saved_col, saved_scroll) = {
        let mut c = state.controller.borrow_mut();
        let view = c.view();
        let vs = c.active_view_state();
        (view.cursor_line, view.cursor_column, vs.scroll_line)
    };
    let moved_id = state.paths.borrow_mut().intern("src/moved.rs");
    let sub_id = state.paths.borrow_mut().intern("src/sub");
    let dst_id = state.paths.borrow_mut().intern("dst");

    // Drag individual file into dst/.
    reduce_explorer_drag(&mut state, encode_drag_begin(moved_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));

    // Drag folder containing dirty open deep.rs into dst/.
    reduce_explorer_drag(&mut state, encode_drag_begin(sub_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));

    let mut c = state.controller.borrow_mut();
    let view = c.view();
    let paths: Vec<String> = view.tabs.iter().map(|t| t.path.clone()).collect();
    assert!(paths.contains(&"dst/moved.rs".to_owned()), "got {paths:?}");
    assert!(paths.contains(&"dst/sub/deep.rs".to_owned()), "got {paths:?}");
    let active = c.active_tab().unwrap_or_else(|| panic!("active tab missing"));
    assert_eq!(active.display_path(), "dst/sub/deep.rs");
    assert!(active.buffer().is_dirty(), "unsaved edits must stay dirty after move");
    assert!(
        active.buffer().read_text().unwrap_or_default().contains("// unsaved\n"),
        "unsaved text must be preserved after folder move"
    );
    assert_eq!((view.cursor_line, view.cursor_column), (saved_line, saved_col));
    assert_eq!(c.active_view_state().scroll_line, saved_scroll);
}

#[test]
fn drop_target_validation_rejects_cycles_and_invalidates_left_region() {
    use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
    use crate::workbench_app::regions::RegionMask;
    use crate::workbench_app::services::notifications::ToastSeverity;
    use crate::workbench_app::shell_state::PanelId;

    let sources = vec!["src".to_owned()];
    assert!(!super::is_drop_target_valid(&sources, "src", false));
    assert!(!super::is_drop_target_valid(&sources, "src/nested", false));
    assert!(!super::is_drop_target_valid(&sources, "", false));
    assert!(super::is_drop_target_valid(&sources, "dst", false));
    assert!(super::is_drop_target_valid(&sources, "", true));

    let tmp = Scratch::new("impact-toast");
    let _ = fs::create_dir_all(tmp.0.join("src/nested"));
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let mut state = make_state(&tmp.0);
    state.shell.activate_panel(PanelId::Project);
    let src_id = state.paths.borrow_mut().intern("src");
    let nested_id = state.paths.borrow_mut().intern("src/nested");
    let dst_id = state.paths.borrow_mut().intern("dst");

    let before_hover = ImpactSnapshot::capture(&state);
    reduce_explorer_drag(&mut state, encode_drag_begin(src_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id)).unwrap_or_else(|e| panic!("{e}"));
    let after_valid_hover = ImpactSnapshot::capture(&state);
    assert!(
        diff_impact_snapshots(&before_hover, &after_valid_hover).contains(RegionMask::LEFT),
        "hovering a valid drop folder must invalidate REGION_LEFT"
    );

    reduce_explorer_drag(&mut state, encode_drag_hover(nested_id)).unwrap_or_else(|e| panic!("{e}"));
    let after_invalid_hover = ImpactSnapshot::capture(&state);
    assert!(
        diff_impact_snapshots(&after_valid_hover, &after_invalid_hover).contains(RegionMask::LEFT),
        "moving hover onto a blocked descendant must invalidate REGION_LEFT"
    );

    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1, "cycle drop rejection must emit a warning toast");
    assert_eq!(toasts[0].severity, ToastSeverity::Warning);
    assert!(tmp.0.join("src/nested").is_dir());
}

#[test]
fn drop_target_colors_use_accent_for_valid_and_error_for_invalid_in_both_themes() {
    use crate::workbench_app::emit::project::explorer::drop_target_colors;
    use crate::workbench_app::theme::UiTheme;
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let (valid_fill, valid_border) = drop_target_colors(true, colors);
        assert_eq!(valid_border, colors.accent);
        assert!(valid_fill.to_rgba8_premul()[3] > 0 && valid_fill.to_rgba8_premul()[3] < 255);
        let (bad_fill, bad_border) = drop_target_colors(false, colors);
        assert_eq!(bad_border, colors.err);
        assert!(bad_fill.to_rgba8_premul()[3] > 0 && bad_fill.to_rgba8_premul()[3] < 255);
    }
}

#[test]
fn sort_mode_and_folders_first_persist_validate_and_hydrate_on_restart() {
    use super::{encode_set_sort_mode, encode_toggle_folders_first};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::WorkbenchSettings;
    use crate::workbench_app::messages::impact::{ImpactSnapshot, classify_message_impact};
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::regions::RegionMask;
    use crate::workbench_app::shell_state::{PanelId, SettingsState};
    use kode_core::workbench::config::schema::{ConfigProblemSeverity, load_layered_config};
    use kode_core::workbench::ConfigTier5;
    use kpui::prelude::{HeadlessHost, Px, Size};

    let tmp = Scratch::new("sort-persist");
    let _ = fs::create_dir_all(tmp.0.join("zeta_dir"));
    let _ = fs::write(tmp.0.join("alpha.toml"), "a = 1\n");
    let _ = fs::write(tmp.0.join("beta.rs"), "fn b() {}\n");
    let _ = fs::write(tmp.0.join("gamma.md"), "# g\n");
    let settings_path = tmp.0.join("settings.jsonc");

    let mut state = make_state(&tmp.0);
    state.shell.activate_panel(PanelId::Project);
    state.shell.settings = SettingsState::default().with_file_path(settings_path.clone());

    let before = ImpactSnapshot::capture(&state);
    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    let msg_type = WorkbenchMsg::ExplorerDrag(encode_set_sort_mode(ExplorerSortMode::Type));
    reduce_explorer_drag(&mut state, encode_set_sort_mode(ExplorerSortMode::Type))
        .unwrap_or_else(|e| panic!("{e}"));
    let after = ImpactSnapshot::capture(&state);
    assert!(classify_message_impact(&msg_type, &before, &after).contains(RegionMask::LEFT));
    assert!(state.shell.open_popup.is_none());
    assert_eq!(state.shell.w6.explorer_view_options.sort_mode, ExplorerSortMode::Type);

    let msg_ff = WorkbenchMsg::ExplorerDrag(encode_toggle_folders_first());
    reduce_explorer_drag(&mut state, encode_toggle_folders_first())
        .unwrap_or_else(|e| panic!("{e}"));
    let after_ff = ImpactSnapshot::capture(&state);
    assert!(classify_message_impact(&msg_ff, &after, &after_ff).contains(RegionMask::LEFT));
    assert!(!state.shell.w6.explorer_view_options.folders_first);

    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("read: {e}"));
    let report = load_layered_config(&[(ConfigTier5::Global, "settings.jsonc", &disk)]);
    assert!(
        report.problems.iter().all(|p| p.severity != ConfigProblemSeverity::Error),
        "explorer sort settings must validate cleanly: {:?}",
        report.problems
    );

    let reloaded = SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reloaded.explorer_sort_by, ExplorerSortMode::Type);
    assert!(!reloaded.explorer_folders_first);

    // Startup hydration restores both controller and ShellState view options.
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        reloaded,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &tmp.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let hydrated = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .shell
        .w6
        .explorer_view_options;
    assert_eq!(hydrated.sort_mode, ExplorerSortMode::Type);
    assert!(!hydrated.folders_first);
    assert_eq!(
        session.controller.borrow().explorer_view_options().sort_mode,
        ExplorerSortMode::Type
    );
    assert!(!session.controller.borrow().explorer_view_options().folders_first);
    drop(session);
}
