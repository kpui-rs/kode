// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Explorer row metrics, icon sizing, active-file tint, guides, and rounded pills.

use super::*;

#[test]
fn classifies_explorer_file_extensions_consistently() {
    use crate::icons::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
    assert_eq!(classify_entry_icon("main.rs", EntryKind::File), FileIconKind::Rust);
    assert_eq!(classify_entry_icon("Cargo.toml", EntryKind::File), FileIconKind::Cargo);
    assert_eq!(classify_entry_icon("settings.json", EntryKind::File), FileIconKind::Json);
    assert_eq!(classify_entry_icon("ci.yaml", EntryKind::File), FileIconKind::Yaml);
    assert_eq!(classify_entry_icon("README.md", EntryKind::File), FileIconKind::Markdown);
    assert_eq!(classify_entry_icon("app.tsx", EntryKind::File), FileIconKind::TypeScriptReact);
    assert_eq!(classify_entry_icon("index.js", EntryKind::File), FileIconKind::JavaScript);
    assert_eq!(classify_entry_icon("App.java", EntryKind::File), FileIconKind::Jvm);
    assert_eq!(classify_entry_icon("Main.kt", EntryKind::File), FileIconKind::Jvm);
    assert_eq!(classify_entry_icon("pom.xml", EntryKind::File), FileIconKind::Html);
    assert_eq!(classify_entry_icon(".gitignore", EntryKind::File), FileIconKind::Git);
    assert_eq!(classify_entry_icon("LICENSE", EntryKind::File), FileIconKind::License);
}

