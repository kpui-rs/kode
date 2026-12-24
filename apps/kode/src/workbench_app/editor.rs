// @author kongweiguang

//! Revision-aware editor composition shared by the workbench and acceptance harness.

use std::sync::{Arc, OnceLock};

use kode_buffer::TextBuffer;
use kode_core::services::{InputDisposition, InputEvent, InputInterceptor};
use kode_editor::modal::VimInputInterceptor;
use kode_editor::{
    EditorDocument, EditorDriver, EditorProps, FoldingMap, GrammarRegistry, Language,
    LocalSymbolIndex, WrapMode,
};

const MAX_EAGER_EDITOR_SNAPSHOT_BYTES: u64 = 1024 * 1024;
static BUILTIN_GRAMMARS: OnceLock<Result<Arc<GrammarRegistry>, String>> = OnceLock::new();

/// Publishes the immutable built-in grammar catalog once for all app workbench instances.
fn builtin_grammars() -> Result<Arc<GrammarRegistry>, String> {
    BUILTIN_GRAMMARS
        .get_or_init(|| {
            let registry = GrammarRegistry::new();
            registry
                .install_builtins()
                .map_err(|error| format!("built-in grammar installation failed: {error}"))?;
            Ok(Arc::new(registry))
        })
        .clone()
}

/// One open document whose persistence owner remains the `kode_buffer` text buffer.
#[derive(Debug)]
pub(crate) struct DocumentTab {
    display_path: String,
    buffer: TextBuffer,
}

impl DocumentTab {
    /// Keeps the document path and revisioned buffer together so edits never update a detached view.
    pub(crate) fn new(display_path: impl Into<String>, buffer: TextBuffer) -> Self {
        Self {
            display_path: display_path.into(),
            buffer,
        }
    }

    /// Returns the user-facing tab label without exposing document contents.
    pub(crate) fn display_path(&self) -> &str {
        &self.display_path
    }

    /// Borrows the authoritative buffer for status, preview, and persistence operations.
    pub(crate) const fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Mutates only the authoritative buffer; callers refresh editor projections after success.
    pub(crate) fn buffer_mut(&mut self) -> &mut TextBuffer {
        &mut self.buffer
    }
}

/// Owns grammar generations, local editor projections, and optional Vim input interception.
#[derive(Debug)]
pub(crate) struct EditorComposition {
    _driver: EditorDriver,
    grammars: Arc<GrammarRegistry>,
    props: Option<EditorProps>,
    folding: FoldingMap,
    symbols: Option<LocalSymbolIndex>,
    #[allow(
        dead_code,
        reason = "The native input host reads the modal interceptor when editor events are wired."
    )]
    vim: VimInputInterceptor,
    vim_enabled: bool,
}

impl EditorComposition {
    /// Reuses one validated built-in catalog because compiled grammars share a process budget.
    pub(crate) fn new() -> Result<Self, String> {
        let grammars = builtin_grammars()?;
        Ok(Self {
            _driver: EditorDriver,
            grammars,
            props: None,
            folding: FoldingMap::default(),
            symbols: None,
            vim: VimInputInterceptor::new(),
            vim_enabled: false,
        })
    }

    /// Rebuilds syntax, folding, outline, and driver props from a bounded active-document snapshot.
    pub(crate) fn refresh(&mut self, tab: &DocumentTab) -> Result<(), String> {
        let language = Language::from_path(tab.display_path()).unwrap_or(Language::Rust);
        let language_id = language.id();
        let text = if tab.buffer().len() <= MAX_EAGER_EDITOR_SNAPSHOT_BYTES {
            Some(
                tab.buffer()
                    .read_text()
                    .map_err(|error| format!("editor source snapshot failed: {error}"))?,
            )
        } else {
            None
        };
        let Some(text) = text else {
            self.props = None;
            self.folding = FoldingMap::new(tab.buffer().line_count());
            self.symbols = None;
            return Ok(());
        };
        let provider = self
            .grammars
            .get(language_id)
            .ok_or_else(|| format!("grammar '{language_id}' is not installed"))?;
        self.folding = FoldingMap::from_provider(provider.as_ref(), &text)
            .map_err(|error| format!("token-aware folding failed: {error}"))?;
        self.symbols = Some(
            LocalSymbolIndex::build(provider.as_ref(), &text)
                .map_err(|error| format!("local outline build failed: {error}"))?,
        );
        let document = EditorDocument::from_text(Arc::<str>::from(tab.display_path()), &text)
            .map_err(|error| format!("editor document snapshot failed: {error:?}"))?;
        self.props = Some(
            EditorProps::new(document)
                .with_viewport(960.0, 560.0)
                .with_wrap_mode(WrapMode::SoftWrap {
                    viewport_width_px: 920.0,
                    column_width_px: 8.4,
                }),
        );
        Ok(())
    }

    /// Returns whether the active source currently has a bounded component-driver snapshot.
    pub(crate) const fn is_driver_ready(&self) -> bool {
        self.props.is_some()
    }

    /// Returns the bounded props snapshot consumed when the interactive host mounts the driver.
    #[allow(
        dead_code,
        reason = "The native host passes this snapshot to the mounted EditorDriver."
    )]
    pub(crate) const fn props(&self) -> Option<&EditorProps> {
        self.props.as_ref()
    }

    /// Returns the token-aware folding projection maintained for the active document.
    pub(crate) const fn folding(&self) -> &FoldingMap {
        &self.folding
    }

    /// Allows host commands to preserve fold choices by logical source line.
    #[allow(
        dead_code,
        reason = "The interactive editor host binds fold commands to this state projection."
    )]
    pub(crate) fn folding_mut(&mut self) -> &mut FoldingMap {
        &mut self.folding
    }

    /// Returns local declarations when a bounded syntax snapshot is available.
    pub(crate) const fn symbols(&self) -> Option<&LocalSymbolIndex> {
        self.symbols.as_ref()
    }

    /// Returns the published grammar generation used by LSP freshness stamps and inspection.
    pub(crate) fn grammar_generation(&self) -> u64 {
        self.grammars.generation()
    }

    /// Toggles the modal provider without changing host event delivery when it is disabled.
    pub(crate) fn set_vim_enabled(&mut self, enabled: bool) {
        self.vim_enabled = enabled;
    }

    /// Returns whether Vim interception is currently active.
    pub(crate) const fn vim_enabled(&self) -> bool {
        self.vim_enabled
    }

    /// Sends normalized input through the user-enabled modal provider before normal keymaps.
    #[allow(
        dead_code,
        reason = "The native input host invokes this adapter for editor key events."
    )]
    pub(crate) fn intercept(&self, event: &InputEvent) -> InputDisposition {
        if self.vim_enabled {
            self.vim.intercept(event)
        } else {
            InputDisposition::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ensures the real editor grammar registry installs before the first source projection.
    #[test]
    fn editor_composition_installs_grammar_generation() {
        let composition = EditorComposition::new()
            .unwrap_or_else(|error| panic!("editor composition failed: {error}"));
        assert!(composition.grammar_generation() > 0);
        assert!(composition.props().is_none());
    }

    /// Confirms disabled Vim input continues through the normal host pipeline.
    #[test]
    fn vim_interception_is_opt_in() {
        let mut composition = EditorComposition::new()
            .unwrap_or_else(|error| panic!("editor composition failed: {error}"));
        let event = InputEvent {
            key: "i".to_owned(),
            modifiers: 0,
        };
        assert_eq!(composition.intercept(&event), InputDisposition::Continue);
        composition.set_vim_enabled(true);
        assert_ne!(composition.intercept(&event), InputDisposition::Continue);
    }
}
