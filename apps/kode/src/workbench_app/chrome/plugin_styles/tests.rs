// @author kongweiguang
#![deny(unsafe_code)]

//! Geometry and active-tab rendering parity tests between built-in themes and plugin themes.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_core::plugins::PluginConfigState;
use kpui::prelude::{HeadlessHost, NodeKey, Px, ScaleFactor, Size, WindowId};
use kpui::types::{Color, DevicePx, Rect};

use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::emit::editor::tabs::TAB_UNDERLINE_CHILD;
use crate::workbench_app::emit::overlays::settings::dropdown::SettingsDropdownId;
use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::services::plugin_service::PluginService;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn make_emerald_workspace(
    tag: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("kode-w35-theme-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let plugins = root.join("user-plugins");
    let themes = plugins.join("emerald-pack").join("themes");
    fs::create_dir_all(&themes).unwrap_or_else(|e| panic!("mkdir themes: {e}"));
    fs::write(
        themes.join("nocturne.jsonc"),
        r##"{
  "name": "Emerald Nocturne",
  "base": "kode-dark",
  "dark": true,
  "colors": {
    "background": "#0B1614",
    "surface": "#10201C",
    "panel_background": "#122621",
    "sidebar_background": "#0E1D19",
    "editor_background": "#0A1412",
    "titlebar_background": "#081210",
    "statusbar_background": "#091815",
    "border": "#1E3A33",
    "foreground": "#E6F4F1",
    "foreground_muted": "#8AB0A7",
    "accent": "#10B981",
    "accent_hover": "#34D399"
  }
}
"##,
    )
    .unwrap_or_else(|e| panic!("write theme: {e}"));
    fs::write(
        plugins.join("emerald-pack").join("plugin.toml"),
        r#"schema_version = 1
id = "emerald-pack"
name = "Emerald Pack"
version = "1.0.0"
capabilities = ["themes.register"]

[[themes]]
id = "nocturne"
label = "Emerald Nocturne"
path = "themes/nocturne.jsonc"
"#,
    )
    .unwrap_or_else(|e| panic!("write manifest: {e}"));
    fs::write(
        root.join("demo.rs"),
        "pub fn emerald_theme() -> &'static str { \"live\" }\n",
    )
    .unwrap_or_else(|e| panic!("write demo.rs: {e}"));
    let settings_path = root.join("settings.jsonc");
    fs::write(&settings_path, "{\n  \"plugins.autoActivate\": true\n}\n")
        .unwrap_or_else(|e| panic!("write settings: {e}"));
    (root, plugins, settings_path)
}