#[test]
fn explorer_root_rows_show_cleaned_workspace_path_only_at_depth_zero() {
    assert_eq!(
        root_row_display_path_parts(0, "", r"\\?\C:\kong\kode"),
        Some(r"C:\kong\kode".to_owned())
    );
    assert_eq!(
        root_row_display_path_parts(0, "//?/C:/kong/kode", r"C:\primary"),
        Some("C:/kong/kode".to_owned())
    );
    assert_eq!(root_row_display_path_parts(1, "src", r"C:\kong\kode"), None);
    assert!(!kode_core::strip_verbatim_prefix(r"\\?\C:\kong\kode").contains(r"\\?\"));
}

#[test]
fn explorer_rows_use_idea_24px_metrics() {
    assert!((ROW_HEIGHT_PX - 24.0).abs() < f32::EPSILON);
    assert!((TREE_INDENT - 16.0).abs() < f32::EPSILON);
}

#[test]
fn marks_gitignore_as_dimmed_filename() {
    assert!(is_dimmed_filename(".gitignore"));
    assert!(is_dimmed_filename(".GITIGNORE"));
    assert!(!is_dimmed_filename("main.rs"));
}

#[test]
fn indent_guide_override_dimensions_are_valid() {
    let flags = LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H;
    let rail = LayoutOverride::new_checked(
        crate::workbench_app::chrome::tokens::INDENT_RAIL_WIDTH_PX,
        ROW_HEIGHT_PX,
        0.0,
        0.0,
        flags,
    )
    .unwrap_or_else(|e| panic!("rail override invalid: {e}"));
    assert!((rail.width_px() - 1.0).abs() < f32::EPSILON);
    assert!((rail.height_px() - ROW_HEIGHT_PX).abs() < f32::EPSILON);
}

#[test]
fn overlay_scrollbar_anchors_to_right_edge_of_explorer_viewport() {
    let track_w = crate::workbench_app::emit::scrollbar::SCROLLBAR_TRACK_WIDTH_PX;
    let thumb_w = crate::workbench_app::emit::scrollbar::SCROLLBAR_THUMB_WIDTH_PX;
    assert!((track_w - 12.0).abs() < f32::EPSILON);
    assert!((thumb_w - 6.0).abs() < f32::EPSILON);
    let track_x = LEFT_DOCK - track_w;
    assert!((track_x + track_w - LEFT_DOCK).abs() < f32::EPSILON);
    let thumb = crate::workbench_app::emit::scrollbar::compute_thumb(0, 20, 200, 520.0)
        .unwrap_or_else(|| panic!("expected overflow thumb"));
    assert!(thumb.height_px >= 24.0);
}

#[test]
fn explorer_indent_guides_use_dedicated_guide_style_only() {
    let source = include_str!("label.rs");
    let thumb = concat!("scrollbar", "_thumb");
    let track = concat!("scrollbar", "_track");
    assert!(
        !source.contains(thumb),
        "indent guides must never reuse the scrollbar thumb style"
    );
    assert!(
        !source.contains(track),
        "indent guides must never reuse the scrollbar track style"
    );
    assert!(
        source.contains("editor.indent_guide"),
        "indent guides must use the dedicated editor indent-guide color"
    );
}

#[test]
fn explorer_rows_select_with_winc_rounded_pills() {
    let tokens_radius = crate::workbench_app::chrome::tokens::RADIUS_LIST_ROW;
    let row_radius = crate::workbench_app::chrome::tokens::RADIUS_ROW;
    assert!((tokens_radius - row_radius).abs() < f32::EPSILON);
    assert!((tokens_radius - 6.0).abs() < f32::EPSILON);
    let (x, y, w, h) = explorer_row_pill_geometry(268.0, 48.0);
    assert!((x - 8.0).abs() < f32::EPSILON);
    assert!((y - 49.0).abs() < f32::EPSILON);
    assert!((w - 252.0).abs() < f32::EPSILON);
    assert!((h - 22.0).abs() < f32::EPSILON);
}

#[test]
fn explorer_entry_icon_px_is_uniform_16_at_default_ui_font() {
    assert!((explorer_entry_icon_px(13) - 16.0).abs() < f32::EPSILON);
    assert!(explorer_entry_icon_px(12) >= 14.0);
    assert!(explorer_entry_icon_px(16) >= explorer_entry_icon_px(13));
}

#[test]
fn active_editor_file_match_normalizes_separators_and_ignores_dirs() {
    assert!(is_active_editor_file(r"src\main.rs", "src/main.rs", false));
    assert!(!is_active_editor_file("src/main.rs", "src/main.rs", true));
    assert!(!is_active_editor_file("", "src/main.rs", false));
}

#[test]
fn explorer_row_labels_and_chain_separators_never_use_shrunk_dim_or_xs_styles() {
    let dir_git = include_str!("git_dir_status.rs");
    let sig = "pub(super) fn row_label_git_style(";
    let fn_start = dir_git
        .find(sig)
        .unwrap_or_else(|| panic!("row_label_git_style missing"));
    let body_start = fn_start + sig.len();
    let body_end = dir_git[body_start..]
        .find("#[cfg(test)]")
        .unwrap_or(dir_git.len() - body_start);
    let body = &dir_git[body_start..body_start + body_end];
    assert!(
        !body.contains("git_style("),
        "row_label_git_style must use base-sized explorer_git_* styles, never xs git_style"
    );
    assert!(
        !body.contains("text.dim"),
        "row_label_git_style must use base-sized explorer_git_ignored, never sm text.dim"
    );
    let label_src = include_str!("label.rs");
    let emit_start = label_src
        .find("pub(super) fn emit_row_label(")
        .unwrap_or_else(|| panic!("emit_row_label missing"));
    let emit_end = label_src[emit_start..]
        .find("fn truncate_token(")
        .unwrap_or_else(|| panic!("truncate_token missing"));
    assert!(
        label_src[emit_start..emit_start + emit_end].contains("explorer_git_ignored"),
        "compact chain separators must use base-sized explorer_git_ignored"
    );
}

fn srgb_luminance(color: kpui::types::Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let lin = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(fg: kpui::types::Color, bg: kpui::types::Color) -> f32 {
    let l1 = srgb_luminance(fg);
    let l2 = srgb_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

#[test]
fn explorer_selected_row_uses_wcag_aa_blue_highlight_in_dark_and_light() {
    let dark_bg = explorer_selected_row_bg(
        crate::workbench_app::theme::UiTheme::Dark,
        crate::workbench_app::theme::UiTheme::Dark.colors(),
    );
    assert_eq!(dark_bg, DARK_EXPLORER_SELECTED_BG);
    assert!(
        contrast_ratio(kpui::types::Color::WHITE, dark_bg) >= 7.0,
        "dark blue explorer selection must give >= 7:1 vs white text"
    );
    let light_colors = crate::workbench_app::theme::UiTheme::Light.colors();
    let light_bg = explorer_selected_row_bg(
        crate::workbench_app::theme::UiTheme::Light,
        light_colors,
    );
    let [r, g, b, _] = light_bg.to_rgba8_premul();
    assert!(b > r && b > g, "light selection must be crisp sky-blue: ({r},{g},{b})");
    assert!(
        contrast_ratio(light_colors.text_body, light_bg) >= 4.5,
        "light sky-blue explorer selection must clear WCAG AA >= 4.5:1 vs dark ink"
    );
}

#[test]
fn explorer_header_emits_minimal_four_icon_toolbar_and_options_menu_keeps_file_actions() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-w28-explorer-hdr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let host = kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let _ = session.runtime.rebuild_frame();
    let left_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or(&[]);
    let header_key = key("kode/dock/header");
    let tools_key = header_key.child(2);
    let header_icons: Vec<_> = left_slots
        .iter()
        .filter(|slot| {
            slot.key == header_key.child(1).child(2)
                || slot.key == header_key.child(10).child(1)
                || slot.key == header_key.child(11).child(1)
                || slot.key == header_key.child(30).child(1)
                || slot.key == header_key.child(31).child(1)
        })
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_icon_source(session.scopes.left, slot)
        })
        .collect();
    assert!(header_icons.contains(&KodeIcon::ChevronDown.source()));
    assert!(header_icons.contains(&KodeIcon::Locate.source()));
    assert!(header_icons.contains(&KodeIcon::CollapseAll.source()));
    assert!(header_icons.contains(&KodeIcon::MoreVertical.source()));
    assert!(header_icons.contains(&KodeIcon::Minus.source()));
    assert!(!header_icons.contains(&KodeIcon::NewFile.source()));
    assert!(!header_icons.contains(&KodeIcon::NewFolder.source()));
    assert!(!header_icons.contains(&KodeIcon::Refresh.source()));
    assert!(!header_icons.contains(&KodeIcon::MoreHorizontal.source()));
    let tool_button_count = left_slots
        .iter()
        .filter(|slot| {
            [
                header_key.child(10),
                header_key.child(11),
                header_key.child(12),
                header_key.child(13),
                header_key.child(14),
                header_key.child(30),
                header_key.child(31),
            ]
            .contains(&slot.key)
                && slot.key != tools_key
        })
        .count();
    assert_eq!(tool_button_count, 4, "Project header must emit exactly 4 tool buttons");
    assert_explorer_options_menu_items(&mut session);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_explorer_options_menu_items(
    session: &mut crate::fixture::WorkbenchSession<kpui::host::HeadlessHost>,
) {
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::TogglePopup(
            crate::workbench_app::shell_state::PopupKind::ExplorerMore,
        ))
        .unwrap_or_else(|e| panic!("open explorer options: {e}"));
    let _ = session.runtime.rebuild_frame();
    let overlay = session.scopes.overlay;
    let overlay_slots = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    let menu_labels: Vec<String> = overlay_slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| match session.runtime.kernel().committed_a11y(overlay, idx as u32) {
            Some((SemanticRole::MenuItem, name)) => Some(name.to_owned()),
            _ => None,
        })
        .collect();
    for key_id in [
        "explorer-menu-filter-files",
        "explorer-menu-new-file",
        "explorer-menu-new-folder",
        "explorer-menu-sort-name",
        "explorer-menu-sort-type",
        "explorer-menu-folders-first",
        "explorer-menu-hide-dotfiles",
        "explorer-menu-show-ignored",
        "common-refresh",
    ] {
        let expected = crate::workbench_app::i18n::tr(key_id);
        assert!(
            menu_labels.iter().any(|l| l == &expected),
            "missing Explorer options menu item {expected:?} in {menu_labels:?}"
        );
    }
}

