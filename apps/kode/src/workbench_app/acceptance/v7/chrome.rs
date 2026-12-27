// @author kongweiguang

//! V7 chrome, theme, Explorer icon, and syntax-span acceptance through committed slots.

use kpui::prelude::{IconId, StateMask};

use super::TempWorkspace;
use super::support::{activate_key, icon_sources, icons, key, new_session, slots, subtree, texts};
use crate::icons::KodeIcon;
use crate::workbench_app::theme::{DARK, LIGHT, UiTheme};

#[test]
fn forbidden_chrome_actions_are_absent_from_real_subtrees() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let topbar = subtree(&session, key("kode/topbar"));
    let topbar_icons = icons(&session, &topbar);
    let topbar_sources = icon_sources(&session, &topbar);
    assert!(!topbar_icons.contains(&IconId::Palette));
    for forbidden in [
        KodeIcon::GitPull,
        KodeIcon::GitPush,
        KodeIcon::DiffSideBySide,
        KodeIcon::DiffTopBottom,
        KodeIcon::DiffUnified,
    ] {
        assert!(
            !topbar_sources.contains(&forbidden.source()),
            "forbidden {forbidden:?}"
        );
    }
    let topbar_text = texts(&session, &topbar);
    assert!(!topbar_text.iter().any(|text| text.contains("Quick Open")));
    assert!(
        !topbar_text
            .iter()
            .any(|text| text == "Dark" || text == "Light")
    );

    let statusbar = subtree(&session, key("kode/statusbar"));
    let status_text = texts(&session, &statusbar);
    assert!(!status_text.iter().any(|text| text.starts_with("Changes ")));
    let branch = session.controller.borrow_mut().view().branch;
    assert!(!status_text.iter().any(|text| text == &branch));

    let tabbar = subtree(&session, key("kode/editor/tabbar"));
    let tab_sources = icon_sources(&session, &tabbar);
    assert!(!tab_sources.contains(&KodeIcon::DiffTopBottom.source()));
    assert!(!tab_sources.contains(&KodeIcon::DiffUnified.source()));
    assert!(!texts(&session, &tabbar).iter().any(|text| text == "Diff"));
}

#[test]
fn project_toolbar_emits_all_five_exact_icons() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let dock = subtree(&session, key("kode/dock/left"));
    let icons = icons(&session, &dock);
    for expected in [
        IconId::NewFile,
        IconId::NewFolder,
        IconId::Refresh,
        IconId::CollapseAll,
        IconId::Locate,
        IconId::MoreVertical,
    ] {
        assert!(icons.contains(&expected), "missing {expected:?}");
    }
}

/// Uses a dedicated file so theme Apply can be verified without touching user settings.
fn theme_session(workspace: &TempWorkspace) -> (super::support::Session, std::path::PathBuf) {
    let path = workspace.root().join("theme-settings.jsonc");
    let settings =
        crate::workbench_app::shell_state::SettingsState::default().with_file_path(path.clone());
    let session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
            kpui::prelude::Px(1440.0),
            kpui::prelude::Px(900.0),
        )),
        workspace.root(),
        kpui::prelude::WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    (session, path)
}

#[test]
fn dark_and_light_buttons_swap_styles_and_runtime_palette() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let (mut session, path) = theme_session(&workspace);
    let dark_style = slots(&session)
        .iter()
        .find(|slot| slot.key == key("kode/root"))
        .map(|slot| slot.style)
        .unwrap_or_else(|| panic!("dark root style missing"));
    let dark = session
        .runtime
        .style_table()
        .resolve(dark_style, StateMask::NONE, &UiTheme::Dark.palette())
        .unwrap_or_else(|error| panic!("dark style resolution failed: {error}"));
    assert_eq!(dark.background(), DARK.frame);

    assert!(
        activate_key(&mut session, key("kode/topbar/settings"))
            .unwrap_or_else(|error| panic!("settings click failed: {error}"))
    );
    let grid = key("kode/settings/card")
        .child(2)
        .child(2)
        .child(3)
        .child(11);
    let light_button = grid.child(2).child(1);
    assert!(
        activate_key(&mut session, light_button)
            .unwrap_or_else(|error| panic!("Light click failed: {error}"))
    );
    let light_style = slots(&session)
        .iter()
        .find(|slot| slot.key == key("kode/root"))
        .map(|slot| slot.style)
        .unwrap_or_else(|| panic!("light root style missing"));
    assert_ne!(dark_style, light_style);
    let light = session
        .runtime
        .style_table()
        .resolve(light_style, StateMask::NONE, &UiTheme::Light.palette())
        .unwrap_or_else(|error| panic!("light style resolution failed: {error}"));
    assert_eq!(light.background(), LIGHT.frame);
    assert_eq!(session.runtime.frame_plan().clear_color(), LIGHT.frame);
    let footer = key("kode/settings/card").child(3);
    assert!(
        activate_key(&mut session, footer.child(5))
            .unwrap_or_else(|error| panic!("Apply: {error}"))
    );
    assert!(
        std::fs::read_to_string(&path)
            .is_ok_and(|text| text.contains("\"workbench.theme\": \"light\""))
    );
    assert!(
        activate_key(&mut session, grid.child(1).child(1))
            .unwrap_or_else(|error| panic!("dark preview: {error}"))
    );
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0
            .shell
            .theme,
        UiTheme::Dark
    );
    assert!(
        activate_key(&mut session, footer.child(4))
            .unwrap_or_else(|error| panic!("Cancel: {error}"))
    );
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0
            .shell
            .theme,
        UiTheme::Light
    );
    assert_eq!(session.runtime.frame_plan().clear_color(), LIGHT.frame);
}

#[test]
fn syntax_spans_are_real_and_unknown_files_are_plain_text() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    std::fs::write(
        workspace.root().join("notes.xyz"),
        "fn plain() { let n = 42; }\n",
    )
    .unwrap_or_else(|error| panic!("plain fixture write failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let rust_spans: Vec<usize> = slots(&session)
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_text_spans(session.scope, slot)
                .map(<[kpui::prelude::TextPaintSpan]>::len)
        })
        .collect();
    assert!(rust_spans.iter().any(|count| *count > 1));

    session
        .controller
        .borrow_mut()
        .open_file("notes.xyz")
        .unwrap_or_else(|error| panic!("plain file open failed: {error}"));
    session
        .sync_palette()
        .unwrap_or_else(|error| panic!("plain frame rebuild failed: {error}"));
    let language = session.controller.borrow_mut().view().language;
    assert_eq!(language, "Plain Text");
    let plain_spans: Vec<usize> = slots(&session)
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_text_spans(session.scope, slot)
                .map(<[kpui::prelude::TextPaintSpan]>::len)
        })
        .collect();
    assert!(!plain_spans.is_empty());
    assert!(plain_spans.iter().all(|count| *count <= 1));
    assert!(
        texts(&session, &slots(&session))
            .iter()
            .any(|text| text == "Plain Text")
    );
}