fn srgb_luminance(argb: u32) -> f32 {
    let [r, g, b, _] = Color(argb).to_rgba8_premul();
    let lin = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (la, lb) = (srgb_luminance(a), srgb_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

struct ActiveTabGeometry {
    tab_rect: Rect<DevicePx>,
    label_rect: Rect<DevicePx>,
    label_text: String,
    close_rect: Rect<DevicePx>,
    underline_rect: Rect<DevicePx>,
    tab_layout: kpui::prelude::LayoutStyle,
    underline_layout: kpui::prelude::LayoutStyle,
    tab_bg: u32,
    label_fg: u32,
}

fn rect_of(
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    kernel: &kpui::kernel::Kernel,
    scope: kpui::types::ScopeId,
    slots: &[kpui::prelude::Slot],
    key: NodeKey,
    what: &str,
) -> Rect<DevicePx> {
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing slot for {what}"));
    let node_id = kernel
        .committed_scope_node_id(scope, idx)
        .unwrap_or_else(|| panic!("missing node id for {what}"));
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing snapped bounds for {what}"))
}

#[allow(clippy::too_many_lines, reason = "Flat snapshot and style-table capture for active tab parity assertions")]
fn capture_active_tab(session: &WorkbenchSession<HeadlessHost>) -> ActiveTabGeometry {
    let view_raw = session
        .controller
        .borrow()
        .active_view_id()
        .unwrap_or_else(|| panic!("expected active demo.rs tab"))
        .raw();
    let rail = NodeKey::from_str("kode/editor/tabbar").child(1);
    let tab = rail.child(view_raw);
    let label = tab.child(4);
    let close = tab.child(5);
    let underline = tab.child(TAB_UNDERLINE_CHILD);
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let scopes = session.scopes.all();
    let palette = {
        let c = state.0.controller.borrow();
        crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
    };
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = kpui::runtime::FramePipeline::default();
    let snapshot = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot: {e}"));
    let kernel = session.runtime.kernel();
    let scope = session.scopes.editor;
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let tab_rect = rect_of(&snapshot, kernel, scope, slots, tab, "active tab");
    let label_rect = rect_of(&snapshot, kernel, scope, slots, label, "active tab label");
    let close_rect = rect_of(&snapshot, kernel, scope, slots, close, "active tab close");
    let underline_rect = rect_of(
        &snapshot,
        kernel,
        scope,
        slots,
        underline,
        "active tab underline",
    );
    let table = session.runtime.style_table();
    let tab_slot = slots
        .iter()
        .find(|s| s.key == tab)
        .unwrap_or_else(|| panic!("missing active tab slot"));
    let underline_slot = slots
        .iter()
        .find(|s| s.key == underline)
        .unwrap_or_else(|| panic!("missing active tab underline slot"));
    let tab_layout = *table
        .get(tab_slot.style)
        .unwrap_or_else(|e| panic!("tab style: {e}"))
        .layout();
    let underline_layout = *table
        .get(underline_slot.style)
        .unwrap_or_else(|e| panic!("underline style: {e}"))
        .layout();
    let label_slot = slots
        .iter()
        .find(|s| s.key == label)
        .unwrap_or_else(|| panic!("missing active tab label slot"));
    let label_text = kernel
        .committed_text(scope, label_slot)
        .unwrap_or_else(|| panic!("missing active tab label text"))
        .to_owned();
    let quads = session.runtime.frame_plan().quads();
    let tab_bg = quads
        .iter()
        .find(|q| {
            (q.bounds[0] - tab_rect.origin.x.0 as f32).abs() <= 1.0
                && (q.bounds[1] - tab_rect.origin.y.0 as f32).abs() <= 1.0
                && (q.bounds[2] - tab_rect.size.width.0 as f32).abs() <= 1.0
                && (q.bounds[3] - tab_rect.size.height.0 as f32).abs() <= 1.0
        })
        .map_or(0, |q| q.bg_color_a);
    let label_fg = session
        .runtime
        .frame_plan()
        .glyph_instances()
        .iter()
        .find(|g| {
            g.color != 0
                && g.pos[0] >= label_rect.origin.x.0 as f32 - 2.0
                && g.pos[0] <= (label_rect.origin.x.0 + label_rect.size.width.0) as f32 + 2.0
                && g.pos[1] >= tab_rect.origin.y.0 as f32 - 2.0
                && g.pos[1] <= (tab_rect.origin.y.0 + tab_rect.size.height.0) as f32 + 2.0
        })
        .map_or(0, |g| g.color);
    ActiveTabGeometry {
        tab_rect,
        label_rect,
        label_text,
        close_rect,
        underline_rect,
        tab_layout,
        underline_layout,
        tab_bg,
        label_fg,
    }
}

fn assert_tab_geometry_parity(dark: &ActiveTabGeometry, plugin: &ActiveTabGeometry) {
    assert_eq!(
        dark.tab_layout, plugin.tab_layout,
        "active tab layout drifted"
    );
    assert_eq!(
        dark.underline_layout, plugin.underline_layout,
        "active tab underline layout drifted"
    );
    assert_eq!(plugin.label_text, "demo.rs");
    assert!(
        plugin.label_rect.size.width.0 > 20,
        "demo.rs tab title collapsed under plugin theme: {:?}",
        plugin.label_rect
    );
    if plugin.label_fg != 0 && plugin.tab_bg != 0 {
        let ratio = contrast_ratio(plugin.label_fg, plugin.tab_bg);
        assert!(
            ratio >= 4.5,
            "demo.rs tab title contrast too low under plugin theme: {ratio:.2} (fg={:#010x}, bg={:#010x})",
            plugin.label_fg,
            plugin.tab_bg
        );
    }
    assert!(
        (plugin.tab_rect.origin.x.0 - dark.tab_rect.origin.x.0).abs() <= 1
            && (plugin.tab_rect.origin.y.0 - dark.tab_rect.origin.y.0).abs() <= 1
            && (plugin.tab_rect.size.width.0 - dark.tab_rect.size.width.0).abs() <= 1
            && (plugin.tab_rect.size.height.0 - dark.tab_rect.size.height.0).abs() <= 1,
        "active tab rect mismatch: dark={:?}, plugin={:?}",
        dark.tab_rect,
        plugin.tab_rect
    );
    let dark_close_offset = dark.close_rect.origin.x.0 - dark.tab_rect.origin.x.0;
    let plugin_close_offset = plugin.close_rect.origin.x.0 - plugin.tab_rect.origin.x.0;
    assert!(
        (plugin_close_offset - dark_close_offset).abs() <= 1,
        "close button offset mismatch: dark={dark_close_offset}, plugin={plugin_close_offset}"
    );
    assert!(
        (plugin.underline_rect.size.height.0 - 3).abs() <= 1,
        "active tab underline height must be 3px, got {}",
        plugin.underline_rect.size.height.0
    );
    assert!(
        (plugin.underline_rect.origin.x.0 - dark.underline_rect.origin.x.0).abs() <= 1
            && (plugin.underline_rect.origin.y.0 - dark.underline_rect.origin.y.0).abs() <= 1
            && (plugin.underline_rect.size.width.0 - dark.underline_rect.size.width.0).abs() <= 1
            && (plugin.underline_rect.size.height.0 - dark.underline_rect.size.height.0).abs() <= 1,
        "active tab underline rect mismatch: dark={:?}, plugin={:?}",
        dark.underline_rect,
        plugin.underline_rect
    );
    let tab_bottom = plugin.tab_rect.origin.y.0 + plugin.tab_rect.size.height.0;
    let underline_bottom = plugin.underline_rect.origin.y.0 + plugin.underline_rect.size.height.0;
    assert!(
        (underline_bottom - tab_bottom).abs() <= 1,
        "active tab underline must sit on the bottom edge: tab_bottom={tab_bottom}, underline_bottom={underline_bottom}"
    );
}

#[test]
fn custom_plugin_theme_active_tab_matches_builtin_dark_geometry_and_shows_label() {
    let (root, plugins, settings_path) = make_emerald_workspace("tab-parity");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::default(),
        SettingsState::load_from_startup_path(&settings_path),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.plugin_service = PluginService::with_dirs(
            Some(plugins),
            None,
            &PluginConfigState::default(),
            false,
        );
        c.open_file("demo.rs")
            .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    }
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("builtin frame: {e}"));
    let dark = capture_active_tab(&session);

    // Select Emerald Nocturne live via Settings -> Appearance dropdown.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::AppearanceGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("select appearance: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::TOGGLE_DROPDOWN | SettingsDropdownId::Theme as u64,
        ))
        .unwrap_or_else(|e| panic!("open theme dropdown: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(plugin_actions::PLUGIN_THEME_BASE))
        .unwrap_or_else(|e| panic!("apply plugin theme: {e}"));
    session
        .sync_palette()
        .unwrap_or_else(|e| panic!("sync palette: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("plugin frame: {e}"));

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            st.0.shell.settings.v5.selected_theme_id,
            "plugin:emerald-pack:nocturne"
        );
    }
    let plugin = capture_active_tab(&session);
    assert_tab_geometry_parity(&dark, &plugin);
    drop(session);
    let _ = fs::remove_dir_all(&root);
}