#[test]
fn explorer_selected_row_uses_pure_blue_quad_with_zero_canvas_primitives() {
    use kpui::prelude::{Px, Size, StateMask, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-w29-explorer-quad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let host = kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let _ = session.runtime.rebuild_frame();
    let kernel = session.runtime.kernel();
    let left_slots = kernel
        .committed_scope_slots(session.scopes.left)
        .unwrap_or(&[]);
    assert!(
        left_slots
            .iter()
            .all(|s| kernel.committed_canvas_commands(session.scopes.left, s).is_none()),
        "Explorer must emit zero Canvas slots (pure styled quads only)"
    );
    assert!(
        session.runtime.frame_plan().canvas_primitives().is_empty(),
        "clean workbench frame must emit zero CanvasPrimitives from Explorer"
    );
    let palette =
        crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeDark);
    let first_row_key = session
        .controller
        .borrow_mut()
        .view()
        .explorer_rows
        .iter()
        .find(|r| r.selected)
        .map(|r| r.key);
    if let Some(row_key) = first_row_key {
        let rk = kpui::prelude::NodeKey::from_row(row_key);
        assert!(
            !left_slots.iter().any(|s| s.key == rk.child(9)),
            "selected explorer row must not emit legacy child(9) canvas backdrop"
        );
        let row_slot = left_slots
            .iter()
            .find(|s| s.key == rk)
            .unwrap_or_else(|| panic!("missing selected explorer row slot"));
        let resolved = session
            .runtime
            .style_table()
            .resolve(row_slot.style, StateMask::NONE, &palette)
            .unwrap_or_else(|e| panic!("resolve row style: {e:?}"));
        assert_eq!(resolved.background(), DARK_EXPLORER_SELECTED_BG);
        assert!((resolved.corner_radii().top_left.0 - 6.0).abs() <= f32::EPSILON);
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clean_perf_20000_frame_emits_zero_canvas_primitives_and_keeps_14px_track() {
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w29-clean-canvas-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let mut src = String::with_capacity(64_000);
    for i in 0..4_000 {
        src.push_str(&format!("pub fn item_{i:05}(x: u32) -> u32 {{\n    let y = x + {i};\n    y\n}}\n\n"));
    }
    std::fs::write(dir.join("perf_20000.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("perf_20000.rs");
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .controller
        .borrow_mut()
        .scroll_active_vertical(2);
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    assert!(
        session.runtime.frame_plan().canvas_primitives().is_empty(),
        "clean perf_20000 frame must emit zero CanvasPrimitives (Explorer + overview ruler)"
    );
    let ruler_key = kpui::prelude::NodeKey::from_str("kode/editor/surface").child(31);
    let editor_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    assert!(
        editor_slots.iter().any(|s| s.key == ruler_key),
        "unified 14px overview_ruler_track quad must remain emitted"
    );
    assert!(
        !editor_slots.iter().any(|s| s.key == ruler_key.child(2)),
        "clean frame with zero marks must skip empty OverviewRuler subtree"
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
