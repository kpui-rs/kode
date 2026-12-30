// @author kongweiguang
#![deny(unsafe_code)]

//! Small, aligned Settings pages backed by the same editable snapshot.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::schema::SettingsPageId;
use super::widgets::{active_search_query, emit_empty_search_state, section_card};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::settings_draft as draft_actions;

/// Keeps page routing exhaustive so navigation and the form canvas cannot diverge.
pub(super) fn emit_with_scroll(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
    scroll_row: usize,
) {
    let query = active_search_query(context);
    if !query.trim().is_empty()
        && page != SettingsPageId::Plugins
        && !page.matches(query)
        && (page != SettingsPageId::KeymapOverview || !keymap_matches(context, query))
    {
        emit_empty_search_state(writer, context, node, page, query);
        return;
    }
    match page {
        SettingsPageId::AppearanceGeneral => {
            super::pages_appearance::appearance(writer, context, node, scroll_row);
        }
        SettingsPageId::KeymapOverview => keymap(writer, context, node, scroll_row),
        SettingsPageId::EditorGeneral => super::pages_editor::editor_general(writer, context, node),
        SettingsPageId::EditorFontTabs => super::pages_editor::editor_font(writer, context, node),
        SettingsPageId::EditorFormatting => {
            super::pages_formatting::emit_live(writer, context, node);
        }
        SettingsPageId::Plugins => super::pages_services_idea::plugins(writer, context, node),
        SettingsPageId::VersionControlGit => super::pages_services_idea::git(writer, context, node),
        SettingsPageId::LanguagesLsp => super::pages_lsp::emit_live(writer, context, node),
        SettingsPageId::ToolsTerminal => {
            super::pages_services_idea::terminal(writer, context, node);
        }
        SettingsPageId::ToolsPluginsAbout => {
            super::pages_services_idea::plugins_about(writer, context, node);
        }
    }
}

/// Exposes only the optional status items that the existing status bar can actually hide.
pub(super) fn statusbar_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    settings: &crate::workbench_app::shell_state::SettingsState,
) {
    let action = context.routes.settings_h3.bind(
        crate::workbench_app::messages::settings_h3::settings_draft::TOGGLE_STATUSBAR,
    );
    super::widgets::checkbox_row(
        writer,
        context,
        node.child(16),
        &tr("settings-statusbar-title"),
        Some(&tr("settings-statusbar-desc")),
        settings.statusbar_visibility.hidden_bits() == 0,
        action,
    );
}

