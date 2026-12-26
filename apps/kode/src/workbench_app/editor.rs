// @author kongweiguang

//! Revision-aware editor composition shared by the workbench and acceptance harness.

use std::sync::{Arc, OnceLock};

use kode_core::services::{DocumentEntry, InputDisposition, InputEvent, InputInterceptor};
use kode_editor::modal::{CursorShape, VimAction, VimInputInterceptor, VimStatus};
use kode_editor::{
    EditorDocument, EditorDriver, EditorMsg, EditorProps, EditorState, FoldingMap, GrammarRegistry,
    GutterColumns, GutterLayoutConfig, Language, LocalSymbolIndex, WrapMode,
};
use kpui::kernel::{ComponentDriver, MountCtx, Tx};
use kpui::types::{ImeComposition, Px, Rect, ScopeId};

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

/// The registry-owned document projected by the editor composition.
pub(crate) type DocumentTab = DocumentEntry;

/// Owns grammar generations, mounted `EditorDriver` state, and optional Vim input interception.
#[derive(Debug)]
pub(crate) struct EditorComposition {
    driver: EditorDriver,
    driver_state: Option<EditorState>,
    grammars: Arc<GrammarRegistry>,
    props: Option<EditorProps>,
    viewport_width_px: f32,
    viewport_height_px: f32,
    line_height_px: f32,
    char_advance_px: f32,
    word_wrap: bool,
    folding: FoldingMap,
    symbols: Option<LocalSymbolIndex>,
    vim: VimInputInterceptor,
    vim_enabled: bool,
}

impl EditorComposition {
    /// Reuses one validated built-in catalog because compiled grammars share a process budget.
    pub(crate) fn new() -> Result<Self, String> {
        let grammars = builtin_grammars()?;
        Ok(Self {
            driver: EditorDriver,
            driver_state: None,
            grammars,
            props: None,
            viewport_width_px: crate::theme::metrics::DEFAULT_WINDOW_W
                - crate::theme::metrics::LEFT_DOCK
                - crate::theme::metrics::STRIPE_W * 2.0,
            viewport_height_px: crate::theme::metrics::DEFAULT_WINDOW_H
                - crate::theme::metrics::TOP_BAR
                - crate::theme::metrics::STATUS_HEIGHT
                - crate::theme::metrics::TAB_HEIGHT,
            line_height_px: crate::theme::metrics::CODE_LINE_HEIGHT,
            char_advance_px: crate::workbench_app::font_metrics::mono_cell_width_px(
                crate::theme::metrics::CODE_FONT,
            ),
            word_wrap: false,
            folding: FoldingMap::default(),
            symbols: None,
            vim: VimInputInterceptor::new(),
            vim_enabled: false,
        })
    }

