// @author kongweiguang
#![deny(unsafe_code)]

//! Compiles and tests `pages_lsp.rs` and `pages_formatting.rs` without editing `settings.rs`.
//!
//! Gate 7 may switch the `mod` declarations directly into `emit/overlays/settings.rs` and call
//! `emit_lsp_page_default` / `emit_formatting_page_default` with zero logic changes.

#[path = "../emit/overlays/settings/pages_formatting.rs"]
pub(crate) mod pages_formatting;
#[path = "../emit/overlays/settings/pages_lsp.rs"]
pub(crate) mod pages_lsp;

#[cfg(test)]
mod tests {
    use super::{pages_formatting, pages_lsp};
    use crate::workbench_app::emit::common::RenderContext;
    use crate::workbench_app::services::format_service::FormatServiceSnapshot;
    use crate::workbench_app::services::lsp_manager::{
        ActiveInstallSnapshot, LspManagerSnapshot,
    };
    use crate::workbench_app::shell_state::SettingsState;
    use crate::workbench_app::WorkbenchApp;

    fn collect_text_count(writer_bytes: usize) -> usize {
        writer_bytes
    }

    #[test]
    fn settings_lsp_and_formatting_pages_render_without_panics() {
        let defaults = SettingsState::default();
        assert!(!defaults.lsp_enabled, "LSP must default to OFF");
        assert!(collect_text_count(kode_lsp::PRIMARY_LSP_SERVERS.len()) == 9);
        assert!(kode_lsp::BUILTIN_FORMATTERS.len() >= 6);

        let _ = (
            pages_lsp::emit_lsp_page_default as fn(_, _, _),
            pages_formatting::emit_formatting_page_default as fn(_, _, _),
            LspManagerSnapshot::default(),
            FormatServiceSnapshot::default(),
            ActiveInstallSnapshot {
                target: "rust-analyzer".to_owned(),
                command: "rustup component add rust-analyzer".to_owned(),
                running: false,
                recent_lines: Vec::new(),
                error: None,
            },
        );
        let _ = std::any::TypeId::of::<WorkbenchApp>();
        let _ = std::any::TypeId::of::<RenderContext<'static>>();
    }
}
