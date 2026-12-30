// @author kongweiguang
#![deny(unsafe_code)]

//! Layout, chip formatting, and single-line clipping tests for the Git Log filter bar.

use super::*;
use crate::workbench_app::emit::bottom::git_log::log_models::format_filter_chip_label;

#[test]
fn filter_bar_fits_1280px_viewport_cleanly() {
    let list_w = 623.0;
    for (repo, has_clear, count) in [
        (None, false, "1 commit"),
        (None, true, "100+ commits"),
        (Some("repo-alpha"), false, "1 commit"),
    ] {
        let layout = compute_filter_bar_layout(list_w, repo, has_clear, count);
        assert!(layout.estimated_total_w <= list_w + 0.5);
        assert!(layout.search_w >= SEARCH_HARD_MIN_PX);
    }
}

#[test]
fn filter_bar_expands_on_wide_panes_and_stays_bounded_on_narrow_panes() {
    let wide = compute_filter_bar_layout(920.0, None, false, "12 commits");
    assert!(!wide.compact);
    assert!(wide.estimated_total_w <= 920.0 + 0.5);

    let narrow = compute_filter_bar_layout(380.0, Some("repo-alpha"), false, "1 commit");
    assert!(narrow.compact);
    assert_eq!(narrow.search_w, SEARCH_HARD_MIN_PX);
}

#[test]
fn chip_labels_show_active_values_with_colon_and_preserve_compact_mode() {
    assert_eq!(format_filter_chip_label("Date", None, false), "Date \u{25be}");
    assert_eq!(
        format_filter_chip_label("Date", Some("Last 7 days"), false),
        "Date: Last 7 days \u{25be}"
    );
    assert_eq!(
        format_filter_chip_label("Date", Some("Last 24 hours"), false),
        "Date: Last 24 hours \u{25be}"
    );
    assert_eq!(
        format_filter_chip_label("Date", Some("Last 30 days"), false),
        "Date: Last 30 days \u{25be}"
    );
    assert_eq!(
        format_filter_chip_label("Branch", Some("HEAD"), false),
        "Branch: HEAD \u{25be}"
    );
    assert_eq!(
        format_filter_chip_label("Date", Some("Last 7 days"), true),
        "Date \u{25be}"
    );
}

#[test]
fn chip_display_value_prefers_human_date_preset_over_iso_timestamp() {
    let preset_val = chip_display_value(
        None,
        None,
        DatePreset::Last7Days,
        Some("2026-12-23T12:00:00Z"),
        None,
        GitLogFilterDropdown::Date,
    );
    assert_eq!(preset_val, Some(DatePreset::Last7Days.label()));

    let cleared_val = chip_display_value(
        None,
        None,
        DatePreset::All,
        None,
        None,
        GitLogFilterDropdown::Date,
    );
    assert_eq!(cleared_val, None);
}