/// Resolves the pending locale separately from the process-wide applied locale.
pub(super) fn draft_locale(settings: &crate::workbench_app::shell_state::SettingsState) -> String {
    kode_core::workbench::JsoncParser
        .parse(&settings.jsonc_source)
        .ok()
        .and_then(|root| {
            root.get("workbench.locale")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| match crate::workbench_app::i18n::app_locale() {
            kode_core::i18n::LocaleId::ZhCn => "zh-CN".to_owned(),
            _ => "en-US".to_owned(),
        })
}

const KEYMAP_ROWS: [(&str, &str); 7] = [
    ("common-settings-sc-everywhere", "search.everywhere"),
    ("common-settings-sc-actions", "quickopen.actions"),
    ("common-settings-sc-files", "quickopen.files"),
    ("common-settings-sc-settings", "view.settings"),
    ("common-settings-sc-close-tab", "file.close_tab"),
    ("common-settings-sc-docks", "view.toggle_left_dock"),
    ("cmd-git-log", "git.log"),
];

/// Returns the total visible shortcut rows (core recordable + remaining preset bindings).
pub(super) fn visible_keymap_row_count(context: &RenderContext<'_>) -> usize {
    let query = active_keymap_query(context);
    let matches_core = keymap_matches(context, &query);
    let show_all_when_page_matches = !matches_core && SettingsPageId::KeymapOverview.matches(&query);
    let keymap = draft_keymap(context);
    let core_count = KEYMAP_ROWS
        .iter()
        .filter(|(label_key, command)| {
            let label = tr(label_key);
            let chord = effective_chord(context, command);
            query.is_empty()
                || shortcut_matches(&label, &chord, command, &query)
                || show_all_when_page_matches
        })
        .count();
    let extra_count = super::super::keymap_settings::extra_preset_bindings(
        keymap.preset,
        &keymap.overrides,
        &query,
        show_all_when_page_matches,
    )
    .len();
    core_count + extra_count
}

fn active_keymap_query(context: &RenderContext<'_>) -> String {
    let settings = &context.shell.settings;
    let inline = settings.keymap_filter.query.trim();
    if !inline.is_empty() {
        return inline.to_lowercase();
    }
    if settings.font_size_editing {
        String::new()
    } else {
        settings.search_query.trim().to_lowercase()
    }
}

/// Shows editable core shortcuts, live filter box, conflicts, and all preset bindings.
fn keymap(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, scroll_row: usize) {
    use super::super::keymap_settings::{
        KeymapSettingsRoutes, conflicts_for_preset, emit_conflict_summary, emit_preset_summary,
    };
    let query = active_keymap_query(context);
    let show_all = !keymap_matches(context, &query) && SettingsPageId::KeymapOverview.matches(&query);
    let km = draft_keymap(context);
    emit_preset_summary(
        writer,
        context,
        node.child(9),
        km.preset,
        km.overrides.len(),
        KeymapSettingsRoutes {
            select_preset: Some(context.routes.w10.select_keymap_preset),
            import_jetbrains: None,
            import_vscode: None,
            reset_overrides: Some(context.routes.w10.reset_keymap_overrides.bind(0)),
        },
    );
    emit_keymap_filter_bar(writer, context, node.child(7));
    let conflicts = conflicts_for_preset(km.preset, &km.overrides);
    emit_conflict_summary(
        writer,
        context,
        node.child(8),
        &conflicts,
        (!conflicts.is_empty()).then(|| context.routes.w10.reset_keymap_overrides.bind(0)),
    );
    emit_keymap_rows(writer, context, node, &km, (&query, show_all, scroll_row));
}

fn emit_keymap_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    km: &crate::workbench_app::picker::key_recorder::UserKeymapFile,
    filter: (&str, bool, usize),
) {
    use super::super::keymap_settings::{
        emit_recordable_shortcut_row, emit_recordable_shortcut_row_with_when, extra_preset_bindings,
    };
    let (query, show_all, skip) = filter;
    let extras = extra_preset_bindings(km.preset, &km.overrides, query, show_all);
    let mut visible_idx = 0_usize;
    section_card(writer, context, node.child(10), &tr("common-settings-sc-card"), |writer| {
        for (index, (label_key, command)) in KEYMAP_ROWS.into_iter().enumerate() {
            let label = tr(label_key);
            let chord = effective_chord(context, command);
            if query.is_empty() || shortcut_matches(&label, &chord, command, query) || show_all {
                if visible_idx >= skip {
                    let overridden = km.overrides.iter().any(|b| b.action_id == command);
                    let clear = overridden.then(|| {
                        context.routes.settings_h3.bind(draft_actions::CLEAR_KEYMAP_BINDING | index as u64)
                    });
                    emit_recordable_shortcut_row(
                        writer, context, node.child(20 + index as u64), &label, &chord, command,
                        context.routes.w10.open_key_recorder.bind(index as u64), clear,
                    );
                }
                visible_idx += 1;
            }
        }
        for row in extras {
            if visible_idx >= skip {
                let rec_idx = KEYMAP_ROWS.len() + row.stable_idx;
                let overridden = km.overrides.iter().any(|b| b.action_id == row.action_id);
                let clear = overridden.then(|| {
                    context.routes.settings_h3.bind(draft_actions::CLEAR_KEYMAP_BINDING | rec_idx as u64)
                });
                emit_recordable_shortcut_row_with_when(
                    writer, context, node.child(40 + row.stable_idx as u64),
                    &row.label, &row.chord, &row.action_id, row.when_hint.as_deref(),
                    context.routes.w10.open_key_recorder.bind(rec_idx as u64), clear,
                );
            }
            visible_idx += 1;
        }
        if visible_idx == 0 {
            writer.text_styled(
                node.child(90),
                context.styles.text.dim,
                &tr("settings-keymap-empty-matches"),
            );
        }
    });
}

