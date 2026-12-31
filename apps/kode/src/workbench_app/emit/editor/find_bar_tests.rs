// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and emission regression tests for the docked editor Find & Replace bar.

use super::*;
use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
use kpui::prelude::{Px, ScaleFactor, Size, WindowId};

#[test]
fn find_error_row_uses_separate_key_and_truncates_safely() {
    let base = NodeKey::from_str("kode/editor/find-card");
    assert_ne!(find_error_row_key(base), base);
    assert_ne!(find_error_row_key(base), base.child(4));
    assert_ne!(find_replace_row_key(base), base);
    assert_ne!(find_replace_row_key(base), find_error_row_key(base));

    let long_err = "Invalid regex or document exceeds limit: search pattern is malformed with trailing bracket";
    let clipped = truncate_find_error(long_err, 64);
    assert!(clipped.ends_with('…'));
    assert_eq!(clipped.chars().count(), 64);

    let cjk_err = "正则表达式无效：请检查方括号与转义字符是否完整闭合再重试";
    let clipped_cjk = truncate_find_error(cjk_err, 10);
    assert!(clipped_cjk.ends_with('…'));
    assert_eq!(clipped_cjk.chars().count(), 10);
}

#[test]
fn no_results_status_detection_distinguishes_zero_match_from_normal_counter() {
    let zero = crate::workbench_app::input::find_no_results_label();
    assert!(is_no_results_status("missing", Some(&zero)));
    assert!(is_no_results_status("missing", Some("0/0")));
    assert!(is_no_results_status("missing", Some("0 / 0")));
    assert!(!is_no_results_status("", Some(&zero)));
    assert!(!is_no_results_status("alpha", Some("3/17")));
    assert!(!is_no_results_status("alpha", None));
}

#[test]
fn format_find_bar_status_adds_crisp_spacing_around_match_counters() {
    assert_eq!(format_find_bar_status("1/2"), "1 / 2");
    assert_eq!(format_find_bar_status("12/34+"), "12 / 34+");
    assert_eq!(format_find_bar_status(" 3 / 9 "), "3 / 9");
    assert_eq!(format_find_bar_status("No results"), "No results");
    assert_eq!(
        format_find_bar_status("Replaced 4 occurrences"),
        "Replaced 4 occurrences"
    );
}

#[test]
fn find_bar_tokens_meet_wcag_aa_in_dark_and_light_themes() {
    use crate::workbench_app::theme::{DARK, LIGHT};
    use kpui::types::Color;
    let lum = |c: Color| {
        let [r, g, b, _] = c.to_rgba8_premul();
        let chan = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
    };
    let blend = |fg: Color, bg: Color| {
        let [fr, fg_, fb, fa] = fg.to_rgba8_premul();
        let [br, bg_, bb, _] = bg.to_rgba8_premul();
        let inv = 1.0 - f64::from(fa) / 255.0;
        let mix = |f: u8, b: u8| {
            (f64::from(f) + f64::from(b) * inv)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color::from_rgba8_premul(mix(fr, br), mix(fg_, bg_), mix(fb, bb), 255)
    };
    let ratio = |a: Color, b: Color| {
        let (l1, l2) = (lum(a), lum(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    };
    for (name, c) in [("dark", DARK), ("light", LIGHT)] {
        let chip_bg = blend(c.accent_soft, c.dock);
        let err_r = ratio(c.err, c.dock);
        let chip_active_r = ratio(c.text_body, chip_bg);
        let chip_r = ratio(c.text_muted, c.dock);
        let counter_r = ratio(c.text_muted, c.dock);
        let input_r = ratio(c.text_body, c.input_bg);
        assert!(err_r >= 4.5, "{name} error_row contrast {err_r:.2}");
        assert!(
            chip_active_r >= 4.5,
            "{name} chip_active contrast {chip_active_r:.2}"
        );
        assert!(chip_r >= 4.5, "{name} chip contrast {chip_r:.2}");
        assert!(counter_r >= 4.5, "{name} counter contrast {counter_r:.2}");
        assert!(input_r >= 4.5, "{name} input contrast {input_r:.2}");
    }
}

#[derive(Debug)]
struct CounterTestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl kpui::host::RuntimeHost for CounterTestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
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

impl crate::fixture::host::HitTestHostExt for CounterTestHost {}

fn assert_live_find_counter_slot(
    session: &crate::fixture::WorkbenchSession<CounterTestHost>,
    expected: &str,
) {
    use crate::workbench_app::emit::editor::find_card::FIND_CARD_KEY;
    use kpui::prelude::LocalNodeKey;
    let editor_scope = session.scopes.editor;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(editor_scope)
        .unwrap_or_else(|| panic!("missing editor slots"));
    let counter_slot = slots
        .iter()
        .find(|s| s.key == FIND_CARD_KEY.child(4))
        .unwrap_or_else(|| panic!("expected live match counter node in Row 1"));
    let counter_text = session
        .runtime
        .kernel()
        .committed_text(editor_scope, counter_slot)
        .unwrap_or_default();
    assert_eq!(counter_text, expected);
    let slot_ov = session
        .runtime
        .kernel()
        .committed_layout_override(editor_scope, LocalNodeKey::semantic(FIND_CARD_KEY.child(40)));
    assert!(
        slot_ov.is_some_and(|ov| ov.flags().contains(LayoutOverrideFlags::FIXED_W)),
        "counter slot wrapper must reserve a fixed width to prevent horizontal jitter"
    );
}

#[test]
fn find_replace_bar_emits_live_counter_with_stable_slot_width_for_regex_matches() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use kpui::platform::PlatformEvent;

    let dir = std::env::temp_dir().join(format!("kode-w50-find-counter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join("calc.rs"),
        "fn calc_tax() -> i32 { 1 }\nfn calc_fee() -> i32 { 2 }\n",
    );
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("find-counter", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = CounterTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("calc.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SetTheme(
            crate::workbench_app::theme::UiTheme::Light,
        ))
        .unwrap_or_else(|e| panic!("theme failed: {e}"));

    // Enable Regex, open in-editor Replace bar (Ctrl+H = MOD_CONTROL 0x0002), Tab to Find, type query.
    session
        .dispatch_message(WorkbenchMsg::FindToggleRegex)
        .unwrap_or_else(|e| panic!("toggle regex failed: {e}"));
    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x48,
        pressed: true,
        modifiers: 0x0002,
    });
    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x09,
        pressed: true,
        modifiers: 0,
    });
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: r"fn calc_\w+".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::WindowDestroyed { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("event pump failed: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    assert_live_find_counter_slot(&session, "1 / 2");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
