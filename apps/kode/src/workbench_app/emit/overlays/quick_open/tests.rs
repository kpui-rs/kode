// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and committed-frame centering tests for the Quick Open modal emitter.

use super::*;

#[test]
fn unicode_truncation_never_splits_multibyte_chars() {
    let cjk = "crates/核心模块/文件索引/超级长的目录名称.rs";
    let end = truncate_end(cjk, 12);
    assert!(end.ends_with('…'));
    assert!(end.chars().count() <= 12);

    let mid = truncate_middle(cjk, 14);
    assert!(mid.contains('…'));
    assert!(mid.chars().count() <= 14);
}

#[test]
fn truncated_highlights_stay_within_valid_utf8_boundaries() {
    let title = "保存当前文件到磁盘非常长标题";
    let positions = vec![0_usize, 6, 30];
    let (display, highlights) =
        build_truncated_highlights(title, &positions, 8, StyleId(42), TextHighlightKind::Background);
    for hl in &highlights {
        let start = hl.start_byte() as usize;
        let end = hl.end_byte() as usize;
        assert!(start < end);
        assert!(end <= display.len());
        assert!(display.is_char_boundary(start));
        assert!(display.is_char_boundary(end));
        assert_eq!(hl.kind(), TextHighlightKind::Background);
    }
    assert_eq!(highlights.len(), 2);
}

#[test]
fn quick_open_width_clamps_for_narrow_and_wide_viewports() {
    assert_eq!(quick_open_width_for(1280.0), 620.0);
    assert_eq!(quick_open_width_for(500.0), 468.0);
    assert_eq!(quick_open_width_for(300.0), 320.0);
    assert_eq!(quick_open_width_for(f32::NAN), 620.0);
}

