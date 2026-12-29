// @author kongweiguang
#![deny(unsafe_code)]

//! Topbar geometry, DPI, and caption icon regression tests.

use super::*;

#[test]
fn measured_pills_keep_full_names_at_normal_widths_and_fit_at_420() {
    let wide = plan_pills(1280.0, "personal-projects", "feature/wave-8.5b-polish", "");
    assert_eq!(wide.project_text, "personal-projects");
    assert_eq!(wide.branch_text, "feature/wave-8.5b-polish");
    assert!(wide.total_width <= LEFT_CONTROLS_WIDE_MAX.max(wide.total_width));

    let compact = plan_pills(420.0, "个人工作台超长项目名称测试", "功能分支/超长中文名称", "");
    assert!(compact.show_branch);
    assert!(compact.total_width <= topbar_layout::pill_budget_px(420.0) + 0.01);
    assert!(compact.project_width <= LEFT_CONTROLS_COMPACT_MAX.max(compact.project_width));
}

#[test]
fn drag_space_declares_native_drag_without_marking_interactive_controls() {
    let session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(kpui::types::Size::new(
            kpui::types::Px(1280.0),
            kpui::types::Px(820.0),
        )),
        env!("CARGO_MANIFEST_DIR"),
        kpui::types::WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.topbar)
        .unwrap_or_else(|| panic!("missing scope"));
    let slot_style = |name: kpui::types::NodeKey| {
        let slot = slots
            .iter()
            .find(|slot| slot.key == name)
            .unwrap_or_else(|| panic!("missing {name:?}"));
        session
            .runtime
            .style_table()
            .get(slot.style)
            .unwrap_or_else(|error| panic!("missing style: {error}"))
    };
    let topbar = slot_style(key("kode/topbar"));
    assert_eq!(
        topbar.layout().height(),
        kpui::prelude::Sizing::Fixed(kpui::types::Px(40.0))
    );
    assert_eq!(
        slot_style(key("kode/topbar/drag-space"))
            .layout()
            .window_control_area(),
        kpui::types::WindowControlArea::Drag
    );
    let interactive = [
        key("kode/topbar/menu"),
        key("kode/topbar/project"),
        key("kode/topbar/branch"),
        key("kode/topbar/search"),
        key("kode/topbar/settings"),
    ];
    for name in interactive {
        assert_eq!(
            slot_style(name).layout().window_control_area(),
            kpui::types::WindowControlArea::None,
            "{name:?} must never claim Drag"
        );
    }
    assert_caption_buttons(&session, slots);
    for pill in [key("kode/topbar/project"), key("kode/topbar/branch")] {
        let over = session
            .runtime
            .kernel()
            .committed_layout_override(session.scopes.topbar, kpui::types::LocalNodeKey::semantic(pill))
            .unwrap_or_else(|| panic!("missing 28px pill override for {pill:?}"));
        assert!(over.has_fixed_h());
        assert_eq!(over.height_px(), TOPBAR_PILL_HEIGHT_PX);
    }
}

fn assert_caption_buttons(
    session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>,
    slots: &[kpui::prelude::Slot],
) {
    for (index, area, label) in [
        (0, kpui::types::WindowControlArea::Minimize, "minimize"),
        (1, kpui::types::WindowControlArea::Maximize, "maximize"),
        (2, kpui::types::WindowControlArea::Close, "close"),
    ] {
        let target = key("kode/topbar/window").child(index);
        let slot = slots
            .iter()
            .find(|slot| slot.key == target)
            .unwrap_or_else(|| panic!("missing {target:?}"));
        let style = session
            .runtime
            .style_table()
            .get(slot.style)
            .unwrap_or_else(|error| panic!("missing style: {error}"));
        assert_eq!(
            style.layout().width(),
            kpui::prelude::Sizing::Fixed(kpui::types::Px(40.0)),
            "{label} width"
        );
        assert_eq!(
            style.layout().height(),
            kpui::prelude::Sizing::Fixed(kpui::types::Px(40.0)),
            "{label} height"
        );
        assert!(
            session
                .runtime
                .kernel()
                .committed_layout_override(
                    session.scopes.topbar,
                    kpui::types::LocalNodeKey::semantic(target),
                )
                .is_none(),
            "{label} caption button must not be shrunk by a 28px layout override"
        );
        assert_eq!(style.layout().window_control_area(), area);
    }
}

