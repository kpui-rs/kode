// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 41 regression tests for Keymap catalog shortcut search and Light-mode WCAG AA contrast
//! across Recent Files, File Structure, Stash/Unstash, Problems, Blame Gutter, and Structure.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::kit::{contrast_ratio, mix, with_alpha};
use kpui::platform::PlatformEvent;
use kpui::prelude::{Color, HeadlessHost, NodeKey, Px, Size, StateMask, WindowId};

use super::super::keymap_settings::{extra_preset_bindings, shortcut_query_matches};
use super::schema::SettingsPageId;
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::{UiTheme, palette_for_preset, theme_colors_for_preset};

#[derive(Debug)]
struct EventQueueHost {
    viewport: Size<Px>,
    events: VecDeque<PlatformEvent>,
}

impl kpui::host::RuntimeHost for EventQueueHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }

    fn viewport(&self) -> Size<Px> {
        self.viewport
    }

    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }

    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        Ok(self.events.pop_front())
    }

    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for EventQueueHost {}

fn key_down(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode-w41-light-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn blend_over(fg: Color, alpha: f32, bg: Color) -> Color {
    let [fr, fg_g, fb, _] = fg.to_rgba8_premul();
    let [br, bg_g, bb, _] = bg.to_rgba8_premul();
    let inv = 1.0 - alpha;
    Color::from_rgba8_unpremultiplied(
        (f32::from(fr) * alpha + f32::from(br) * inv).round().min(255.0) as u8,
        (f32::from(fg_g) * alpha + f32::from(bg_g) * inv).round().min(255.0) as u8,
        (f32::from(fb) * alpha + f32::from(bb) * inv).round().min(255.0) as u8,
        255,
    )
}

fn open_light_session(dir: &TempDir) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write settings: {e}"));
    fs::write(dir.0.join("main.rs"), "pub fn greet() {}\npub struct App;\n")
        .unwrap_or_else(|e| panic!("write main.rs: {e}"));
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
        .unwrap_or_else(|e| panic!("set light theme: {e}"));
    session
}

#[test]
fn keymap_search_matches_wave35_to_40_shortcuts_and_titles() {
    let preset = KeymapPreset::IntelliJIdea;
    let chord_cases = [
        ("Ctrl+E", "workbench.recentFiles"),
        ("Ctrl+F12", "editor.gotoSymbol"),
        ("F2", "lsp.nextDiagnostic"),
        ("Shift+F2", "lsp.prevDiagnostic"),
        ("Ctrl+Shift+-", "editor.collapseFold"),
        ("Ctrl+Shift+=", "editor.expandFold"),
        ("Ctrl+Shift+[", "editor.foldAll"),
        ("Ctrl+Shift+]", "editor.unfoldAll"),
        ("Ctrl+/", "editor.lineComment"),
        ("Shift+Alt+F", "editor.formatDocument"),
        ("Ctrl+Alt+Shift+A", "git.toggleBlame"),
        ("Ctrl+Shift+T", "terminal.new"),
        ("Ctrl+Shift+W", "terminal.close"),
        ("Alt+Insert", "file.new"),
        ("F7", "git.nextHunk"),
        ("Shift+F7", "git.prevHunk"),
    ];
    for (query, expected_action) in chord_cases {
        let rows = extra_preset_bindings(preset, &[], query, false);
        assert!(
            rows.iter().any(|r| r.action_id == expected_action),
            "searching {query:?} must return {expected_action}; got {:?}",
            rows.iter().map(|r| (&r.action_id, &r.chord)).collect::<Vec<_>>()
        );
    }

    // Verify modifier-order normalization for mixed shortcut queries.
    assert!(shortcut_query_matches(
        "Format Document",
        "Alt+Shift+F",
        "editor.formatDocument",
        "Shift+Alt+F"
    ));
    assert!(shortcut_query_matches(
        "Toggle Inline Git Blame",
        "Ctrl+Alt+Shift+A",
        "git.toggleBlame",
        "shift+alt+ctrl+a"
    ));

    // Verify action-title search using active-locale labels.
    let all = extra_preset_bindings(preset, &[], "", true);
    for action_id in [
        "workbench.recentFiles",
        "editor.gotoSymbol",
        "editor.formatDocument",
        "terminal.new",
        "terminal.close",
        "git.toggleBlame",
    ] {
        let target = all
            .iter()
            .find(|r| r.action_id == action_id)
            .unwrap_or_else(|| panic!("missing preset row {action_id}"));
        let hits = extra_preset_bindings(preset, &[], &target.label, false);
        assert!(
            hits.iter().any(|r| r.action_id == action_id),
            "searching title {:?} must return {action_id}",
            target.label
        );
    }
}

