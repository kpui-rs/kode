// @author kongweiguang
#![deny(unsafe_code)]

//! Editor settings pages share the same in-memory draft.

use kpui::prelude::{NodeKey, SlotWriter};

use super::pages_idea::toggle;
use super::widgets::{self, form_row, section_card, segmented_selector};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

const EDITOR_GENERAL_ROWS: [(&str, &str, &str); 5] = [
    ("common-settings-wrap-title", "common-settings-wrap-desc", "editor.wordWrap"),
    ("common-settings-autosave-title", "common-settings-autosave-desc", "files.autoSave"),
    ("common-settings-linenum-title", "common-settings-linenum-desc", "editor.lineNumbers"),
    ("settings-whitespace-title", "settings-whitespace-desc", "editor.renderWhitespace"),
    ("settings-cursor-style-title", "settings-cursor-style-desc", "editor.cursorStyle"),
];

const EDITOR_FONT_ROWS: [(&str, &str, &str); 3] = [
    ("common-settings-fontsize-title", "common-settings-fontsize-desc", "editor.fontSize"),
    ("common-settings-tabsize-title", "common-settings-tabsize-desc", "editor.tabSize"),
    ("settings-font-family-title", "settings-font-family-desc", "editor.fontFamily"),
];

/// Groups everyday editor switches without changing the running editor before Apply.
pub(super) fn editor_general(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    let filter = widgets::should_filter_page_rows(context, &EDITOR_GENERAL_ROWS);
    let show = |idx: usize| {
        let (t, d, k) = EDITOR_GENERAL_ROWS[idx];
        widgets::row_visible(context, filter, t, d, k)
    };
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-editor-general"),
        |writer| {
            if show(0) {
                toggle(
                    writer,
                    context,
                    node.child(11),
                    ("common-settings-wrap-title", "common-settings-wrap-desc"),
                    s.word_wrap,
                    command_action(context, Command::SettingsToggleWordWrap),
                );
            }
            if show(1) {
                toggle(
                    writer,
                    context,
                    node.child(12),
                    (
                        "common-settings-autosave-title",
                        "common-settings-autosave-desc",
                    ),
                    s.auto_save,
                    command_action(context, Command::SettingsToggleAutoSave),
                );
            }
            if show(2) {
                toggle(
                    writer,
                    context,
                    node.child(13),
                    (
                        "common-settings-linenum-title",
                        "common-settings-linenum-desc",
                    ),
                    s.line_numbers,
                    command_action(context, Command::SettingsToggleLineNumbers),
                );
            }
            if show(3) {
                whitespace_row(writer, context, node, &s.v5.render_whitespace);
            }
            if show(4) {
                cursor_style_row(writer, context, node, &s.v5.cursor_style);
            }
        },
    );
}