#[test]
fn topbar_control_logical_metrics_hold_at_100_125_150_dpi() {
    use kpui::prelude::ScaleFactor;
    for scale in [1.0_f64, 1.25, 1.5] {
        let sf = ScaleFactor::new(scale).unwrap_or_else(|error| panic!("scale: {error}"));
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            kpui::prelude::HeadlessHost::new(kpui::types::Size::new(
                kpui::types::Px(1280.0),
                kpui::types::Px(820.0),
            ))
            .with_scale_factor(sf),
            env!("CARGO_MANIFEST_DIR"),
            kpui::types::WindowId::INVALID,
        )
        .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.topbar)
            .unwrap();
        for index in 0..3 {
            let slot = slots
                .iter()
                .find(|slot| slot.key == key("kode/topbar/window").child(index))
                .unwrap();
            let style = session.runtime.style_table().get(slot.style).unwrap();
            let width = match style.layout().width() {
                kpui::prelude::Sizing::Fixed(value) => value.0,
                other => panic!("caption width not fixed: {other:?}"),
            };
            let height = match style.layout().height() {
                kpui::prelude::Sizing::Fixed(value) => value.0,
                other => panic!("caption height not fixed: {other:?}"),
            };
            assert_eq!(width, 40.0, "scale={scale}");
            assert_eq!(height, 40.0, "scale={scale}");
        }
        for key in [key("kode/topbar/search"), key("kode/topbar/settings")] {
            let over = session
                .runtime
                .kernel()
                .committed_layout_override(session.scopes.topbar, kpui::types::LocalNodeKey::semantic(key))
                .unwrap();
            assert!(over.has_fixed_w() && over.has_fixed_h());
            assert_eq!(over.width_px(), 28.0);
            assert_eq!(over.height_px(), 28.0);
            let icon = key.child(1);
            let icon_over = session
                .runtime
                .kernel()
                .committed_layout_override(session.scopes.topbar, kpui::types::LocalNodeKey::semantic(icon))
                .unwrap();
            assert_eq!(icon_over.width_px(), 16.0);
            assert_eq!(icon_over.height_px(), 16.0);
        }
    }
}

#[test]
fn maximize_swaps_caption_icon_to_restore_and_back() {
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(kpui::types::Size::new(
            kpui::types::Px(1280.0),
            kpui::types::Px(820.0),
        )),
        env!("CARGO_MANIFEST_DIR"),
        kpui::types::WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let icon_source = |session: &crate::fixture::WorkbenchSession<_>| {
        let kernel = session.runtime.kernel();
        let slots = kernel.committed_scope_slots(session.scopes.topbar).unwrap();
        let key = key("kode/topbar/window").child(1).child(1);
        let index = slots.iter().position(|slot| slot.key == key).unwrap();
        kernel.committed_icon_source(session.scopes.topbar, &slots[index])
    };
    assert_eq!(
        icon_source(&session),
        Some(IconSource::Vector(KodeIcon::WindowMaximize.asset_key()))
    );
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::WindowAction(
            WindowAction::Maximize,
        ))
        .unwrap_or_else(|error| panic!("maximize: {error}"));
    assert_eq!(
        icon_source(&session),
        Some(IconSource::Vector(KodeIcon::WindowRestore.asset_key()))
    );
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::WindowAction(
            WindowAction::Maximize,
        ))
        .unwrap_or_else(|error| panic!("restore: {error}"));
    assert_eq!(
        icon_source(&session),
        Some(IconSource::Vector(KodeIcon::WindowMaximize.asset_key()))
    );
}

#[test]
fn topbar_matches_clean_idea_layout_without_inline_git_buttons() {
    let session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(kpui::types::Size::new(
            kpui::types::Px(1280.0),
            kpui::types::Px(820.0),
        )),
        env!("CARGO_MANIFEST_DIR"),
        kpui::types::WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.topbar)
        .unwrap_or_else(|| panic!("missing topbar scope"));
    for forbidden in [
        "kode/topbar/git-divider",
        "kode/topbar/git-update",
        "kode/topbar/git-commit",
        "kode/topbar/git-push",
    ] {
        assert!(
            !slots.iter().any(|slot| slot.key == key(forbidden)),
            "topbar must omit non-IDEA inline VCS control {forbidden}"
        );
    }
    for required in [
        "kode/topbar/menu",
        "kode/topbar/project",
        "kode/topbar/branch",
        "kode/topbar/search",
        "kode/topbar/settings",
    ] {
        assert!(
            slots.iter().any(|slot| slot.key == key(required)),
            "topbar missing required IDEA control {required}"
        );
    }
}

#[test]
fn topbar_search_binds_open_quick_open_files_and_branch_shows_sync_counts() {
    let src = include_str!("topbar.rs");
    let layout = include_str!("topbar_layout.rs");
    assert!(src.contains("Command::OpenQuickOpenFiles"));
    assert!(!src.contains("emit_git_quick_actions"));
    assert!(layout.contains("current.behind()"));
    assert!(layout.contains("current.ahead()"));
    assert!(layout.contains("upstream().is_some()"));
}
