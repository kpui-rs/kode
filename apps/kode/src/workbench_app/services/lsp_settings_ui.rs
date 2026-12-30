// @author kongweiguang
#![deny(unsafe_code)]

//! Tests `emit/overlays/settings/{pages_lsp,pages_formatting}.rs` via a real `SlotWriter`.

#[cfg(test)]
use crate::workbench_app::emit::overlays::settings::{pages_formatting, pages_lsp};

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use kode_lsp::{
        FormatterCatalogEntry, FormatterStatus, LspCatalogEntry, LspInstallState,
    };
    use kpui::prelude::{
        AppSetup, Application, HeadlessHost, NodeKey, Px, ReduceError, Size, SlotWriter, Tx,
        ValueState, WindowId,
    };
    use kpui::runtime::AppRuntime;
    use kpui::types::ScopeId;

    use super::{pages_formatting, pages_lsp};
    use crate::workbench_app::chrome::{self, ThemeStyleSets};
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::emit::common::RenderContext;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
    use crate::workbench_app::model::WorkbenchView;
    use crate::workbench_app::services::format_service::FormatServiceSnapshot;
    use crate::workbench_app::services::lsp_manager::{
        ActiveInstallSnapshot, LspManagerSnapshot,
    };
    use crate::workbench_app::shell_state::{DrawerMode, SettingsState};

    #[derive(Debug)]
    struct LspPagesHarness {
        controller: Rc<RefCell<KodeWorkbench>>,
        styles: Option<ThemeStyleSets>,
        emitted_lsp_text: Rc<RefCell<Vec<String>>>,
        emitted_fmt_text: Rc<RefCell<Vec<String>>>,
    }

    impl Application for LspPagesHarness {
        type State = ValueState<WorkbenchState>;
        type Message = WorkbenchMsg;
        type Routes = WorkbenchRoutes;

        fn initial_state(&self) -> Self::State {
            ValueState(WorkbenchState::new(
                Rc::clone(&self.controller),
                WindowId::INVALID,
            ))
        }

        fn register(
            &mut self,
            setup: &mut AppSetup<'_, Self::State, Self::Message>,
        ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
            self.styles = Some(chrome::register_styles(setup, Px(13.0))?);
            WorkbenchRoutes::register(setup)
        }

        fn emit(
            &self,
            state: &Self::State,
            routes: &Self::Routes,
            _scope: ScopeId,
            writer: &mut SlotWriter,
        ) {
            let Some(sets) = self.styles.as_ref() else {
                return;
            };
            let styles = sets.get_preset_with_ui_font(
                crate::theme::KodeThemeId::KodeDark,
                state.0.shell.settings.v5.ui_font_size,
            );
            let editor_font_tier = sets.editor_font_tier_preset(
                crate::theme::KodeThemeId::KodeDark,
                state.0.shell.settings.font_size,
            );
            let ctx = RenderContext {
                styles: &styles,
                editor_font_tier,
                routes,
                view: &WorkbenchView::empty_adapter(),
                shell: &state.0.shell,
                paths: state.0.paths.as_ref(),
                viewport: Size::new(Px(1280.0), Px(820.0)),
                drawer: DrawerMode::Hidden,
                diff_toolbar: false,
                left_visible: false,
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

            // Emit default drop-in wrappers first to prove they render cleanly.
            pages_lsp::emit_lsp_page_default(writer, &ctx, NodeKey::from_str("test/lsp/default"));
            pages_formatting::emit_formatting_page_default(
                writer,
                &ctx,
                NodeKey::from_str("test/fmt/default"),
            );

            let (lsp_text, fmt_text) = capture_full_views(&ctx);
            self.emitted_lsp_text.borrow_mut().push(lsp_text);
            self.emitted_fmt_text.borrow_mut().push(fmt_text);
        }

        fn reducer() -> fn(&mut Self::State, Self::Message, &mut Tx) -> Result<(), ReduceError> {
            |_, _, _| Ok(())
        }
    }

    fn capture_full_views(ctx: &RenderContext<'_>) -> (String, String) {
        let mut lsp_writer = SlotWriter::new();
        let lsp_snap = sample_lsp_snapshot();
        let lsp_view = pages_lsp::LspPageView {
            master_enabled: true,
            status_label: "Disabled",
            snapshot: &lsp_snap,
        };
        pages_lsp::emit_lsp_page(
            &mut lsp_writer,
            ctx,
            NodeKey::from_str("test/lsp/full"),
            &lsp_view,
            &pages_lsp::LspPageCallbacks::default(),
        );
        let lsp_chunk = lsp_writer.finish().unwrap_or_else(|e| panic!("lsp chunk: {e:?}"));
        let lsp_a11y = collect_a11y_entries(&lsp_chunk);
        assert!(
            lsp_a11y.iter().any(|(role, name, val)| {
                *role == kpui::prelude::SemanticRole::StatusBar
                    && name == "LSP master status"
                    && val == "1 running"
            }),
            "expected live master LSP status StatusBar a11y entry, got {lsp_a11y:?}"
        );
        assert!(
            lsp_a11y.iter().any(|(role, name, val)| {
                *role == kpui::prelude::SemanticRole::StatusBar
                    && name.contains("status")
                    && val == "Running"
            }),
            "expected Running StatusBadge a11y entry, got {lsp_a11y:?}"
        );
        assert!(
            lsp_a11y.iter().any(|(role, name, _)| {
                *role == kpui::prelude::SemanticRole::Region
                    && name.contains("Language")
            }),
            "expected SettingsRow Region a11y entry on LSP page, got {lsp_a11y:?}"
        );

        let mut fmt_writer = SlotWriter::new();
        let fmt_snap = sample_fmt_snapshot();
        let fmt_view = pages_formatting::FormattingPageView {
            snapshot: &fmt_snap,
        };
        pages_formatting::emit_formatting_page(
            &mut fmt_writer,
            ctx,
            NodeKey::from_str("test/fmt/full"),
            &fmt_view,
            &pages_formatting::FormattingPageCallbacks::default(),
        );
        let fmt_chunk = fmt_writer.finish().unwrap_or_else(|e| panic!("fmt chunk: {e:?}"));
        let fmt_a11y = collect_a11y_entries(&fmt_chunk);
        assert!(
            fmt_a11y.iter().any(|(role, name, val)| {
                *role == kpui::prelude::SemanticRole::StatusBar
                    && name.contains("status")
                    && val == "Installed"
            }),
            "expected Installed formatter StatusBadge a11y entry, got {fmt_a11y:?}"
        );
        assert_find_modal_textbox_a11y(ctx);
        (extract_chunk_text(&lsp_chunk), extract_chunk_text(&fmt_chunk))
    }

    fn collect_a11y_entries(chunk: &kpui::kernel::StagedChunk) -> Vec<(kpui::prelude::SemanticRole, String, String)> {
        let mut out = Vec::new();
        for idx in 0..chunk.slots().len() as u32 {
            if let Some((role, name, value, _)) = chunk.payloads().a11y_meta_for_slot(idx) {
                out.push((role, name.to_owned(), value.unwrap_or("").to_owned()));
            }
        }
        out
    }

    fn assert_find_modal_textbox_a11y(ctx: &RenderContext<'_>) {
        use crate::workbench_app::emit::overlays::find_in_files_dialog::{
            FindDialogActions, FindInFilesDialogState, emit,
        };
        let mut writer = SlotWriter::for_registry(ctx.routes.command.bind(0).registry_id());
        let state = FindInFilesDialogState {
            open: true,
            replace_mode: false,
            query: "alpha",
            selected_index: 0,
            hits: &[],
            view_state: &ctx.shell.w6.search_view,
            requested_size: (760.0, 560.0),
            regex_error: None,
            results_stale: false,
            replace_enabled: false,
            preview_context: None,
        };
        emit(&mut writer, ctx, &state, FindDialogActions::default());
        let chunk = writer.finish().unwrap_or_else(|e| panic!("find chunk: {e:?}"));
        let a11y = collect_a11y_entries(&chunk);
        assert!(
            a11y.iter().any(|(role, name, val)| {
                *role == kpui::prelude::SemanticRole::TextBox
                    && name == "Find in Files query"
                    && val == "alpha"
            }),
            "expected Find in Files query TextBox a11y entry, got {a11y:?}"
        );
    }

    fn extract_chunk_text(chunk: &kpui::kernel::StagedChunk) -> String {
        let payloads = chunk.payloads();
        let mut out = String::new();
        for slot in chunk.slots() {
            if let Some(text) = payloads.get_text(slot.payload) {
                out.push_str(text);
                out.push('\n');
            }
        }
        out
    }

    fn sample_lsp_snapshot() -> LspManagerSnapshot {
        let mut entries: Vec<LspCatalogEntry> = kode_lsp::probe_catalog(
            None,
            None,
            true,
            &["gopls".to_owned()],
            &std::collections::BTreeSet::new(),
        )
        .into_iter()
        .filter(|entry| kode_lsp::PRIMARY_LSP_SERVERS.contains(&entry.server_name))
        .collect();
        for entry in &mut entries {
            if entry.server_name == "rust-analyzer" {
                entry.state = LspInstallState::Installing;
            } else if entry.server_name == "clangd" {
                entry.state = LspInstallState::Installed(PathBuf::from(r"\\?\C:\tools\clangd.exe"));
            } else if entry.server_name == "jdtls" {
                entry.state = LspInstallState::Error("missing JDK".to_owned());
            }
        }
        LspManagerSnapshot {
            entries,
            resolved_paths: Vec::new(),
            probing: false,
            active_install: Some(ActiveInstallSnapshot {
                target: "rust-analyzer".to_owned(),
                command: "rustup component add rust-analyzer".to_owned(),
                running: true,
                recent_lines: vec!["info: downloading component".to_owned()],
                error: None,
            }),
            last_message: None,
        }
    }

    fn sample_fmt_snapshot() -> FormatServiceSnapshot {
        let mut entries: Vec<FormatterCatalogEntry> = kode_lsp::probe_formatters(None, None);
        if let Some(rustfmt) = entries.iter_mut().find(|f| f.formatter_id == "rustfmt") {
            rustfmt.status =
                FormatterStatus::Installed(PathBuf::from(r"\\?\C:\Users\dev\.cargo\bin\rustfmt.exe"));
        }
        FormatServiceSnapshot {
            entries,
            probing: false,
            format_on_save: true,
            installing_id: Some("prettier".to_owned()),
            last_message: None,
        }
    }

    #[test]
    fn settings_lsp_and_formatting_pages_emit_all_rows_via_slot_writer() {
        let defaults = SettingsState::default();
        assert!(!defaults.lsp_enabled, "LSP must default to OFF");

        let dir = std::env::temp_dir().join(format!(
            "kode-lsp-emit-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let controller = Rc::new(RefCell::new(KodeWorkbench::new(&dir).unwrap()));
        let emitted_lsp_text = Rc::new(RefCell::new(Vec::new()));
        let emitted_fmt_text = Rc::new(RefCell::new(Vec::new()));
        let harness = LspPagesHarness {
            controller,
            styles: None,
            emitted_lsp_text: Rc::clone(&emitted_lsp_text),
            emitted_fmt_text: Rc::clone(&emitted_fmt_text),
        };
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let mut runtime = AppRuntime::new(harness, host)
            .unwrap_or_else(|e| panic!("mount failed: {e:?}"));
        let _ = runtime
            .create_scope()
            .unwrap_or_else(|e| panic!("create_scope failed: {e:?}"));
        let _ = runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild_frame failed: {e:?}"));

        let lsp_out = emitted_lsp_text.borrow().join("\n");
        for expected in [
            "rust-analyzer",
            "typescript-language-server",
            "pyright",
            "gopls",
            "clangd",
            "jdtls",
            "vscode-json-language-server",
            "yaml-language-server",
            "lua-language-server",
            "info: downloading component",
        ] {
            assert!(
                lsp_out.contains(expected),
                "missing '{expected}' in emitted LSP page"
            );
        }

        assert!(
            !lsp_out.contains(r"\\?\"),
            "LSP page leaked verbatim prefix: {lsp_out}"
        );
        assert!(
            lsp_out.contains(r"C:\tools\clangd.exe"),
            "missing cleaned clangd path in LSP page: {lsp_out}"
        );
        assert!(
            lsp_out.contains("1 running"),
            "master LSP status stayed stale instead of showing live running count: {lsp_out}"
        );

        let fmt_out = emitted_fmt_text.borrow().join("\n");
        for expected in ["rustfmt", "prettier", "ruff", "black", "gofmt", "clang-format"] {
            assert!(
                fmt_out.contains(expected),
                "missing '{expected}' in emitted Formatting page"
            );
        }
        assert!(
            !fmt_out.contains(r"\\?\"),
            "Formatting page leaked verbatim prefix: {fmt_out}"
        );
        assert!(
            fmt_out.contains(r"C:\Users\dev\.cargo\bin\rustfmt.exe"),
            "missing cleaned rustfmt path in Formatting page: {fmt_out}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_settings_wires_lsp_and_formatting_pages_with_draft_rollback_and_apply() {
        use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
        use crate::workbench_app::messages::settings_h3::settings_draft as actions;
        use crate::workbench_app::shell_state::lsp_config::{FormatterConfig, LspLanguageConfig};

        let dir = std::env::temp_dir().join(format!(
            "kode-lsp-live-settings-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings_path = dir.join("settings.jsonc");
        std::fs::write(&settings_path, "{}\n").unwrap();

        let settings = SettingsState::load_from_startup_path(&settings_path);
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            settings,
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("session init: {e}"));

        // Open Settings -> schedules non-blocking background probes (no UI-thread blocking).
        session
            .dispatch_message(WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|e| panic!("open settings: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(
                actions::SELECT_PAGE | SettingsPageId::LanguagesLsp as u64,
            ))
            .unwrap_or_else(|e| panic!("select lsp page: {e}"));
        // Toggle first primary language server in draft and cancel -> must roll back cleanly.
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::LSP_TOGGLE_LANG_BASE))
            .unwrap_or_else(|e| panic!("toggle lang: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(
                actions::SELECT_PAGE | SettingsPageId::EditorFormatting as u64,
            ))
            .unwrap_or_else(|e| panic!("select formatting page: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::TOGGLE_FORMAT_ON_SAVE))
            .unwrap_or_else(|e| panic!("toggle format on save: {e}"));
        {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
            let draft_src = &st.0.shell.settings.settings_view().jsonc_source;
            assert!(FormatterConfig::hydrate_from_jsonc(draft_src).format_on_save);
            assert!(!LspLanguageConfig::hydrate_from_jsonc(draft_src).disabled_languages.is_empty());
        }
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
            .unwrap_or_else(|e| panic!("cancel settings: {e}"));
        {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
            assert!(!FormatterConfig::hydrate_from_jsonc(&st.0.shell.settings.jsonc_source).format_on_save);
            assert!(LspLanguageConfig::hydrate_from_jsonc(&st.0.shell.settings.jsonc_source).disabled_languages.is_empty());
        }

        // Re-open, toggle both, and Apply -> commits to disk and live controller.
        session
            .dispatch_message(WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|e| panic!("reopen settings: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::TOGGLE_FORMAT_ON_SAVE))
            .unwrap_or_else(|e| panic!("toggle fmt: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::LSP_TOGGLE_LANG_BASE))
            .unwrap_or_else(|e| panic!("toggle lang 2: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
            .unwrap_or_else(|e| panic!("apply settings: {e}"));
        {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
            assert!(FormatterConfig::hydrate_from_jsonc(&st.0.shell.settings.jsonc_source).format_on_save);
            assert!(!LspLanguageConfig::hydrate_from_jsonc(&st.0.shell.settings.jsonc_source).disabled_languages.is_empty());
            let ctrl = st.0.controller.borrow();
            assert!(ctrl.formatter_snapshot().format_on_save);
            assert!(!ctrl.disabled_lsp_languages().is_empty());
        }
        assert_draft_master_on_settles_without_apply(&mut session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn assert_draft_master_on_settles_without_apply(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>) {
        use crate::workbench_app::emit::overlays::settings::catalog_display::derive_lsp_master_status;
        use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
        use crate::workbench_app::messages::settings_h3::settings_draft as actions;
        session.dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL)).unwrap_or_else(|e| panic!("{e}"));
        session.dispatch_message(WorkbenchMsg::SettingsToggleLspEnabled).unwrap_or_else(|e| panic!("{e}"));
        session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("{e}"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let mut ctrl = session.controller.borrow_mut();
            let _ = ctrl.poll_async_services();
            if ctrl.lsp_manager_snapshot().has_resolved_paths() { break; }
            drop(ctrl);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        session.dispatch_message(WorkbenchMsg::SettingsH3(actions::SELECT_PAGE | SettingsPageId::LanguagesLsp as u64)).unwrap_or_else(|e| panic!("{e}"));
        session.dispatch_message(WorkbenchMsg::SettingsToggleLspEnabled).unwrap_or_else(|e| panic!("{e}"));
        let snap = session.controller.borrow().lsp_manager_snapshot().clone();
        assert_eq!(snap.resolved_paths.len(), kode_lsp::PRIMARY_LSP_SERVERS.len());
        let mut preview_entries = snap.entries.clone();
        for entry in &mut preview_entries {
            entry.state = LspManagerSnapshot::resolved_state_from(&snap.resolved_paths, entry.server_name);
        }
        assert!(preview_entries.iter().all(|e| matches!(e.state, LspInstallState::Installed(_) | LspInstallState::NotInstalled)));
        let label = derive_lsp_master_status(true, "Disabled", &LspManagerSnapshot { entries: preview_entries, ..snap });
        assert!(label.starts_with("Ready (") || label == "Enabled", "unexpected master status: {label}");
    }
}