#[test]
fn quick_open_dialog_style_allows_620px_and_centers_dead_on() {
    let dir = std::env::temp_dir().join(format!("kode-qo-center-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let viewport_w = 1280.0_f32;
    let host = kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
        kpui::prelude::Px(viewport_w),
        kpui::prelude::Px(820.0),
    ));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        kpui::prelude::WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenQuickOpen(
            0,
        ))
        .unwrap_or_else(|e| panic!("open quick open: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let card_key = key("kode/quick_open/card");
    let card_slot = slots
        .iter()
        .find(|slot| slot.key == card_key)
        .unwrap_or_else(|| panic!("missing quick open card slot"));
    let style = session
        .runtime
        .style_table()
        .get(card_slot.style)
        .unwrap_or_else(|e| panic!("missing style: {e}"));
    let max_w = match style.layout().width() {
        kpui::prelude::Sizing::Grow { max: Some(max), .. }
        | kpui::prelude::Sizing::MinMax { max, .. } => max.0,
        other => panic!("expected bounded max width for quick_open_dialog, got {other:?}"),
    };
    assert!(
        max_w >= QUICK_OPEN_WIDTH_PX,
        "quick_open_dialog max width {max_w} must be >= {QUICK_OPEN_WIDTH_PX}"
    );
    let over = session
        .runtime
        .kernel()
        .committed_layout_override(
            session.scopes.overlay,
            kpui::types::LocalNodeKey::semantic(card_key),
        )
        .unwrap_or_else(|| panic!("missing quick open layout override"));
    let width = over.width_px();
    assert!((width - QUICK_OPEN_WIDTH_PX).abs() < 0.01);
    let screen_left = SCRIM_PAD_PX + over.offset_x_px();
    assert!(
        (screen_left + width * 0.5 - viewport_w * 0.5).abs() < 0.01,
        "card center {} != viewport center {}",
        screen_left + width * 0.5,
        viewport_w * 0.5
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_ctrl_shift_p_case(state: &mut crate::workbench_app::messages::WorkbenchState, case: u8) {
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};
    use kpui::platform::PlatformEvent;

    const MOD_SHIFT: u16 = 1;
    const MOD_CONTROL: u16 = 2;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_P: u32 = 0x50;
    let key_down = |vk: u32, mods: u16| PlatformEvent::KeyInput {
        window: kpui::prelude::WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: mods,
    };
    state.shell.w6.quick_open.close();
    state.shell.w6.explorer_tree_focused = false;
    state.shell.w6.explorer_filter_focused = false;
    match case {
        0 => {
            state.shell.left.open = false;
            state.shell.bottom.open = false;
            state.shell.active_input = ActiveInput::Editor;
        }
        1 => {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let _ = c.open_file("main.rs");
            }
            state.shell.left.open = false;
            state.shell.active_input = ActiveInput::Editor;
        }
        2 => {
            state.shell.activate_panel(PanelId::Project);
            state.shell.w6.explorer_tree_focused = true;
            state.shell.active_input = ActiveInput::Editor;
        }
        3 => {
            state.shell.activate_panel(PanelId::Commit);
            state.shell.active_input = ActiveInput::Commit;
        }
        _ => {
            state.shell.activate_panel(PanelId::Terminal);
            state.shell.active_input = ActiveInput::Terminal;
        }
    }
    assert!(handle_platform_event(state, &key_down(VK_P, MOD_CONTROL | MOD_SHIFT)), "case {case}");
    assert!(state.shell.w6.quick_open.open, "case {case}: Command Palette must open");
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Commands, "case {case}");
    let _ = handle_platform_event(state, &PlatformEvent::TextInput { window: kpui::prelude::WindowId::INVALID, text: "P".to_owned(), from_ime: false });
    assert_eq!(QuickOpenMode::strip_prefix(&state.shell.w6.quick_open.query), "", "case {case}: leaked P");
    assert!(handle_platform_event(state, &PlatformEvent::TextInput { window: kpui::prelude::WindowId::INVALID, text: "theme".to_owned(), from_ime: false }));
    assert_eq!(QuickOpenMode::strip_prefix(&state.shell.w6.quick_open.query), "theme");
    assert!(handle_platform_event(state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.quick_open.open, "case {case}: Escape must close Command Palette");
}

fn assert_palette_textbox_a11y(dir: &std::path::Path) {
    use kpui::prelude::SemanticRole;
    let host = kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
        kpui::prelude::Px(1280.0),
        kpui::prelude::Px(820.0),
    ));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        dir,
        kpui::prelude::WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let cmd_idx = QuickOpenMode::ALL
        .iter()
        .position(|&m| m == QuickOpenMode::Commands)
        .unwrap_or(0) as u64;
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenQuickOpen(cmd_idx))
        .unwrap_or_else(|e| panic!("open quick open: {e}"));
    let _ = session.runtime.rebuild_frame();
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let input_key = key("kode/quick_open/card").child(2);
    let (slot_idx, _) = slots
        .iter()
        .enumerate()
        .find(|(_, slot)| slot.key == input_key)
        .unwrap_or_else(|| panic!("missing command palette input slot"));
    let meta = session
        .runtime
        .kernel()
        .committed_a11y_meta(session.scopes.overlay, slot_idx as u32);
    assert_eq!(meta.map(|(role, _, _, _)| role), Some(SemanticRole::TextBox));
}