/// Emits the isolated inline Keymap search/filter input with its own focus and UIA name.
fn emit_keymap_filter_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::emit::common::icon_button_a11y;
    use kpui::prelude::SemanticRole;
    let filter = &context.shell.settings.keymap_filter;
    let style = if filter.focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node, style);
    writer.on_click(super::route(context, draft_actions::FOCUS_KEYMAP_FILTER));
    writer.a11y(SemanticRole::TextBox, &tr("settings-keymap-filter-a11y"));
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.dim,
    );
    let placeholder = tr("settings-keymap-filter-placeholder");
    let visible = filter.query.as_str();
    let text_style = if visible.is_empty() {
        context.styles.text.dim
    } else if filter.select_all {
        context.styles.text.accent
    } else {
        context.styles.text.body
    };
    writer.text_styled(
        node.child(2),
        text_style,
        if visible.is_empty() {
            placeholder.as_str()
        } else {
            visible
        },
    );
    if !visible.is_empty() {
        // Push the clear affordance to the trailing inner edge of the filter input.
        crate::workbench_app::emit::common::spacer(writer, context, node.child(4));
        icon_button_a11y(
            writer,
            node.child(3),
            context.styles.shell.controls.header_icon_button,
            KodeIcon::Close,
            context.styles.text.dim,
            super::route(context, draft_actions::CLEAR_KEYMAP_FILTER),
            (SemanticRole::Button, &tr("settings-keymap-filter-clear")),
        );
    }
    writer.end();
}

/// Keeps tree filtering in sync with live keymap overrides, preset chords, and full preset list.
pub(super) fn keymap_matches(context: &RenderContext<'_>, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return false;
    }
    if KEYMAP_ROWS.iter().any(|(label, command)| {
        shortcut_matches(
            &tr(label),
            &effective_chord(context, command),
            command,
            &query,
        )
    }) {
        return true;
    }
    let keymap = draft_keymap(context);
    !super::super::keymap_settings::extra_preset_bindings(
        keymap.preset,
        &keymap.overrides,
        &query,
        false,
    )
    .is_empty()
}

/// Resolves the draft keymap so previews and conflicts match the editable controls.
fn draft_keymap(
    context: &RenderContext<'_>,
) -> crate::workbench_app::picker::key_recorder::UserKeymapFile {
    context.shell.settings.draft_session.as_ref().map_or_else(
        || crate::workbench_app::picker::key_recorder::UserKeymapFile {
            preset: context.shell.w6.keymap_preset,
            overrides: context.shell.w6.keymap_overrides.clone(),
        },
        |session| session.keymap_draft.clone(),
    )
}

/// Resolves a user override before falling back to the selected preset.
fn effective_chord(context: &RenderContext<'_>, command: &str) -> String {
    let keymap = draft_keymap(context);
    draft_actions::keymap::keymap_resolver::effective_chord_label(
        keymap.preset,
        &keymap.overrides,
        command,
    )
}

/// Matches the displayed shortcut label, effective/normalized chord, or stable command ID.
fn shortcut_matches(label: &str, chord: &str, command: &str, query: &str) -> bool {
    super::super::keymap_settings::shortcut_query_matches(label, chord, command, query)
}

/// Shares one crisp checkbox row across non-Plugin boolean controls.
pub(super) fn toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    labels: (&str, &str),
    value: bool,
    action: BoundAction,
) {
    super::widgets::checkbox_row(
        writer,
        context,
        node,
        &tr(labels.0),
        Some(&tr(labels.1)),
        value,
        action,
    );
}

