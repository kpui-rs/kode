// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the unified Command Palette catalog and preset shortcut badges.

use super::*;
use crate::keymap::default_effective_keymap;
use kode_core::services::ContextKeyService;

/// Confirms preset-aware shortcut resolution switches dynamically across presets.
#[test]
fn preset_shortcut_for_command_syncs_across_all_three_presets() {
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "quickopen.files"),
        "Ctrl+Shift+N"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::VsCode, "quickopen.files"),
        "Ctrl+P"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::Eclipse, "quickopen.files"),
        "Ctrl+Shift+R"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::VsCode, "view.settings"),
        "Ctrl+,"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "view.settings"),
        "Ctrl+Alt+S"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::Eclipse, "lsp.goto_definition"),
        "F3"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::VsCode, "lsp.goto_definition"),
        "F12"
    );
}

/// Confirms palette badges and `UnifiedCommandRegistry` share keymap bindings.
#[test]
fn catalog_and_unified_registry_share_jsonc_shortcuts() {
    let reg = unified_command_registry();
    assert_eq!(reg.all().len(), resolved_commands().len());
    let ctx = ContextKeyService::default();
    let projected = reg.palette_entries(
        &ctx,
        "dev.toggle_perf_hud",
        Some(default_effective_keymap()),
        5,
    );
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].shortcut, "Ctrl+Shift+Alt+P");

    let by_id = |id: &str| resolved_commands().iter().find(|c| c.id == id);
    assert_eq!(
        by_id("quickopen.files").map(|c| c.shortcut),
        Some("Ctrl+Shift+N")
    );
    assert_eq!(by_id("editor.find").map(|c| c.shortcut), Some("Ctrl+F"));
    assert_eq!(by_id("editor.replace").map(|c| c.shortcut), Some("Ctrl+R"));
    assert_eq!(
        by_id("file.close_tab").map(|c| c.shortcut),
        Some("Ctrl+F4")
    );
    assert_eq!(
        by_id("view.toggle_bottom_dock").map(|c| c.shortcut),
        Some("Alt+F12")
    );
}

/// Confirms daily-driver Edit commands appear with preset shortcut badges.
#[test]
fn daily_driver_edit_commands_resolve_with_preset_badges() {
    let cmds = resolved_commands();
    for (id, action) in [
        ("editor.duplicate_line", QuickOpenAction::DuplicateLine),
        ("editor.move_line_up", QuickOpenAction::MoveLineUp),
        ("editor.move_line_down", QuickOpenAction::MoveLineDown),
    ] {
        assert_eq!(cmds.iter().find(|c| c.id == id).map(|c| c.action), Some(action));
    }
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "editor.duplicate_line"),
        "Ctrl+D"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "editor.move_line_up"),
        "Alt+Shift+Up"
    );
    assert_eq!(
        preset_shortcut_for_command(KeymapPreset::IntelliJIdea, "editor.move_line_down"),
        "Alt+Shift+Down"
    );
    for (id, action, badge) in [
        ("editor.join_lines", QuickOpenAction::JoinLines, "Ctrl+Shift+J"),
        ("editor.toggle_case", QuickOpenAction::ToggleCase, "Ctrl+Shift+U"),
        ("editor.extend_selection", QuickOpenAction::ExtendSelection, "Ctrl+W"),
        ("editor.shrink_selection", QuickOpenAction::ShrinkSelection, "Ctrl+Shift+W"),
        ("editor.sort_asc", QuickOpenAction::SortLinesAsc, ""),
        ("editor.sort_desc", QuickOpenAction::SortLinesDesc, ""),
    ] {
        assert_eq!(cmds.iter().find(|c| c.id == id).map(|c| c.action), Some(action));
        assert_eq!(preset_shortcut_for_command(KeymapPreset::IntelliJIdea, id), badge);
    }
    let en = include_str!("../../../../../crates/kode_core/locales/en-US/editor.ftl");
    let zh = include_str!("../../../../../crates/kode_core/locales/zh-CN/editor.ftl");
    assert!(en.contains("cmd-edit-toggle-case = Toggle Case"));
    assert!(zh.contains("cmd-edit-toggle-case = 切换大小写"));
}

#[test]
fn join_case_and_delete_line_chords_resolve_without_conflicts() {
    use crate::workbench_app::input::keymap::{FocusScope, ResolvedKeyAction, resolve_chord};
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Shift+J"),
        Some(ResolvedKeyAction::JoinLines)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Shift+U"),
        Some(ResolvedKeyAction::ToggleCase)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Y"),
        Some(ResolvedKeyAction::DeleteLine)
    );
    assert!(crate::keymap::conflicts().is_empty());
    assert!(default_effective_keymap().conflicts().is_empty());
}
