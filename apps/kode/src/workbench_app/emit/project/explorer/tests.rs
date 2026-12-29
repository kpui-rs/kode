// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Explorer row metrics, icon sizing, active-file tint, guides, and Winc pills.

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
    let helpers = include_str!("row_helpers.rs");
    let fn_start = helpers
        .find("pub(super) fn file_label_style(")
        .unwrap_or_else(|| panic!("file_label_style missing"));
    let body = &helpers[fn_start..];
    assert!(
        !body.contains("git_style("),
        "file_label_style must use base-sized explorer_git_* styles, never xs git_style"
    );
    assert!(
        !body.contains("text.dim"),
        "file_label_style must use base-sized explorer_git_ignored, never sm text.dim"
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