#[test]
fn all_six_light_themes_meet_wcag_aa_across_wave36_to_40_surfaces() {
    for preset in KodeThemeId::for_polarity(false) {
        let name = preset.variant_name();
        let c = theme_colors_for_preset(preset);

        let chip_active_bg = blend_over(c.accent, 0.14, c.card);
        let blame_bucket0_bg = blend_over(c.accent, 0.14, c.card);
        let blame_uncommitted_bg = blend_over(c.accent, 0.16, c.card);
        let mru_sel_bg = blend_over(c.accent_fill, 0.24, c.popup);
        let checkbox_border = mix(c.text_muted, c.input_border, 0.65);

        let text_pairs = [
            // Recent Files & File Structure overlays
            ("recent_active_white_on_accent_fill", Color::WHITE, c.accent_fill),
            ("recent_inactive_body_on_popup", c.text_body, c.popup),
            ("recent_inactive_dim_on_popup", c.text_dim, c.popup),
            ("recent_mru_body_on_sel", c.text_body, mru_sel_bg),
            ("recent_mru_dim_on_sel", c.text_dim, mru_sel_bg),
            ("recent_mru_muted_on_sel", c.text_muted, mru_sel_bg),
            ("file_structure_accent_on_popup", c.accent, c.popup),
            // Stash / Unstash modals & Structure selected row
            ("stash_selected_accent_on_row", c.accent, c.active_row),
            ("stash_selected_title_on_row", c.text_body, c.active_row),
            ("stash_selected_dim_on_row", c.text_dim, c.active_row),
            ("outline_selected_accent_on_row", c.accent, c.active_row),
            // Problems grouped tree & chips
            ("problems_chip_active_accent", c.accent, chip_active_bg),
            ("problems_chip_active_body", c.text_body, chip_active_bg),
            ("problems_badge_dim_on_card", c.text_dim, c.card),
            ("problems_error_on_card", c.err, c.card),
            ("problems_warn_on_card", c.warn, c.card),
            // Blame gutter (committed age bucket 0 & uncommitted)
            ("blame_committed_dim_on_tint", c.text_dim, blame_bucket0_bg),
            ("blame_uncommitted_accent_on_tint", c.accent, blame_uncommitted_bg),
            // Structure dock unselected symbol kinds on dock/popup surfaces
            ("outline_fn_on_dock", c.syn_fn, c.dock),
            ("outline_type_on_dock", c.syn_type, c.dock),
            ("outline_kw_on_dock", c.syn_keyword, c.dock),
            ("outline_str_on_dock", c.syn_string, c.dock),
            ("outline_num_on_dock", c.syn_num, c.dock),
            ("outline_tag_on_dock", c.syn_tag, c.dock),
            ("structure_fn_on_popup", c.syn_fn, c.popup),
            ("structure_type_on_popup", c.syn_type, c.popup),
            ("structure_kw_on_popup", c.syn_keyword, c.popup),
            ("structure_str_on_popup", c.syn_string, c.popup),
            ("structure_num_on_popup", c.syn_num, c.popup),
            ("structure_tag_on_popup", c.syn_tag, c.popup),
        ];
        for (label, fg, bg) in text_pairs {
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 4.5,
                "{name} {label} contrast {ratio:.2}:1 < 4.5:1"
            );
        }

        // Non-text UI chrome: unchecked checkbox border must meet WCAG 1.4.11 (>= 3.0:1).
        let cb_ratio = contrast_ratio(checkbox_border, c.popup);
        assert!(
            cb_ratio >= 3.0,
            "{name} checkbox border contrast {cb_ratio:.2}:1 < 3.0:1"
        );
        // Sanity check translucent helper preserves non-zero alpha for gutter/chip tints.
        assert!(with_alpha(c.accent, 0.14).alpha() > 0);
    }
}

