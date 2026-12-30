// @author kongweiguang
#![deny(unsafe_code)]

//! Controller-backed global Search panel with grouped collapsible hits, `GlobFilter`, and Replace UI.

pub(crate) mod scope;
pub(crate) mod styles;
mod snippet;
mod toolbar;
pub(crate) mod tree;

#[cfg(test)]
mod d4_tests;
#[cfg(test)]
mod dd13_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod w24_tests;
#[cfg(test)]
mod w26_tests;
#[cfg(test)]
mod w35_tests;
#[cfg(test)]
mod w36_tests;
#[cfg(test)]
mod w37_tests;
#[cfg(test)]
mod w48_tests;

use std::collections::BTreeMap;

use kode_core::i18n::ArgValue;
use kode_core::search::SearchHit;
use kpui::prelude::{BoundAction, NodeKey, Route, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

/// Vertical breathing room between the Search option chip row and the match summary line.
pub(super) const SUMMARY_TOP_GAP_PX: f32 = 4.0;

use self::styles::SearchPanelStyles;
use self::toolbar::{emit_glob_filter_rows, emit_query_row, emit_replace_rows};
use self::tree::{SearchHitSnippet, build_grouped_rows, emit_grouped_rows};
use super::super::common::{RenderContext, key};
use crate::search_panel::SearchPanelState as PanelState;
use crate::search_panel::view_state::SearchPanelViewState;
use crate::workbench_app::i18n::{tr, tr_args};

/// Optional route bindings wired by Integration Owner for interactive Wave 8 / Wave D search controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SearchPanelActions {
    pub(crate) toggle_filters: Option<BoundAction>,
    pub(crate) focus_include_glob: Option<BoundAction>,
    pub(crate) focus_exclude_glob: Option<BoundAction>,
    pub(crate) toggle_replace: Option<BoundAction>,
    pub(crate) focus_replace: Option<BoundAction>,
    pub(crate) replace_current: Option<BoundAction>,
    pub(crate) replace_current_route: Option<Route<u64>>,
    pub(crate) replace_file_route: Option<Route<u64>>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) confirm_replace_all: Option<BoundAction>,
    pub(crate) cancel_replace_all: Option<BoundAction>,
    pub(crate) collapse_all: Option<BoundAction>,
    pub(crate) expand_all: Option<BoundAction>,
    pub(crate) toggle_view_mode: Option<BoundAction>,
    pub(crate) toggle_file_route: Option<Route<u64>>,
    pub(crate) dismiss_hit_route: Option<Route<u64>>,
    pub(crate) dismiss_file_route: Option<Route<u64>>,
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

/// Emits the full Wave 8 / Wave D Search panel with live glob filtering, collapse/flat state,
/// real per-hit Replace/Dismiss actions, `0.45` refreshing dimming, and Replace UI.
#[allow(
    clippy::too_many_lines,
    reason = "Flat render composition across toolbar, notices, and grouped result tree"
)]
pub(crate) fn emit_with_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &SearchEmitState<'_>,
) {
    let fallback_styles = SearchPanelStyles::fallback_from_chrome(context.styles);
    let panel_styles = state.styles.unwrap_or(&fallback_styles);
    let filter = state.view_state.filters.compile();
    let visible_hits: Vec<SearchHit> = state
        .hits
        .iter()
        .filter(|hit| {
            !state
                .view_state
                .is_hit_dismissed(&hit.path, hit.line, hit.column)
        })
        .cloned()
        .collect();
    let (rows, _summaries, stats) =
        build_grouped_rows(&visible_hits, &filter, &state.view_state.tree);
    let node: NodeKey = key("kode/search");
    let scope_hint = scope::empty_active_scope_hint(
        state.view_state.modal.scope,
        Some(context.view.active_path.as_str()),
    );
    let active_regex_error = if context.shell.search_regex {
        state.view_state.modal.regex_error.as_deref()
    } else {
        None
    };
    let summary = if active_regex_error.is_some() && visible_hits.is_empty() {
        String::new()
    } else {
        format_metadata(SearchMetadataSummary {
            state: context.view.search.state,
            total_hits: if filter.is_empty()
                && state.view_state.dismissed_hits.is_empty()
                && state.view_state.dismissed_files.is_empty()
            {
                context.view.search.total_hits
            } else {
                stats.visible_matches
            },
            files_scanned: context.view.search.files_scanned,
            truncated: context.view.search.truncated,
            visible_files: stats.visible_files,
            filtered: !filter.is_empty(),
        })
    };
    let wide_toolbar = matches!(
        context
            .shell
            .placement(crate::workbench_app::shell_state::PanelId::Search)
            .zone
            .dock_area(),
        crate::workbench_app::shell_state::DockArea::Bottom
    );
    let inline_summary = (wide_toolbar && !summary.is_empty()).then_some(summary.as_str());
    let header_overhead = compute_header_overhead_px(state.view_state)
        + if scope_hint.is_some() { 20.0 } else { 0.0 }
        + if active_regex_error.is_some() { 20.0 } else { 0.0 }
        + if wide_toolbar || summary.is_empty() { 0.0 } else { 18.0 + SUMMARY_TOP_GAP_PX };

    writer.container(node, context.styles.shell.dock.body, |writer| {
        emit_query_row(
            writer,
            context,
            node,
            panel_styles,
            &state.view_state.filters,
            &state.view_state.replace,
            &state.actions,
            inline_summary,
        );
        if !wide_toolbar && !summary.is_empty() {
            writer.begin_container(node.child(62), context.styles.shell.dock.body);
            if let Ok(gap) = LayoutOverride::new_checked(
                0.0,
                SUMMARY_TOP_GAP_PX,
                0.0,
                0.0,
                LayoutOverrideFlags::FIXED_H,
            ) {
                writer.set_layout_override(gap);
            }
            writer.end();
            writer.text_styled(node.child(60), context.styles.text.dim, &summary);
        }
        if let Some(error) = active_regex_error {
            let banner = format_regex_error_banner(error);
            writer.text_styled(node.child(59), context.styles.text.error, &banner);
        }
        if let Some(hint) = scope_hint.as_deref() {
            writer.text_styled(node.child(57), context.styles.text.warn, hint);
        }
        if !state.view_state.filters.exclude_spec.trim().is_empty() {
            let note = format!(
                "{}: {}",
                tr("search-glob-exclude"),
                state.view_state.filters.exclude_spec.trim()
            );
            writer.text_styled(node.child(58), context.styles.text.dim, &note);
        }
        emit_glob_filter_rows(
            writer,
            context,
            node,
            &state.view_state.filters,
            &state.view_state.modal,
            &state.actions,
        );
        emit_replace_rows(
            writer,
            context,
            node,
            &state.view_state.replace,
            &state.view_state.modal,
            &state.actions,
            stats.visible_files,
            stats.visible_matches,
        );
        let results_style = if (state.view_state.refreshing
            && context.view.search.state == PanelState::Searching)
            || state.view_state.modal.results_stale
        {
            panel_styles.dimmed_results
        } else {
            context.styles.shell.dock.body
        };
        writer.container(node.child(61), results_style, |writer| {
            emit_grouped_rows(
                writer,
                context,
                node,
                panel_styles,
                &rows,
                state.snippets,
                &state.actions,
                state.view_state.view_mode,
                tree::FileHeaderReplaceMode {
                    expanded: state.view_state.replace.expanded,
                    allowed: !(context.shell.search_regex
                        && state.view_state.modal.regex_error.is_some()),
                },
                header_overhead,
            );
        });
    });
}

