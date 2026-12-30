// @author kongweiguang
#![deny(unsafe_code)]

//! Minimalist Welcome acceptance tests: clean two-column design, no Settings form reuse,
//! no brand-banner/footer clutter, responsive breakpoint, and keyboard/accessibility bindings.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};
use kpui::style::Sizing;

use crate::fixture::WorkbenchSession;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;

use super::welcome_styles::{
    MAX_RECENT_SHOWN, NARROW_RECENT_LIMIT, RECENT_ACTION_SLOT_PX, WelcomeMetrics,
};

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let dir =
        std::env::temp_dir().join(format!("kode-welcome-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    dir
}

fn welcome_session(tag: &str) -> WorkbenchSession<HeadlessHost> {
    let dir = make_temp_dir(tag);
    crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime failed: {error}"))
}

fn slot_index_with_a11y(
    session: &WorkbenchSession<HeadlessHost>,
    role: SemanticRole,
    name: &str,
) -> Option<u32> {
    let editor = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(editor)?;
    slots.iter().enumerate().find_map(|(index, _slot)| {
        kernel
            .committed_a11y(editor, index as u32)
            .filter(|(slot_role, slot_name)| *slot_role == role && *slot_name == name)
            .map(|_| index as u32)
    })
}

#[test]
fn welcome_sources_stay_minimal_and_never_reuse_settings_or_literal_colors() {
    let sources = [
        include_str!("../welcome_page.rs"),
        include_str!("welcome_styles.rs"),
        include_str!("welcome_sections.rs"),
    ];
    let forbidden_style_path = ["styles", "shell", "settings"].join(".");
    for source in sources {
        assert!(
            !source.contains(&forbidden_style_path),
            "Welcome must never reuse Settings form styles"
        );
        assert!(
            !source.contains("0x") && !source.contains("rgb(") && !source.contains("rgba("),
            "Welcome styles must not embed literal color values"
        );
        assert!(
            !source.contains("brand_mark") && !source.contains("welcome-brand-title"),
            "Welcome must not emit the removed brand banner"
        );
        assert!(
            !source.contains("welcome-action-clone-repo"),
            "Welcome must not emit unwired fake actions"
        );
    }
}

#[test]
fn responsive_metrics_cap_recent_rows_and_collapse_below_620() {
    let narrow = WelcomeMetrics::for_surface(619.0, 640.0, 12);
    assert!(!narrow.two_column);
    assert_eq!(narrow.recent_limit, NARROW_RECENT_LIMIT);
    assert_eq!(narrow.visible_recent_rows(12), NARROW_RECENT_LIMIT);
    assert!(narrow.recent_overflow(12));

    let wide = WelcomeMetrics::for_surface(1100.0, 760.0, 12);
    assert!(wide.two_column);
    assert_eq!(wide.recent_limit, MAX_RECENT_SHOWN);
    assert_eq!(wide.visible_recent_rows(12), MAX_RECENT_SHOWN);
    assert!(!wide.recent_overflow(MAX_RECENT_SHOWN));
    assert!(wide.recent_overflow(MAX_RECENT_SHOWN + 1));
    assert!((wide.content_w - 640.0).abs() < 0.01);
}

#[test]
fn welcome_content_stays_inside_centered_settings_modal_in_dark_and_light() {
    use crate::workbench_app::theme::UiTheme;

    // With the left dock open (~309px) and right stripe (40px), Welcome centers inside the
    // editor surface while the 954px Settings modal centers on the full viewport.
    for (vp_w, vp_h, modal_w) in [(1280.0_f32, 800.0_f32, 954.0_f32), (1440.0, 900.0, 954.0)] {
        let editor_left = 309.0;
        let editor_w = vp_w - editor_left - 40.0;
        let m = WelcomeMetrics::for_surface(editor_w, vp_h - 100.0, 4);
        let welcome_left = editor_left + m.content_x;
        let welcome_right = welcome_left + m.content_w;
        let modal_left = (vp_w - modal_w) * 0.5;
        let modal_right = modal_left + modal_w;
        assert!(
            welcome_left >= modal_left && welcome_right <= modal_right,
            "Welcome [{welcome_left}..{welcome_right}] overflows modal [{modal_left}..{modal_right}] at {vp_w}x{vp_h}"
        );
    }

    let remove_label = tr("common-recent-remove");
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let mut session = welcome_session(&format!("modal-fit-{theme:?}"));
        {
            let mut controller = session
                .controller
                .try_borrow_mut()
                .unwrap_or_else(|error| panic!("{error}"));
            controller
                .explorer_ops_mut()
                .recent_mut()
                .record_open("C:/workspace/alpha".to_owned(), 1)
                .unwrap_or_else(|error| panic!("{error}"));
        }
        session
            .dispatch_message(WorkbenchMsg::SetTheme(theme))
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(
            slot_index_with_a11y(
                &session,
                SemanticRole::Pane,
                &tr("welcome-pane-a11y")
            )
            .is_some(),
            "{theme:?}: Welcome pane missing"
        );
        assert!(
            slot_index_with_a11y(&session, SemanticRole::Button, &remove_label).is_some(),
            "{theme:?}: Remove action must remain accessible"
        );
    }
}

