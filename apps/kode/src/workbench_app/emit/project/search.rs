// @author kongweiguang
#![deny(unsafe_code)]

//! Controller-backed global Search panel with grouped collapsible hits, `GlobFilter`, and Replace UI.

pub(crate) mod styles;
mod toolbar;
pub(crate) mod tree;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use kode_core::search::SearchHit;
use kpui::prelude::{BoundAction, NodeKey, Route, SlotWriter};

use self::styles::SearchPanelStyles;
use self::toolbar::{emit_glob_filter_rows, emit_query_row, emit_replace_rows};
use self::tree::{SearchHitSnippet, build_grouped_rows, emit_grouped_rows};
use super::super::common::{RenderContext, key};
use crate::search_panel::SearchPanelState as PanelState;
use crate::search_panel::view_state::SearchPanelViewState;

/// Optional route bindings wired by Integration Owner for interactive Wave 8 search controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SearchPanelActions {
    pub(crate) toggle_filters: Option<BoundAction>,
    pub(crate) focus_include_glob: Option<BoundAction>,
    pub(crate) focus_exclude_glob: Option<BoundAction>,
    pub(crate) toggle_replace: Option<BoundAction>,
    pub(crate) focus_replace: Option<BoundAction>,
    pub(crate) replace_current: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) confirm_replace_all: Option<BoundAction>,
    pub(crate) cancel_replace_all: Option<BoundAction>,
    pub(crate) collapse_all: Option<BoundAction>,
    pub(crate) expand_all: Option<BoundAction>,
    pub(crate) toggle_file_route: Option<Route<u64>>,
}

/// Complete borrowed inputs for rendering the Wave 8 grouped search and replace panel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SearchEmitState<'a> {
    pub(crate) view_state: &'a SearchPanelViewState,
    pub(crate) hits: &'a [SearchHit],
    pub(crate) snippets: &'a BTreeMap<(String, u64, u64), SearchHitSnippet>,
    pub(crate) styles: Option<&'a SearchPanelStyles>,
    pub(crate) actions: SearchPanelActions,
}

/// Emits the query bar, compact `Aa`/`\b`/`.*` chips, and grouped live hit tree.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let default_state = SearchPanelViewState::default();
    let empty_snippets = BTreeMap::new();
    let converted_hits: Vec<SearchHit> = context
        .view
        .search
        .hits
        .iter()
        .map(|hit| SearchHit {
            path: hit.path.clone(),
            line: hit.line,
            column: hit.column,
            matched_text: hit.matched_text.clone(),
        })
        .collect();
    let state = SearchEmitState {
        view_state: &default_state,
        hits: &converted_hits,
        snippets: &empty_snippets,
        styles: None,
        actions: SearchPanelActions::default(),
    };
    emit_with_state(writer, context, &state);
}

/// Emits the full Wave 8 Search panel with live glob filtering, collapse state, and Replace UI.
pub(crate) fn emit_with_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &SearchEmitState<'_>,
) {
    let fallback_styles = SearchPanelStyles::fallback_from_chrome(context.styles);
    let panel_styles = state.styles.unwrap_or(&fallback_styles);
    let filter = state.view_state.filters.compile();
    let (rows, _summaries, stats) = build_grouped_rows(state.hits, &filter, &state.view_state.tree);
    let node: NodeKey = key("kode/search");
    let header_overhead = compute_header_overhead_px(state.view_state);

    writer.container(node, context.styles.shell.dock.body, |writer| {
        emit_query_row(
            writer,
            context,
            node,
            panel_styles,
            &state.view_state.filters,
            &state.view_state.replace,
            &state.actions,
        );
        emit_glob_filter_rows(
            writer,
            context,
            node,
            &state.view_state.filters,
            &state.actions,
        );
        emit_replace_rows(
            writer,
            context,
            node,
            &state.view_state.replace,
            &state.actions,
            stats.visible_files,
            stats.visible_matches,
        );
        let summary = format_metadata(SearchMetadataSummary {
            state: context.view.search.state,
            total_hits: if filter.is_empty() {
                context.view.search.total_hits
            } else {
                stats.visible_matches
            },
            files_scanned: context.view.search.files_scanned,
            truncated: context.view.search.truncated,
            visible_files: stats.visible_files,
            filtered: !filter.is_empty(),
        });
        writer.text_styled(node.child(60), context.styles.text.dim, &summary);
        emit_grouped_rows(
            writer,
            context,
            node,
            panel_styles,
            &rows,
            state.snippets,
            &state.actions,
            header_overhead,
        );
    });
}

