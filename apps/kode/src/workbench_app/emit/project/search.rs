// @author kongweiguang

//! Controller-backed global Search panel with option toggles and openable hit rows.

use kpui::prelude::{IconId, SlotWriter};

use super::super::common::{RenderContext, command_action, key, text_button};
use crate::search_panel::SearchPanelState as PanelState;
use crate::workbench_app::messages::Command;

/// Emits the query field, exact option toggles, and bounded live hit list.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/search");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusSearch));
        writer.icon(node.child(2), IconId::Search, context.styles.text.muted);
        if context.shell.search_query.is_empty() {
            writer.text_static(node.child(3), context.styles.text.dim, "在项目中搜索…");
        } else {
            writer.text_styled(
                node.child(3),
                context.styles.text.body,
                &context.shell.search_query,
            );
        }
        writer.end();
        writer.container(
            node.child(4),
            context.styles.shell.frame.fit_row,
            |writer| {
                option(
                    writer,
                    context,
                    node.child(5),
                    "Aa",
                    context.shell.search_case_sensitive,
                    Command::ToggleSearchCase,
                );
                option(
                    writer,
                    context,
                    node.child(6),
                    "\\b",
                    context.shell.search_whole_word,
                    Command::ToggleSearchWholeWord,
                );
                option(
                    writer,
                    context,
                    node.child(7),
                    ".*",
                    context.shell.search_regex,
                    Command::ToggleSearchRegex,
                );
            },
        );
        writer.text_styled(node.child(8), context.styles.text.dim, &metadata(context));
        emit_hits(writer, context, node);
    });
}

/// Emits only the viewport-bounded search hits plus a slim scrollbar thumb when overflowing.
fn emit_hits(writer: &mut SlotWriter, context: &RenderContext<'_>, node: kpui::prelude::NodeKey) {
    let visible_rows = crate::workbench_app::shell_state::side_dock_visible_rows(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        110.0,
        24.0,
    );
    let vp = crate::workbench_app::shell_state::ListViewport::new(
        context.shell.w6.scroll.search,
        visible_rows,
        2,
        context.view.search.hits.len(),
    );
    let range = vp.visible_range();
    let has_scroll = vp.scrollbar_thumb(visible_rows as f32 * 24.0).is_some();
    for (slot, hit) in context.view.search.hits[range].iter().enumerate() {
        let row_node = node.child(20 + slot as u64);
        let raw_label = format!(
            "{}:{}:{}  {}",
            hit.path, hit.line, hit.column, hit.matched_text
        );
        let label = truncate_search_label(&raw_label, 48);
        writer.begin_container(row_node, context.styles.shell.dock.tree_row);
        writer.on_click(
            context
                .routes
                .open_location
                .bind(context.intern_location(&hit.path, hit.line, hit.column)),
        );
        writer.icon(row_node.child(1), IconId::File, context.styles.text.muted);
        writer.text_styled(row_node.child(2), context.styles.text.muted, &label);
        writer.end();
    }
    if has_scroll {
        writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
        writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
        writer.end();
        writer.end();
    }
}

/// Emits one search option with independent active styling and a real command binding.
fn option(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    label: &str,
    active: bool,
    command: Command,
) {
    let style = context.styles.shell.controls.button_for(label, active);
    let foreground = if active {
        context.styles.text.white
    } else {
        context.styles.text.muted
    };
    text_button(
        writer,
        node,
        style,
        label,
        foreground,
        command_action(context, command),
    );
}

/// Formats only bounded search lifecycle metadata, keeping total hits independent of the slice.
fn metadata(context: &RenderContext<'_>) -> String {
    format_metadata(
        context.view.search.state,
        context.view.search.total_hits,
        context.view.search.files_scanned,
        context.view.search.truncated,
    )
}

fn format_metadata(
    state: PanelState,
    total_hits: usize,
    files_scanned: usize,
    truncated: bool,
) -> String {
    match state {
        PanelState::Closed => "就绪".to_string(),
        PanelState::Searching => "搜索中…".to_string(),
        PanelState::Complete => format!(
            "{total_hits} 条匹配 · {files_scanned} 个文件{}",
            if truncated { " · 已截断" } else { "" }
        ),
    }
}

/// Truncates a single-line search hit preview cleanly at a Unicode character boundary.
fn truncate_search_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

#[cfg(test)]
mod repro_tests {
    use std::time::{Duration, Instant};

    use kode_core::WorkbenchSettings;
    use kpui::platform::PlatformEvent;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    use super::{PanelState, format_metadata};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::search_panel::SearchPanelState;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::shell_state::{ActiveInput, PanelId, SettingsState};

    #[test]
    fn formats_localized_search_metadata() {
        assert_eq!(format_metadata(PanelState::Closed, 0, 0, false), "就绪");
        assert_eq!(
            format_metadata(PanelState::Searching, 0, 0, false),
            "搜索中…"
        );
        assert_eq!(
            format_metadata(PanelState::Complete, 1234, 42, true),
            "1234 条匹配 · 42 个文件 · 已截断"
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