#[test]
fn welcome_start_actions_have_focus_click_key_and_a11y_bindings() {
    let mut session = welcome_session("a11y");
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let editor = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(editor).unwrap_or(&[]);
    for key_id in [
        "welcome-action-new-file",
        "welcome-action-open-file",
        "welcome-action-open-folder",
    ] {
        let label = tr(key_id);
        let (index, slot) = slots
            .iter()
            .enumerate()
            .find(|(index, _slot)| {
                kernel
                    .committed_a11y(editor, *index as u32)
                    .is_some_and(|(role, name)| role == SemanticRole::Button && name == label)
                    && kernel.committed_key_action(editor, *index as u32).is_some()
            })
            .map(|(index, slot)| (index as u32, slot))
            .unwrap_or_else(|| panic!("Welcome action {key_id} was not emitted"));
        assert_ne!(
            slot.binding,
            kpui::prelude::Slot::NONE_INDEX,
            "missing click binding for {key_id}"
        );
        assert!(
            kernel
                .committed_focus_specs(editor)
                .iter()
                .any(|(slot_index, _spec)| *slot_index == index),
            "{key_id} must participate in Tab order"
        );
    }
    let has_footer_theme = slots.iter().any(|slot| {
        kernel.committed_text(editor, slot) == Some(tr("welcome-theme-label").as_str())
    });
    assert!(!has_footer_theme, "Welcome must omit footer setup clutter");
}

#[test]
fn recent_pin_and_remove_use_equal_fixed_width_slots_without_text_jitter() {
    let mut session = welcome_session("recent-slots");
    {
        let mut controller = session
            .controller
            .try_borrow_mut()
            .unwrap_or_else(|error| panic!("{error}"));
        let recent = controller.explorer_ops_mut().recent_mut();
        for (idx, name) in ["项目甲", "project-beta", "项目丙"].iter().enumerate() {
            recent
                .record_open(format!("C:/workspace/{name}"), idx as u64 + 1)
                .unwrap_or_else(|error| panic!("{error}"));
        }
    }
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let pin_label = tr("common-recent-pin");
    let remove_label = tr("common-recent-remove");
    let pin_index = slot_index_with_a11y(&session, SemanticRole::ToggleButton, &pin_label)
        .unwrap_or_else(|| panic!("Pin slot missing"));
    let remove_index = slot_index_with_a11y(&session, SemanticRole::Button, &remove_label)
        .unwrap_or_else(|| panic!("Remove slot missing"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    let pin_width = fixed_width_of(
        session.runtime.style_table(),
        slots[pin_index as usize].style,
    );
    let remove_width = fixed_width_of(
        session.runtime.style_table(),
        slots[remove_index as usize].style,
    );
    assert_eq!(pin_width, remove_width);
    assert_eq!(pin_width, Some(RECENT_ACTION_SLOT_PX));
}

#[test]
fn empty_recent_state_emits_hint_and_no_row_actions() {
    let mut session = welcome_session("recent-empty");
    let remove_payloads: Vec<u64> = {
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"));
        let paths: Vec<String> = session
            .controller
            .try_borrow()
            .unwrap_or_else(|error| panic!("{error}"))
            .explorer_ops()
            .recent()
            .entries()
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let id = state.0.paths.try_borrow_mut().ok()?.intern(&path);
                Some(
                    crate::workbench_app::startup_view::WelcomeRouteAction::RemoveRecent(id)
                        .encode(),
                )
            })
            .collect()
    };
    for raw in remove_payloads {
        session
            .dispatch_message(WorkbenchMsg::WelcomeAction(raw))
            .unwrap_or_else(|error| panic!("{error}"));
    }
    session
        .dispatch_message(WorkbenchMsg::RefreshExplorer)
        .unwrap_or_else(|error| panic!("{error}"));
    let editor = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(editor).unwrap_or(&[]);
    let has_empty_hint = slots.iter().any(|slot| {
        kernel.committed_text(editor, slot) == Some(tr("welcome-recent-empty").as_str())
    });
    assert!(
        has_empty_hint,
        "empty Recent section must show the localized empty hint"
    );
    assert!(
        slot_index_with_a11y(
            &session,
            SemanticRole::ToggleButton,
            &tr("common-recent-pin")
        )
        .is_none(),
        "empty state must not emit Pin actions"
    );
}

