// @author kongweiguang
#![deny(unsafe_code)]

//! Compiles and tests `pages_lsp.rs` and `pages_formatting.rs` without editing `settings.rs`.
//!
//! Gate 7 may switch the `mod` declarations directly into `emit/overlays/settings.rs` and call
//! `emit_lsp_page` / `emit_formatting_page` with cached non-blocking probe snapshots and live
//! bound callbacks.

#[path = "../emit/overlays/settings/pages_formatting.rs"]
pub(crate) mod pages_formatting;
#[path = "../emit/overlays/settings/pages_lsp.rs"]
pub(crate) mod pages_lsp;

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
                crate::theme::KodeThemeId::Dark,
                state.0.shell.settings.v5.ui_font_size,
            );
            let editor_font_tier = sets.editor_font_tier_preset(
                crate::theme::KodeThemeId::Dark,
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
            };

            // Emit default drop-in wrappers first to prove they render cleanly.
            pages_lsp::emit_lsp_page_default(writer, &ctx, NodeKey::from_str("test/lsp/default"));
            pages_formatting::emit_formatting_page_default(
                writer,
                &ctx,
                NodeKey::from_str("test/fmt/default"),
            );

            // Emit full interactive views into separate SlotWriters and capture emitted strings.
            let mut lsp_writer = SlotWriter::new();
            let lsp_snap = sample_lsp_snapshot();
            let lsp_view = pages_lsp::LspPageView {
                master_enabled: true,
                status_label: "Running: gopls",
                snapshot: &lsp_snap,
            };
            pages_lsp::emit_lsp_page(
                &mut lsp_writer,
                &ctx,
                NodeKey::from_str("test/lsp/full"),
                &lsp_view,
                &pages_lsp::LspPageCallbacks::default(),
            );
            let lsp_chunk = lsp_writer.finish().unwrap_or_else(|e| panic!("lsp chunk: {e:?}"));
            self.emitted_lsp_text
                .borrow_mut()
                .push(extract_chunk_text(&lsp_chunk));

            let mut fmt_writer = SlotWriter::new();
            let fmt_snap = sample_fmt_snapshot();
            let fmt_view = pages_formatting::FormattingPageView {
                snapshot: &fmt_snap,
            };
            pages_formatting::emit_formatting_page(
                &mut fmt_writer,
                &ctx,
                NodeKey::from_str("test/fmt/full"),
                &fmt_view,
                &pages_formatting::FormattingPageCallbacks::default(),
            );
            let fmt_chunk = fmt_writer.finish().unwrap_or_else(|e| panic!("fmt chunk: {e:?}"));
            self.emitted_fmt_text
                .borrow_mut()
                .push(extract_chunk_text(&fmt_chunk));
        }

        fn reducer() -> fn(&mut Self::State, Self::Message, &mut Tx) -> Result<(), ReduceError> {
            |_, _, _| Ok(())
        }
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
                entry.state = LspInstallState::Installed(PathBuf::from("clangd.exe"));
            } else if entry.server_name == "jdtls" {
                entry.state = LspInstallState::Error("missing JDK".to_owned());
            }
        }
        LspManagerSnapshot {
            entries,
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
            rustfmt.status = FormatterStatus::Installed(PathBuf::from("rustfmt.exe"));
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

        let fmt_out = emitted_fmt_text.borrow().join("\n");
        for expected in ["rustfmt", "prettier", "ruff", "black", "gofmt", "clang-format"] {
            assert!(
                fmt_out.contains(expected),
                "missing '{expected}' in emitted Formatting page"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