/// Formats a localized regex error banner without duplicating English diagnostic prefixes.
#[must_use]
pub(crate) fn format_regex_error_banner(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let detail = if lower.starts_with("invalid regular-expression pattern:") {
        trimmed["invalid regular-expression pattern:".len()..].trim()
    } else if lower.starts_with("invalid regex:") {
        trimmed["invalid regex:".len()..].trim()
    } else {
        trimmed
    };
    tr_args("search-err-regex-syntax", &[("err", ArgValue::Str(detail))])
}

/// Returns the localized accessible label for the per-file replace button without adding `.ftl` keys.
fn replace_in_file_a11y() -> String {
    let key = "search-replace-file-a11y";
    let resolved = tr(key);
    if resolved != key {
        return resolved;
    }
    if matches!(
        crate::workbench_app::i18n::app_locale(),
        kode_core::i18n::LocaleId::ZhCn
    ) {
        "替换此文件全部匹配".to_owned()
    } else {
        "Replace all in file".to_owned()
    }
}

/// Estimates vertical chrome consumed by visible toolbar, filter, and replace rows.
fn compute_header_overhead_px(state: &SearchPanelViewState) -> f32 {
    let mut overhead = 92.0;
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
        PanelState::Closed => tr("search-status-ready"),
        PanelState::Searching => tr("search-status-searching"),
        PanelState::Complete => {
            let truncated = if summary.truncated {
                format!(" {}", tr("search-status-truncated"))
            } else {
                String::new()
            };
            if summary.filtered {
                tr_args(
                    "search-status-filtered",
                    &[
                        ("hits", ArgValue::Int(summary.total_hits as i64)),
                        ("files", ArgValue::Int(summary.visible_files as i64)),
                        ("count", ArgValue::Int(summary.files_scanned as i64)),
                        ("reason", ArgValue::Str(&truncated)),
                    ],
                )
            } else {
                let mut text = tr_args(
                    "search-summary-matches-files",
                    &[
                        ("matches", ArgValue::Int(summary.total_hits as i64)),
                        ("files", ArgValue::Int(summary.visible_files as i64)),
                    ],
                );
                if summary.total_hits == 0 {
                    text = tr("search-summary-no-matches");
                }
                if !truncated.is_empty() {
                    text.push_str(&truncated);
                }
                text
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
        use crate::workbench_app::i18n::{tr, tr_args};
        use kode_core::i18n::ArgValue;
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Closed,
                total_hits: 0,
                files_scanned: 0,
                truncated: false,
                visible_files: 0,
                filtered: false,
            }),
            tr("search-status-ready")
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
            tr("search-status-searching")
        );
        let trunc = format!(" {}", tr("search-status-truncated"));
        assert_eq!(
            format_metadata(SearchMetadataSummary {
                state: PanelState::Complete,
                total_hits: 1234,
                files_scanned: 42,
                truncated: true,
                visible_files: 12,
                filtered: false,
            }),
            format!(
                "{}{trunc}",
                tr_args(
                    "search-summary-matches-files",
                    &[
                        ("matches", ArgValue::Int(1234)),
                        ("files", ArgValue::Int(12)),
                    ],
                )
            )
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
            tr_args(
                "search-status-filtered",
                &[
                    ("hits", ArgValue::Int(5)),
                    ("files", ArgValue::Int(2)),
                    ("count", ArgValue::Int(42)),
                    ("reason", ArgValue::Str("")),
                ],
            )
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
                from_ime: false,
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
