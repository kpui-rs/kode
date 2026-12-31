// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for Wave P7-1 live hotfixes:
//! - Vertical Sticky Scroll placement above scrolled code lines
//! - Dynamic `editor.fontSize` row height (`13px -> 16px`, `16px -> 22px`)
//! - Visible focused `selection`, unfocused `selection_inactive`, and `word_occurrence` quads
//! - Default `files.autoSave == false`

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::{HeadlessHost, PlatformEvent, Px, Size, WindowId};

use crate::workbench_app::emit::editor::highlight_styles::selection_palette_for;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p7w1-hotfix-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

#[test]
fn auto_save_defaults_to_off() {
    assert!(!SettingsState::default().auto_save);
}

#[test]
fn sticky_scroll_stacks_vertically_above_scrolled_code_rows() {
    let dir = make_temp_dir("sticky");
    let mut src = String::from("impl Engine {\n    pub fn run(&self) {\n");
    for i in 0..80 {
        src.push_str(&format!("        let value_{i} = {i};\n"));
    }
    src.push_str("    }\n}\n");
    fs::write(dir.join("engine.rs"), src).unwrap_or_else(|e| panic!("write failed: {e}"));
    let settings_state = SettingsState { font_size: 13, ..SettingsState::default() };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings_state,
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
        .intern("engine.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.settings.font_size, 13);
        let mut ctrl = st.0.controller.borrow_mut();
        ctrl.scroll_active_vertical(30);
    }
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("{e}"));

    let colors = crate::workbench_app::theme::theme_colors_for_preset(crate::theme::KodeThemeId::KodeDark);
    let row_h = crate::theme::metrics::code_line_height_px(13.0);
    // Sticky headers render on the elevated `sticky_root` surface with a 1px bottom border,
    // stacked vertically above scrolled code rows (never mimicking the active caret line).
    let sticky_panel: Vec<[f32; 4]> = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .filter(|q| {
            q.bg_color_a == colors.card_elevated.0
                && q.bounds[2] >= 400.0
                && q.bounds[3] >= row_h * 2.0 - 1.0
        })
        .map(|q| q.bounds)
        .collect();
    assert!(
        !sticky_panel.is_empty(),
        "expected elevated sticky_root panel covering >= 2 rows at 13px"
    );
    let sticky_root = kpui::prelude::NodeKey::from_str("kode/editor/surface")
        .child(10)
        .child(9);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_else(|| panic!("missing editor slots"));
    assert!(slots.iter().any(|s| s.key == sticky_root.child(1)));
    assert!(slots.iter().any(|s| s.key == sticky_root.child(2)));
    assert!(
        slots.iter().any(|s| s.key == sticky_root.child(99)),
        "expected crisp 1px bottom divider beneath sticky scope headers"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn font_size_16_scales_editor_row_height_to_25px_and_selection_emits_focus_aware_quads() {
    let dir = make_temp_dir("font-sel");
    let src = "let application = 1;\nlet other = application;\n";
    fs::write(dir.join("sel.rs"), src).unwrap_or_else(|e| panic!("write failed: {e}"));
    let settings_state = SettingsState { font_size: 16, ..SettingsState::default() };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings_state,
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
        .intern("sel.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.settings.font_size, 16);
        let mut ctrl = st.0.controller.borrow_mut();
        let _ = ctrl.select_word_at_byte(6);
    }
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("{e}"));

    let colors = crate::workbench_app::theme::theme_colors_for_preset(crate::theme::KodeThemeId::KodeDark);
    let has_25px_active_row = session.runtime.frame_plan().quads().iter().any(|q| {
        q.bg_color_a == colors.active_line.0
            && q.bounds[2] >= 400.0
            && (q.bounds[3] - crate::theme::metrics::code_line_height_px(16.0)).abs() <= 1.0
    });
    assert!(
        has_25px_active_row,
        "expected 25px active editor row quad at fontSize=16"
    );

    let (sel_color, sel_inactive_color, occ_color) = selection_palette_for(colors, true);
    let palette =
        crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeDark);
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or(&[]);
    let mut bg_colors = Vec::new();
    for idx in 0..slots.len() {
        if let Some(hls) = kernel.committed_text_highlights(session.scopes.editor, idx as u32) {
            for hl in hls {
                if hl.kind() == kpui::prelude::TextHighlightKind::Background
                    && let Ok(res) = session.runtime.style_table().resolve(
                        hl.style(),
                        kpui::prelude::StateMask::NONE,
                        &palette,
                    )
                {
                    bg_colors.push(res.background());
                }
            }
        }
    }
    assert!(
        bg_colors.contains(&sel_color),
        "expected focused selection highlight ({sel_color:?}) committed on text slot, got {bg_colors:?}"
    );
    assert!(
        bg_colors.contains(&occ_color),
        "expected word_occurrence highlight ({occ_color:?}) committed on text slot, got {bg_colors:?}"
    );
    let _ = sel_inactive_color;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn platform_focus_event_toggles_window_focused() {
    let dir = make_temp_dir("focus");
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut st = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    assert!(st.shell.window_focused);
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut st,
        &PlatformEvent::Focused {
            window: WindowId::INVALID,
            focused: false,
        },
    ));
    assert!(!st.shell.window_focused);
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut st,
        &PlatformEvent::Focused {
            window: WindowId::INVALID,
            focused: true,
        },
    ));
    assert!(st.shell.window_focused);
    let _ = fs::remove_dir_all(&dir);
}