fn pump_light_key_session(
    tag: &str,
    virtual_key: u32,
    modifiers: u16,
) -> (TempDir, crate::fixture::WorkbenchSession<EventQueueHost>) {
    let dir = TempDir::new(tag);
    fs::write(dir.0.join("main.rs"), "pub fn greet() {}\npub struct App;\n")
        .unwrap_or_else(|e| panic!("write main.rs: {e}"));
    let mut events = VecDeque::new();
    events.push_back(key_down(virtual_key, modifiers));
    events.push_back(PlatformEvent::WindowDestroyed {
        window: WindowId::INVALID,
    });
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        EventQueueHost {
            viewport: Size::new(Px(1280.0), Px(820.0)),
            events,
        },
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{tag} runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
        .unwrap_or_else(|e| panic!("set light theme: {e}"));
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("pump {tag}: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild {tag}: {e}"));
    (dir, session)
}

#[test]
fn light_theme_renders_keymap_recent_files_structure_and_problems_cleanly() {
    let dir = TempDir::new("render");
    let mut session = open_light_session(&dir);
    let palette = palette_for_preset(KodeThemeId::KodeLight);
    let colors = theme_colors_for_preset(KodeThemeId::KodeLight);

    // 1. Settings -> Keymap under Light theme.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64,
        ))
        .unwrap_or_else(|e| panic!("open keymap page: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild keymap: {e}"));
    let settings_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        settings_slots
            .iter()
            .any(|s| s.key == NodeKey::from_str("kode/settings/card")),
        "Settings -> Keymap card must render under Light theme"
    );

    // 2. Recent Files popup under Light theme (also verify checkbox border contrast >= 3.0:1).
    let (_rf_dir, rf_session) = pump_light_key_session("render-rf", 0x45, 2);
    let checkbox_key = NodeKey::from_str("kode/recent_files/card")
        .child(1)
        .child(3)
        .child(1);
    let rf_slots = rf_session
        .runtime
        .kernel()
        .committed_scope_slots(rf_session.scopes.overlay)
        .unwrap_or(&[]);
    let cb_slot = rf_slots
        .iter()
        .find(|s| s.key == checkbox_key)
        .unwrap_or_else(|| panic!("Recent Files checkbox box must render"));
    let cb_style = rf_session
        .runtime
        .style_table()
        .resolve(cb_slot.style, StateMask::NONE, &palette)
        .unwrap_or_else(|e| panic!("resolve checkbox style: {e:?}"));
    let cb_border_ratio = contrast_ratio(cb_style.border_color(), colors.popup);
    assert!(
        cb_border_ratio >= 3.0,
        "rendered Recent Files checkbox border contrast {cb_border_ratio:.2}:1 < 3.0:1"
    );

    // 3. File Structure popup under Light theme via Ctrl+F12.
    let (_fs_dir, fs_session) = pump_light_key_session("render-fs", 0x7B, 2);
    let fs_slots = fs_session
        .runtime
        .kernel()
        .committed_scope_slots(fs_session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        fs_slots
            .iter()
            .any(|s| s.key == NodeKey::from_str("kode/file_structure/card")),
        "File Structure card must render under Light theme"
    );

    // 4. Problems bottom panel under Light theme via Alt+6.
    let (_pr_dir, pr_session) = pump_light_key_session("render-pr", 0x36, 4);
    let bottom_slots = pr_session
        .runtime
        .kernel()
        .committed_scope_slots(pr_session.scopes.bottom)
        .unwrap_or(&[]);
    assert!(
        bottom_slots
            .iter()
            .any(|s| s.key == NodeKey::from_str("kode/bottom/problems")),
        "Problems panel must render under Light theme"
    );
}