#[test]
fn welcome_emits_zero_overlay_offsets_so_modals_never_occlude() {
    let mut session = welcome_session("no-overlay-offset");
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let editor = session.scopes.editor;
    let overrides = session
        .runtime
        .kernel()
        .committed_layout_overrides(editor)
        .unwrap_or(&[]);
    assert!(
        overrides.iter().all(|(_, ov)| !ov.is_overlay()),
        "Welcome in-flow content must never set OVERLAY_OFFSET (would bleed over modals): {overrides:?}"
    );
}

fn fixed_width_of(table: &kpui::style::StyleTable, style: kpui::prelude::StyleId) -> Option<f32> {
    table
        .get(style)
        .ok()
        .and_then(|entry| match entry.layout().width() {
            Sizing::Fixed(px) => Some(px.0),
            _ => None,
        })
}

#[test]
fn closing_last_tab_renders_centered_welcome_with_zero_stray_top_left_text() {
    let dir = make_temp_dir("close-last-tab");
    fs::write(dir.join("main.rs"), "fn main() {}\n")
        .unwrap_or_else(|error| panic!("write failed: {error}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime failed: {error}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|error| panic!("{error}"));

    // Close every open tab (including any initial Welcome tab) so zero tabs remain.
    let all_views: Vec<_> = session
        .controller
        .try_borrow()
        .unwrap_or_else(|error| panic!("{error}"))
        .registry_view_ids();
    assert!(!all_views.is_empty(), "expected at least one open tab");
    for view_id in all_views {
        session
            .controller
            .try_borrow_mut()
            .unwrap_or_else(|error| panic!("{error}"))
            .request_close_view(view_id)
            .unwrap_or_else(|error| panic!("{error}"));
    }
    assert!(
        session
            .controller
            .try_borrow()
            .unwrap_or_else(|error| panic!("{error}"))
            .registry_view_ids()
            .is_empty(),
        "all tabs must be closed for zero-tab Welcome check"
    );

    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("rebuild failed: {error}"));
    let editor = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(editor).unwrap_or(&[]);
    let welcome_key = kpui::prelude::NodeKey::from_str("kode/welcome");
    assert!(
        slots.iter().any(|slot| slot.key == welcome_key),
        "zero-tab state must emit the centered Welcome view"
    );
    let stray_hint = tr("editor-empty-hint");
    let stray_open = tr("editor-empty-open-file");
    for slot in slots {
        if let Some(text) = kernel.committed_text(editor, slot) {
            assert_ne!(text, stray_hint, "stray editor-empty-hint leaked into frame");
            assert_ne!(
                text, stray_open,
                "stray editor-empty-open-file leaked into frame"
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn welcome_start_open_file_normalizes_trailing_ellipsis_without_dropping_a11y_in_both_locales() {
    use super::welcome_sections::display_ellipsis;

    assert_eq!(display_ellipsis("Open File...").as_ref(), "Open File\u{2026}");
    assert_eq!(display_ellipsis("Open Folder...").as_ref(), "Open Folder\u{2026}");
    assert_eq!(display_ellipsis("打开文件...").as_ref(), "打开文件\u{2026}");
    assert_eq!(display_ellipsis("打开文件夹...").as_ref(), "打开文件夹\u{2026}");
    assert_eq!(display_ellipsis("New File").as_ref(), "New File");

    let mut session = welcome_session("open-file-ellipsis");
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let editor = session.scopes.editor;
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(editor).unwrap_or(&[]);
    let expected_display = display_ellipsis(&tr("welcome-action-open-file")).into_owned();
    assert!(
        slots.iter().any(|slot| kernel.committed_text(editor, slot) == Some(expected_display.as_str())),
        "expected Welcome Start row to render {expected_display:?}"
    );
}