#[test]
fn ctrl_shift_p_opens_command_palette_across_focus_states_and_exposes_textbox() {
    let dir = std::env::temp_dir().join(format!("kode-w11-cmd-palette-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("wb init failed: {e}")),
    ));
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        controller,
        kpui::prelude::WindowId::INVALID,
    );
    for case in 0_u8..5 {
        assert_ctrl_shift_p_case(&mut state, case);
    }
    assert_palette_textbox_a11y(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quick_open_selected_row_uses_solid_accent_fill_and_flush_search_input() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-w28-qo-sel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let host = kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let cmd_idx = QuickOpenMode::ALL
        .iter()
        .position(|&m| m == QuickOpenMode::Commands)
        .unwrap_or(0) as u64;
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenQuickOpen(cmd_idx))
        .unwrap_or_else(|e| panic!("open quick open: {e}"));
    let _ = session.runtime.rebuild_frame();
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let card_key = key("kode/quick_open/card");
    let expected_inner_w = QUICK_OPEN_WIDTH_PX - DIALOG_INNER_PAD_TOTAL_PX;
    let input_ov = session
        .runtime
        .kernel()
        .committed_layout_override(overlay, kpui::types::LocalNodeKey::semantic(card_key.child(2)))
        .unwrap_or_else(|| panic!("missing quick open input layout override"));
    assert!((input_ov.width_px() - expected_inner_w).abs() < 0.01);
    assert!((input_ov.height_px() - QUICK_OPEN_INPUT_HEIGHT_PX).abs() < 0.01);

    let active_row_key = card_key.child(3).child(10);
    let active_slot = slots
        .iter()
        .find(|slot| slot.key == active_row_key)
        .unwrap_or_else(|| panic!("missing selected command palette row"));
    let active_style = session
        .runtime
        .style_table()
        .get(active_slot.style)
        .unwrap_or_else(|e| panic!("missing row style: {e}"));
    let dark = crate::workbench_app::theme::UiTheme::Dark.colors();
    let palette = crate::workbench_app::theme::UiTheme::Dark.palette();
    let bg = active_style
        .paint()
        .background()
        .resolve(&palette)
        .unwrap_or_else(|e| panic!("bg resolve failed: {e}"));
    let fg = active_style
        .paint()
        .foreground()
        .resolve(&palette)
        .unwrap_or_else(|e| panic!("fg resolve failed: {e}"));
    assert_eq!(bg, dark.accent_fill, "selected row must use solid accent_fill");
    assert_eq!(fg, kpui::types::Color::WHITE, "selected row ink must be white");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quick_open_accent_selection_clears_wcag_aa_in_dark_and_light() {
    let luminance = |color: kpui::types::Color| {
        let [r, g, b, _] = color.to_rgba8_premul();
        let lin = |ch: u8| {
            let v = f32::from(ch) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    };
    for preset in crate::theme::KodeThemeId::ALL {
        let bg = crate::workbench_app::theme::theme_colors_for_preset(preset).accent_fill;
        let l1 = luminance(kpui::types::Color::WHITE);
        let l2 = luminance(bg);
        let ratio = (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05);
        assert!(
            ratio >= 4.5,
            "{preset:?} accent_fill vs white text/underline contrast {ratio:.2}:1 < 4.5"
        );
    }
}

#[derive(Debug)]
struct PaletteHlTestHost {
    window_id: kpui::prelude::WindowId,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    platform: kpui::platform::MockPlatformHost,
}

impl kpui::host::RuntimeHost for PaletteHlTestHost {
    fn window_id(&self) -> Option<kpui::prelude::WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for PaletteHlTestHost {}

#[test]
fn quick_open_active_row_uses_white_underline_instead_of_muddy_pill() {
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
    use kpui::prelude::{Px, Size};

    let dir = std::env::temp_dir().join(format!("kode-w33-qo-hl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
    let settings = kode_core::WorkbenchSettings::new();
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("qo-hl", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = PaletteHlTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = crate::fixture::create_workbench_runtime(&settings, host, &dir, window)
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::SetTheme(
            crate::workbench_app::theme::UiTheme::Light,
        ))
        .unwrap_or_else(|e| panic!("set light theme failed: {e}"));
    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x50,
        pressed: true,
        modifiers: 0x0003,
    });
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: "Toggle".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("run failed: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let active_title_key = key("kode/quick_open/card").child(3).child(10).child(2);
    let (slot_idx, _) = slots
        .iter()
        .enumerate()
        .find(|(_, slot)| slot.key == active_title_key)
        .unwrap_or_else(|| panic!("missing selected command palette title"));
    let highlights = session
        .runtime
        .kernel()
        .committed_text_highlights(overlay, slot_idx as u32)
        .unwrap_or_default();
    let palette = crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeLight);
    assert!(!highlights.is_empty(), "expected matched prefix highlights on active row");
    for hl in highlights {
        assert_eq!(hl.kind(), TextHighlightKind::Underline);
        let style = session
            .runtime
            .style_table()
            .get(hl.style())
            .unwrap_or_else(|e| panic!("missing highlight style: {e}"));
        assert_eq!(
            style.paint().foreground().resolve(&palette).unwrap(),
            kpui::types::Color::WHITE
        );
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