    /// Updates live viewport and font metrics used when mounting or updating `EditorDriver`.
    #[allow(
        dead_code,
        reason = "Called by host viewport/font-size sync hooks to keep EditorDriver authoritative."
    )]
    pub(crate) fn sync_viewport_prefs(
        &mut self,
        viewport_width_px: f32,
        viewport_height_px: f32,
        font_size_px: u8,
        line_height_px: u8,
        word_wrap: bool,
    ) {
        self.viewport_width_px = viewport_width_px.max(crate::theme::metrics::EDITOR_MIN_W);
        self.viewport_height_px = viewport_height_px.max(96.0);
        self.line_height_px = f32::from(line_height_px.max(12));
        self.char_advance_px = crate::workbench_app::font_metrics::mono_cell_width_px(
            f32::from(font_size_px.max(8)),
        );
        self.word_wrap = word_wrap;
    }

    /// Computes dynamic gutter geometry using the frozen blueprint column order.
    #[allow(dead_code, reason = "Shared gutter helper for layout and popup anchoring.")]
    pub(crate) fn gutter_columns(&self, total_lines: u64, show_blame: bool) -> GutterColumns {
        GutterColumns::compute(
            GutterLayoutConfig {
                show_blame,
                ..GutterLayoutConfig::default()
            },
            total_lines,
            self.char_advance_px,
        )
    }

    /// Forwards transient inline IME preedit directly into `EditorDriver` without editing docs.
    #[allow(dead_code, reason = "Invoked by live IME routing bridge in Wave D integration.")]
    pub(crate) fn set_ime_preedit(&mut self, preedit: Option<ImeComposition>) {
        if let (Some(state), Some(props)) = (self.driver_state.as_mut(), self.props.as_ref()) {
            let _ = EditorDriver::update(
                state,
                props,
                EditorMsg::SetImePreedit(preedit),
                &mut Tx::begin_mutable(),
            );
        }
    }

    /// Returns the authoritative caret rectangle computed by the mounted `EditorDriver`.
    #[allow(dead_code, reason = "Replaces hardcoded popup anchor offsets in overlays.rs.")]
    pub(crate) fn caret_rect(&self) -> Option<Rect<Px>> {
        let (state, props) = (self.driver_state.as_ref()?, self.props.as_ref()?);
        Some(state.completion_anchor_rect(props))
    }

    /// Rebuilds syntax, folding, outline, and driver props from a bounded active-document snapshot.
    pub(crate) fn refresh(&mut self, tab: &DocumentTab) -> Result<(), String> {
        let Some(language) = Language::from_path(tab.display_path()) else {
            self.clear();
            self.folding = FoldingMap::new(tab.buffer().line_count());
            return Ok(());
        };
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
        let gutter = self.gutter_columns(tab.buffer().line_count(), false);
        let wrap_mode = if self.word_wrap {
            WrapMode::SoftWrap {
                viewport_width_px: (self.viewport_width_px - gutter.total_width_px).max(120.0),
                column_width_px: self.char_advance_px,
            }
        } else {
            WrapMode::HardNoWrap
        };
        let props = EditorProps::new(document)
            .with_viewport(self.viewport_width_px, self.viewport_height_px)
            .with_metrics(self.line_height_px, self.char_advance_px, gutter.total_width_px)
            .with_wrap_mode(wrap_mode);
        let mut mount = MountCtx::new(ScopeId::INVALID);
        self.driver_state = EditorDriver::mount(&props, &mut mount).ok();
        let _ = self.driver;
        self.props = Some(props);
        Ok(())
    }

    /// Clears active projections when the final view closes or Plain Text needs no grammar.
    pub(crate) fn clear(&mut self) {
        self.props = None;
        self.driver_state = None;
        self.folding = FoldingMap::default();
        self.symbols = None;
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

    /// Returns a read-only snapshot of the live Vim mode, cursor shape, and pending keys.
    pub(crate) fn vim_status(&self) -> VimStatus {
        self.vim.status()
    }

    /// Returns the uppercase statusbar mode pill label when Vim mode is enabled.
    pub(crate) fn vim_badge_label(&self) -> Option<&'static str> {
        self.vim_enabled.then(|| self.vim.status().pill_label())
    }

    /// Returns the active pending keyseq indicator (for example `d2w` or `ci`) when Vim is on.
    pub(crate) fn vim_pending_seq(&self) -> String {
        if self.vim_enabled {
            self.vim.status().pending().display_seq().to_owned()
        } else {
            String::new()
        }
    }

    /// Returns the inline Ex/search command buffer prefixed with `:`, `/`, or `?` when active.
    pub(crate) fn vim_ex_line(&self) -> Option<String> {
        if !self.vim_enabled {
            return None;
        }
        let status = self.vim.status();
        let prefix = status.command_prefix()?;
        Some(format!("{prefix}{}", status.pending().command_line()))
    }

    /// Returns the active caret shape requested by the live Vim state.
    #[allow(dead_code, reason = "Consumed by editor caret renderer for Block/Bar/Underline shape.")]
    pub(crate) fn vim_cursor_shape(&self) -> CursorShape {
        if self.vim_enabled {
            self.vim.status().cursor_shape()
        } else {
            CursorShape::Bar
        }
    }

    /// Drains the last completed semantic `VimAction` emitted by `intercept`.
    pub(crate) fn vim_take_action(&self) -> Option<VimAction> {
        self.vim.take_action()
    }

    /// Sends normalized input through the user-enabled modal provider before normal keymaps.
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