#[test]
fn filter_and_refs_search_styles_clip_and_ellipsize_single_line() {
    use kpui::prelude::{HeadlessHost, Px, Size, Sizing, WindowId};
    use kpui::style::{Overflow, OverflowAxes, TextOverflow};
    use kpui::types::WhiteSpace;

    let dir = std::env::temp_dir().join(format!(
        "kode-w21-gitlog-filter-clip-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let table = session.runtime.style_table();
    let expected_grow_min_zero = Sizing::Grow {
        weight: 1.0,
        min: Some(Px(0.0)),
        max: None,
    };
    let clipped_input_count = (0..table.len())
        .filter_map(|i| table.get(kpui::prelude::StyleId(i as u32)).ok())
        .filter(|entry| {
            entry.cursor() == Some(kpui::prelude::CursorIcon::Text)
                && entry.paint().border_widths().left == Px(1.0)
                && entry.layout().height() == Sizing::Fixed(Px(26.0))
                && entry.layout().overflow() == OverflowAxes::all(Overflow::Clip)
                && entry.layout().width() == expected_grow_min_zero
        })
        .count();
    assert!(clipped_input_count >= 1);

    let ellipsis_nowrap_count = (0..table.len())
        .filter_map(|i| table.get(kpui::prelude::StyleId(i as u32)).ok())
        .filter(|entry| {
            entry.layout().overflow() == OverflowAxes::all(Overflow::Clip)
                && entry.layout().text_overflow() == TextOverflow::Ellipsis
                && entry.paint().white_space() == WhiteSpace::NoWrap
                && entry.layout().width() == expected_grow_min_zero
        })
        .count();
    assert!(ellipsis_nowrap_count >= 2);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn filter_bar_suppresses_zero_count_while_loading_and_strips_unicode_chevron_for_kit_bar() {
    let mut data = crate::workbench_app::controller::GitLogViewData::empty();
    data.available = true;
    data.active_filter_count = 1;
    data.loading = true;
    assert_eq!(format_live_count_text(&data), "");

    data.loading = false;
    assert_eq!(format_live_count_text(&data), graph_palette::format_commit_count(0, false));

    assert_eq!(format_chip_text("Date", None, false), "Date");
    assert_eq!(format_chip_text("Date", Some("Last 7 days"), false), "Date: Last 7 days");
    assert_eq!(format_chip_text("Date", Some("Last 7 days"), true), "Date");
}

struct ClearBarProbe {
    inner: crate::workbench_app::WorkbenchApp,
    styles: Option<crate::workbench_app::chrome::ThemeStyleSets>,
}

impl kpui::prelude::Application for ClearBarProbe {
    type State = kpui::prelude::ValueState<crate::workbench_app::messages::WorkbenchState>;
    type Message = crate::workbench_app::messages::WorkbenchMsg;
    type Routes = crate::workbench_app::messages::WorkbenchRoutes;
    fn initial_state(&self) -> Self::State {
        <crate::workbench_app::WorkbenchApp as kpui::prelude::Application>::initial_state(
            &self.inner,
        )
    }
    fn register(
        &mut self,
        setup: &mut kpui::prelude::AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.styles = Some(crate::workbench_app::chrome::register_styles(
            setup,
            Px(crate::workbench_app::chrome::tokens::CODE_FONT),
        )?);
        <crate::workbench_app::WorkbenchApp as kpui::prelude::Application>::register(
            &mut self.inner,
            setup,
        )
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        _scope: kpui::types::ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(style_sets) = self.styles.as_ref() else {
            return;
        };
        let styles = style_sets.get_preset_with_ui_font(crate::theme::KodeThemeId::KodeDark, 13);
        let tier = style_sets.editor_font_tier_preset(crate::theme::KodeThemeId::KodeDark, 14);
        let mut view = crate::workbench_app::model::WorkbenchView::empty_adapter();
        view.git_log.active_filter_count = 1;
        let ctx = RenderContext {
            styles: &styles,
            editor_font_tier: tier,
            routes,
            view: &view,
            shell: &state.0.shell,
            paths: state.0.paths.as_ref(),
            viewport: Size::new(Px(1280.0), Px(820.0)),
            drawer: crate::workbench_app::shell_state::DrawerMode::Split,
            diff_toolbar: false,
            left_visible: true,
            right_visible: false,
            has_commit_changes: false,
            notice: None,
            tab_spaces: 4,
            editor_selection: None,
            editor_bracket_pair: None,
            editor_find_matches: &[],
            editor_active_find: None,
            terminal_selection: None,
            recent_workspaces: &[],
            workspace_root: "",
            split_secondary: None,
            lsp_bridge: None,
            w10: None,
            ime_composition: None,
            diagnostics_fanout: None,
            lsp_manager_snapshot: None,
            formatter_snapshot: None,
            plugin_snapshot: None,
            missing_on_disk_views: &[],
        };
        emit_filter_chip_bar(
            writer,
            &ctx,
            NodeKey::from_str("test/git/filter_chips"),
            GitLogW9Routes::default(),
            false,
        );
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <crate::workbench_app::WorkbenchApp as kpui::prelude::Application>::reducer()
    }
}

fn make_clear_bar_probe(
    inner: crate::workbench_app::WorkbenchApp,
) -> kpui::prelude::AppRuntime<ClearBarProbe, kpui::prelude::HeadlessHost> {
    kpui::prelude::AppRuntime::new(
        ClearBarProbe {
            inner,
            styles: None,
        },
        kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
    )
    .unwrap_or_else(|e| panic!("rt: {e}"))
}

#[test]
fn clear_filter_button_exposes_button_role_and_exact_clear_a11y_name() {
    let dir = std::env::temp_dir().join(format!("kode-w35-clear-a11y-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("wb: {e}")),
    ));
    let inner =
        crate::workbench_app::WorkbenchApp::new(controller, &kode_core::WorkbenchSettings::new());
    let mut rt = make_clear_bar_probe(inner);
    let root = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    let clear_key = NodeKey::from_str("test/git/filter_chips").child(0);
    let slots = rt.kernel().committed_scope_slots(root).unwrap_or(&[]);
    let idx = slots
        .iter()
        .position(|s| s.key == clear_key)
        .unwrap_or_else(|| panic!("expected Clear button slot"));
    assert_eq!(
        rt.kernel().committed_a11y(root, idx as u32),
        Some((SemanticRole::Button, tr("git-log-clear-short").as_str()))
    );
    assert_eq!(tr("git-log-clear-short"), "Clear");
    drop(rt);
    let _ = std::fs::remove_dir_all(&dir);
}