#[cfg(test)]
mod w42_keymap_filter_tests {
    use std::collections::VecDeque;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kpui::platform::PlatformEvent;
    use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

    use super::super::schema::SettingsPageId;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::input::invalidation::{EventInvalidationExtras, classify_platform_invalidation};
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::impact::ImpactSnapshot;
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;
    use crate::workbench_app::regions::REGION_OVERLAY;

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    #[derive(Debug)]
    struct QueueHost(Size<Px>, VecDeque<PlatformEvent>);
    impl kpui::host::RuntimeHost for QueueHost {
        fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
        fn viewport(&self) -> Size<Px> { self.0 }
        fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
        fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> { Ok(self.1.pop_front()) }
        fn capabilities(&self) -> kpui::host::HostCapabilities {
            kpui::host::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
        }
    }
    impl crate::fixture::host::HitTestHostExt for QueueHost {}

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("kode-w42-kmf-{}-{}", std::process::id(), NEXT_ID.fetch_add(1, Ordering::Relaxed)));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap_or_else(|e| panic!("mkdir: {e}"));
            Self(p)
        }
    }
    impl Drop for TempDir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    fn slot_at<H: kpui::host::RuntimeHost + crate::fixture::host::HitTestHostExt>(
        session: &crate::fixture::WorkbenchSession<H>,
        key: NodeKey,
    ) -> Option<(usize, kpui::prelude::StyleId)> {
        session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[])
            .iter().enumerate().find(|(_, s)| s.key == key).map(|(i, s)| (i, s.style))
    }

    fn overlay_has_a11y<H: kpui::host::RuntimeHost + crate::fixture::host::HitTestHostExt>(
        session: &crate::fixture::WorkbenchSession<H>,
        needle: &str,
    ) -> bool {
        let len = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]).len();
        (0..len).any(|i| session.runtime.kernel().committed_a11y(session.scopes.overlay, i as u32).is_some_and(|(_, n)| n.contains(needle)))
    }

    #[test]
    fn keymap_filter_focus_a11y_invalidation_and_live_filtering_e2e() {
        let dir = TempDir::new();
        let card = NodeKey::from_str("kode/settings/card");
        let sidebar_box = card.child(2).child(1).child(100);
        let keymap_box = card.child(2).child(2).child(3).child(7);

        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
            &dir.0,
            WindowId::INVALID,
        ).unwrap_or_else(|e| panic!("runtime: {e}"));
        session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("{e}"));
        session.dispatch_message(WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64)).unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

        let (sb_idx, sb_unfocused) = slot_at(&session, sidebar_box).unwrap_or_else(|| panic!("sidebar missing"));
        let (km_idx, km_unfocused) = slot_at(&session, keymap_box).unwrap_or_else(|| panic!("keymap filter missing"));
        let sb_a11y = session.runtime.kernel().committed_a11y(session.scopes.overlay, sb_idx as u32);
        let km_a11y = session.runtime.kernel().committed_a11y(session.scopes.overlay, km_idx as u32);
        assert!(matches!(sb_a11y, Some((SemanticRole::TextBox, "Search settings" | "搜索设置"))), "unexpected sidebar a11y: {sb_a11y:?}");
        assert!(matches!(km_a11y, Some((SemanticRole::TextBox, "Filter actions or shortcuts" | "筛选操作或快捷键"))), "unexpected keymap a11y: {km_a11y:?}");
        assert_ne!(sb_a11y, km_a11y);

        // Click Keymap filter -> ONLY Keymap filter shows focused style.
        session.activate_in(session.scopes.overlay, km_idx).unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(slot_at(&session, sidebar_box).map(|x| x.1), Some(sb_unfocused));
        assert_ne!(slot_at(&session, keymap_box).map(|x| x.1), Some(km_unfocused));

        // TextInput("Shift+Alt+F") invalidates REGION_OVERLAY and routes strictly into keymap_filter.
        let text_ev = PlatformEvent::TextInput { window: WindowId::INVALID, text: "Shift+Alt+F".to_owned(), from_ime: false };
        let mut st = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
        let before = ImpactSnapshot::capture(&st);
        assert!(handle_platform_event(&mut st, &text_ev));
        let inv = classify_platform_invalidation(&text_ev, &before, &ImpactSnapshot::capture(&st), EventInvalidationExtras { rebuild: true, ..Default::default() });
        assert!(inv.work_for(REGION_OVERLAY).is_some(), "typing must invalidate REGION_OVERLAY");
        assert_eq!(st.shell.settings.keymap_filter.query, "Shift+Alt+F");
        assert!(st.shell.settings.search_query.is_empty());

        // Click sidebar Search settings -> focus ring moves exclusively back to sidebar.
        let (sb_idx2, _) = slot_at(&session, sidebar_box).unwrap_or_else(|| panic!("sidebar missing"));
        session.activate_in(session.scopes.overlay, sb_idx2).unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(slot_at(&session, sidebar_box).map(|x| x.1), Some(sb_unfocused));
        assert_eq!(slot_at(&session, keymap_box).map(|x| x.1), Some(km_unfocused));

        // Full AppRuntime + EventCtx path: open Settings -> Keymap -> focus filter -> type "Shift+Alt+F" -> verify Format Document rendered.
        let events = VecDeque::from([
            text_ev,
            PlatformEvent::WindowDestroyed { window: WindowId::INVALID },
        ]);
        let mut q = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            QueueHost(Size::new(Px(1440.0), Px(900.0)), events),
            &dir.0,
            WindowId::INVALID,
        ).unwrap_or_else(|e| panic!("q runtime: {e}"));
        q.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("{e}"));
        q.dispatch_message(WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64)).unwrap_or_else(|e| panic!("{e}"));
        q.dispatch_message(WorkbenchMsg::SettingsH3(actions::FOCUS_KEYMAP_FILTER)).unwrap_or_else(|e| panic!("{e}"));
        q.runtime.run_until_close().unwrap_or_else(|e| panic!("run_until_close: {e}"));
        q.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        let q_state = &q.runtime.state().unwrap_or_else(|e| panic!("{e}")).0;
        assert_eq!(q_state.shell.settings.keymap_filter.query, "Shift+Alt+F");
        assert!(q_state.shell.settings.search_query.is_empty());
        assert!(slot_at(&q, keymap_box.child(3)).is_some(), "keymap clear button must appear");
        assert!(slot_at(&q, sidebar_box.child(3)).is_none(), "sidebar clear button must stay hidden");
        assert!(overlay_has_a11y(&q, "editor.formatDocument"), "Format Document must match Shift+Alt+F");
        assert!(!overlay_has_a11y(&q, "search.everywhere"), "unrelated rows must be filtered out");
        let empty_key = card.child(2).child(2).child(3).child(90);
        assert!(slot_at(&q, empty_key).is_none(), "empty state must stay hidden when matches exist");
        let mut q2 = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::new(), QueueHost(Size::new(Px(1440.0), Px(900.0)), VecDeque::from([PlatformEvent::TextInput { window: WindowId::INVALID, text: "zzzz".to_owned(), from_ime: false }, PlatformEvent::WindowDestroyed { window: WindowId::INVALID }])), &dir.0, WindowId::INVALID).unwrap_or_else(|e| panic!("{e}"));
        for m in [WorkbenchMsg::ToggleSettings, WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | SettingsPageId::KeymapOverview as u64), WorkbenchMsg::SettingsH3(actions::FOCUS_KEYMAP_FILTER)] { q2.dispatch_message(m).unwrap_or_else(|e| panic!("{e}")); }
        q2.runtime.run_until_close().unwrap_or_else(|e| panic!("{e}"));
        q2.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        assert!(slot_at(&q2, empty_key).is_some(), "empty state must render when zero shortcuts match");
    }
}