fn whitespace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    render_whitespace: &str,
) {
    form_row(
        writer,
        context,
        node.child(14),
        &tr("settings-whitespace-title"),
        Some(&tr("settings-whitespace-desc")),
        |writer| {
            let none_lbl = tr("settings-whitespace-none");
            let sel_lbl = tr("settings-whitespace-selection");
            let all_lbl = tr("settings-whitespace-all");
            let options = [
                (
                    none_lbl.as_str(),
                    render_whitespace == "none",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(0)),
                ),
                (
                    sel_lbl.as_str(),
                    render_whitespace == "selection",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(1)),
                ),
                (
                    all_lbl.as_str(),
                    render_whitespace == "all",
                    widgets::h3_action(context, SettingsH3Action::SetRenderWhitespace(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(15), &options);
        },
    );
}

fn cursor_style_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    cursor_style: &str,
) {
    form_row(
        writer,
        context,
        node.child(16),
        &tr("settings-cursor-style-title"),
        Some(&tr("settings-cursor-style-desc")),
        |writer| {
            let line_lbl = tr("settings-cursor-style-line");
            let block_lbl = tr("settings-cursor-style-block");
            let under_lbl = tr("settings-cursor-style-underline");
            let options = [
                (
                    line_lbl.as_str(),
                    cursor_style == "line",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(0)),
                ),
                (
                    block_lbl.as_str(),
                    cursor_style == "block",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(1)),
                ),
                (
                    under_lbl.as_str(),
                    cursor_style == "underline",
                    widgets::h3_action(context, SettingsH3Action::SetCursorStyle(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(17), &options);
        },
    );
}

/// Places the numeric font control and tab size selector on consistently aligned rows.
pub(super) fn editor_font(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = context.shell.settings.settings_view();
    let filter = widgets::should_filter_page_rows(context, &EDITOR_FONT_ROWS);
    let show = |idx: usize| {
        let (t, d, k) = EDITOR_FONT_ROWS[idx];
        widgets::row_visible(context, filter, t, d, k)
    };
    section_card(
        writer,
        context,
        node.child(10),
        &tr("settings-page-font-tabs"),
        |writer| {
            if show(0) {
                form_row(
                    writer,
                    context,
                    node.child(11),
                    &tr("common-settings-fontsize-title"),
                    Some(&tr("common-settings-fontsize-desc")),
                    |writer| {
                        super::numeric_field::emit_font_size_field(writer, context, node.child(12));
                    },
                );
            }
            if show(1) {
                form_row(
                    writer,
                    context,
                    node.child(13),
                    &tr("common-settings-tabsize-title"),
                    Some(&tr("common-settings-tabsize-desc")),
                    |writer| {
                        let options = [
                            (
                                "2",
                                s.tab_size == 2,
                                command_action(context, Command::SettingsTabSize2),
                            ),
                            (
                                "4",
                                s.tab_size == 4,
                                command_action(context, Command::SettingsTabSize4),
                            ),
                            (
                                "8",
                                s.tab_size == 8,
                                command_action(context, Command::SettingsTabSize8),
                            ),
                        ];
                        segmented_selector(writer, context, node.child(14), &options);
                    },
                );
            }
            if show(2) {
                super::font_family::emit_font_family_row(writer, context, node.child(15));
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::super::schema::SettingsPageId;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;
    use crate::workbench_app::shell_state::SettingsState;
    use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};
    use kpui::runtime::{CommittedFrameInput, DerivedFrameSnapshot, FramePipeline};
    use kpui::types::ScaleFactor;

    const AUDITED_PAGES: [SettingsPageId; 6] = [
        SettingsPageId::EditorGeneral,
        SettingsPageId::EditorFontTabs,
        SettingsPageId::EditorFormatting,
        SettingsPageId::VersionControlGit,
        SettingsPageId::LanguagesLsp,
        SettingsPageId::ToolsTerminal,
    ];

    fn snapshot_page(
        session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
        viewport: Size<Px>,
        page: SettingsPageId,
    ) -> DerivedFrameSnapshot {
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(
                actions::SELECT_PAGE | page as u64,
            ))
            .unwrap_or_else(|e| panic!("select {page:?}: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild {page:?}: {e}"));
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let scopes = session.scopes.all();
        let palette = {
            let c = state.0.controller.borrow();
            crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
        };
        let input = CommittedFrameInput::new(
            session.runtime.kernel(),
            &scopes,
            session.runtime.style_table(),
            &palette,
            viewport,
            ScaleFactor::STANDARD_1X,
        );
        FramePipeline::default()
            .project_snapshot(&input)
            .unwrap_or_else(|e| panic!("snapshot {page:?}: {e}"))
    }

    fn bounds_map(
        snapshot: &DerivedFrameSnapshot,
        kernel: &kpui::kernel::Kernel,
        scope: kpui::types::ScopeId,
    ) -> std::collections::HashMap<NodeKey, kpui::types::Rect<kpui::types::DevicePx>> {
        let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
        let mut map = std::collections::HashMap::with_capacity(slots.len());
        for (idx, slot) in slots.iter().enumerate() {
            if let Some(id) = kernel.committed_scope_node_id(scope, idx)
                && let Some((_, rect)) = snapshot.snapped_bounds().iter().find(|(nid, _)| *nid == id)
            {
                map.insert(slot.key, *rect);
            }
        }
        map
    }

    type RectMap = std::collections::HashMap<NodeKey, kpui::types::Rect<kpui::types::DevicePx>>;

    fn assert_no_content_overflow(
        page: SettingsPageId,
        map: &RectMap,
        body_key: NodeKey,
        pane_left: i32,
        pane_right: i32,
    ) {
        let scroll_track = body_key.child(super::super::scroll::SCROLL_TRACK_STEP);
        let overflows: Vec<String> = map
            .iter()
            .filter(|(k, r)| {
                r.origin.x.0 >= pane_left
                    && **k != scroll_track
                    && **k != scroll_track.child(1)
                    && **k != scroll_track.child(2)
                    && r.origin.x.0 + r.size.width.0 > pane_right + 1
            })
            .map(|(k, r)| format!("{page:?} {k:?} right={} > {pane_right}", r.origin.x.0 + r.size.width.0))
            .collect();
        assert!(overflows.is_empty(), "overflows:\n{}", overflows.join("\n"));
    }

    fn assert_page_alignment(page: SettingsPageId, map: &RectMap, body_key: NodeKey) {
        let same_x = |a: NodeKey, b: NodeKey, label: &str| {
            let (Some(ra), Some(rb)) = (map.get(&a), map.get(&b)) else { return };
            assert!((ra.origin.x.0 - rb.origin.x.0).abs() <= 1, "{page:?} {label}: {} vs {}", ra.origin.x.0, rb.origin.x.0);
        };
        match page {
            SettingsPageId::EditorGeneral => same_x(body_key.child(15), body_key.child(17), "selectors"),
            SettingsPageId::EditorFontTabs => same_x(body_key.child(12), body_key.child(14), "font/tab"),
            SettingsPageId::ToolsTerminal => same_x(body_key.child(12), body_key.child(14), "terminal"),
            SettingsPageId::EditorFormatting => {
                same_x(body_key.child(21).child(3), body_key.child(100).child(5), "fmt status");
                same_x(body_key.child(21).child(4), body_key.child(100).child(7), "fmt action");
            }
            SettingsPageId::LanguagesLsp => {
                if let Some(summary) = map.get(&body_key.child(12)) {
                    assert!(summary.size.height.0 >= 28 || summary.size.height.0 == 0);
                }
                same_x(body_key.child(21).child(3), body_key.child(100).child(5), "lsp status");
                same_x(body_key.child(21).child(4), body_key.child(100).child(8), "lsp action");
                if let Some(sw) = map.get(&body_key.child(100).child(7)) {
                    assert_eq!(sw.size.width.0, 36, "LSP switch column must reserve 36px");
                }
            }
            _ => {}
        }
    }

    #[test]
    fn audited_settings_subpages_stay_within_content_column_and_align_controls() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w42-settings-audit-{}-{nonce}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let settings_path = dir.join("settings.jsonc");
        let _ = std::fs::write(&settings_path, "{}\n");
        let settings = SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}"));
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            settings,
            HeadlessHost::new(viewport),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime: {e}"));
        session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("{e}"));
        let right_pane_key = NodeKey::from_str("kode/settings/card").child(2).child(2);
        let body_key = right_pane_key.child(3);
        let scope = session.scopes.overlay;
        for page in AUDITED_PAGES {
            let snapshot = snapshot_page(&mut session, viewport, page);
            let map = bounds_map(&snapshot, session.runtime.kernel(), scope);
            let pane_rect = map.get(&right_pane_key).unwrap_or_else(|| panic!("{page:?} missing right_pane"));
            assert!(map.contains_key(&body_key.child(10)), "{page:?} missing primary section card");
            assert_no_content_overflow(page, &map, body_key, pane_rect.origin.x.0, pane_rect.origin.x.0 + pane_rect.size.width.0);
            assert_page_alignment(page, &map, body_key);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