/// Estimates vertical chrome consumed by visible toolbar, filter, and replace rows.
fn compute_header_overhead_px(state: &SearchPanelViewState) -> f32 {
    let mut overhead = 110.0;
    if state.filters.open || state.filters.has_active_filter() {
        overhead += 56.0;
    }
    if state.replace.expanded {
        overhead += 58.0;
        if state.replace.confirm_pending.is_some() {
            overhead += 44.0;
        }
    }
    if state.replace.status_message.is_some() {
        overhead += 20.0;
    }
    overhead
}

/// Bounded summary inputs used to format the global search metadata line.
#[derive(Clone, Copy, Debug)]
struct SearchMetadataSummary {
    state: PanelState,
    total_hits: usize,
    files_scanned: usize,
    truncated: bool,
    visible_files: usize,
    filtered: bool,
}

/// Formats bounded search lifecycle metadata including file count and active glob filter status.
fn format_metadata(summary: SearchMetadataSummary) -> String {
    match summary.state {
        PanelState::Closed => "就绪".to_string(),
        PanelState::Searching => "搜索中…".to_string(),
        PanelState::Complete => {
            let truncated_suffix = if summary.truncated {
                " · 已截断"
            } else {
                ""
            };
            if summary.filtered {
                format!(
                    "{} 条匹配（{} 个文件已筛选） · 共扫描 {} 个文件{truncated_suffix}",
                    summary.total_hits, summary.visible_files, summary.files_scanned
                )
            } else {
                format!(
                    "{} 条匹配 · {} 个文件{truncated_suffix}",
                    summary.total_hits, summary.files_scanned
                )
            }
        }
    }
}

#[cfg(test)]
mod repro_tests {
    use std::time::{Duration, Instant};

    use kode_core::WorkbenchSettings;
    use kpui::platform::PlatformEvent;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    use super::{PanelState, SearchMetadataSummary, format_metadata};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::search_panel::SearchPanelState;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::shell_state::{ActiveInput, PanelId, SettingsState};

    #[test]
    fn formats_localized_search_metadata() {
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Closed,
                total_hits: 0,
                files_scanned: 0,
                truncated: false,
                visible_files: 0,
                filtered: false,
            }),
            "就绪"
        );
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Searching,
                total_hits: 0,
                files_scanned: 0,
                truncated: false,
                visible_files: 0,
                filtered: false,
            }),
            "搜索中…"
        );
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Complete,
                total_hits: 1234,
                files_scanned: 42,
                truncated: true,
                visible_files: 12,
                filtered: false,
            }),
            "1234 条匹配 · 42 个文件 · 已截断"
        );
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Complete,
                total_hits: 5,
                files_scanned: 42,
                truncated: false,
                visible_files: 2,
                filtered: true,
            }),
            "5 条匹配（2 个文件已筛选） · 共扫描 42 个文件"
        );
    }

    #[test]
    fn search_main_repro() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .unwrap_or_else(|| panic!("missing repo root"));
        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let mut session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            root,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
            .unwrap_or_else(|e| panic!("open search: {e}"));
        let mut state =
            WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
        state.shell.left.open = true;
        state.shell.left.active = PanelId::Search;
        state.shell.active_input = ActiveInput::Search;
        for ch in ["m", "a", "i", "n"] {
            let ev = PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: ch.to_string(),
            };
            assert!(handle_platform_event(&mut state, &ev));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = handle_platform_event(&mut state, &PlatformEvent::WakeRequested);
            if session.controller.borrow().search_state() == SearchPanelState::Complete {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let hits = session.controller.borrow_mut().view().search.hits.len();
        assert!(hits > 0, "expected matches for 'main' inside kode repo");
        session
            .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
            .unwrap_or_else(|e| panic!("close search: {e}"));
        session
            .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
            .unwrap_or_else(|e| panic!("reopen search with hits: {e}"));
    }
}
