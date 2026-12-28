// @author kongweiguang
#![deny(unsafe_code)]

//! B14 Welcome acceptance tests: no Settings form reuse, responsive caps, fixed action slots,
//! CJK-safe truncation, and keyboard/accessibility bindings on the real emitted slot tree.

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
    let dir = std::env::temp_dir().join(format!("kode-b14-{tag}-{}-{nonce}", std::process::id()));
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
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scope)?;
    slots.iter().enumerate().find_map(|(index, _slot)| {
        kernel
            .committed_a11y(session.scope, index as u32)
            .filter(|(slot_role, slot_name)| *slot_role == role && *slot_name == name)
            .map(|_| index as u32)
    })
}

#[test]
fn welcome_sources_never_reuse_settings_form_styles_or_literal_colors() {
    let sources = [
        include_str!("../welcome_page.rs"),
        include_str!("welcome_styles.rs"),
        include_str!("welcome_sections.rs"),
        include_str!("brand_mark.rs"),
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
    }
}

#[test]
fn responsive_metrics_cap_recent_rows_and_keep_narrow_single_column() {
    let narrow = WelcomeMetrics::for_surface(640.0, 700.0);
    assert!(!narrow.two_column);
    assert_eq!(narrow.recent_limit, NARROW_RECENT_LIMIT);
    assert_eq!(narrow.visible_recent_rows(9), NARROW_RECENT_LIMIT);
    assert!(narrow.recent_overflow(9));
    let wide = WelcomeMetrics::for_surface(1100.0, 1400.0);
    assert!(wide.two_column);
    assert_eq!(wide.recent_limit, MAX_RECENT_SHOWN);
    assert_eq!(wide.visible_recent_rows(9), MAX_RECENT_SHOWN);
    assert!(!wide.recent_overflow(MAX_RECENT_SHOWN));
    assert!(wide.recent_overflow(MAX_RECENT_SHOWN + 1));
}

#[test]
fn welcome_actions_have_focus_specs_click_bindings_key_bindings_and_labels() {
    let mut session = welcome_session("a11y");
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let label = tr("welcome-action-new-file");
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scope).unwrap_or(&[]);
    // The Welcome action is the matching button that also publishes an Enter key binding;
    // other chrome may carry the same generic label without being the page action.
    let (index, slot) = slots
        .iter()
        .enumerate()
        .find(|(index, _slot)| {
            kernel
                .committed_a11y(session.scope, *index as u32)
                .is_some_and(|(role, name)| role == SemanticRole::Button && name == label)
                && kernel
                    .committed_key_action(session.scope, *index as u32)
                    .is_some()
        })
        .map(|(index, slot)| (index as u32, slot))
        .unwrap_or_else(|| panic!("New File action button was not emitted"));
    assert_ne!(
        slot.binding,
        kpui::prelude::Slot::NONE_INDEX,
        "missing click binding"
    );
    assert!(
        kernel
            .committed_focus_specs(session.scope)
            .iter()
            .any(|(slot_index, _spec)| *slot_index == index),
        "action must participate in Tab order"
    );
    assert!(
        kernel.committed_key_action(session.scope, index).is_some(),
        "action must publish an Enter key binding"
    );
    assert_eq!(
        kernel.committed_a11y(session.scope, index),
        Some((SemanticRole::Button, label.as_str()))
    );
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
        .committed_scope_slots(session.scope)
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
fn empty_recent_state_emits_friendly_hint_and_no_row_actions() {
    let mut session = welcome_session("recent-empty");
    {
        let mut controller = session
            .controller
            .try_borrow_mut()
            .unwrap_or_else(|error| panic!("{error}"));
        let paths: Vec<String> = controller
            .explorer_ops_mut()
            .recent_mut()
            .entries()
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        for path in paths {
            let _ = controller.explorer_ops_mut().recent_mut().remove(&path);
        }
    }
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("{error}"));
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scope).unwrap_or(&[]);
    let has_empty_hint = slots.iter().any(|slot| {
        kernel.committed_text(session.scope, slot) == Some(tr("welcome-recent-empty").as_str())
    });
    assert!(
        has_empty_hint,
        "empty Recent Projects must show the localized empty hint"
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

fn fixed_width_of(table: &kpui::style::StyleTable, style: kpui::prelude::StyleId) -> Option<f32> {
    table
        .get(style)
        .ok()
        .and_then(|entry| match entry.layout().width() {
            Sizing::Fixed(px) => Some(px.0),
            _ => None,
        })
}
