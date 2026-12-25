// @author kongweiguang
#![deny(unsafe_code)]

//! Helix-style lazy `grammars/<lang>.dll` registry and graceful `FastLexer` fallback bridge.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::query_map::{HighlightQueryTable, PluggableSyntaxEngine};
use super::ts_loader_win32::{GrammarLoadError, LoadedGrammar, TsDocument};
use super::FastLexer;
use crate::{HighlightSpan, LexerState, SyntaxBackend};

/// Canonical first-batch language pack list compiled as external `grammars/<lang>.dll`.
pub const FIRST_BATCH_LANGUAGES: &[&str] = &[
    "rust",
    "toml",
    "json",
    "markdown",
    "typescript",
    "python",
    "c",
    "bash",
    "yaml",
    "html",
];

/// Lazy grammar pack state inspired by Zed's `language_registry.rs` and Helix `--health`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrammarStatus {
    /// No external DLL was found under `grammars/`; using built-in lexer fallback.
    Missing,
    /// Loaded and ABI-validated against the embedded `tree-sitter 0.26.11` runtime.
    Ready { abi_version: u32 },
    /// Rejected because the DLL's ABI version falls outside `13..=15`.
    IncompatibleAbi { got: u32, min: u32, max: u32 },
    /// Failed to confine, load, or resolve `tree_sitter_<lang>`.
    LoadFailed(String),
}

impl GrammarStatus {
    /// Returns a locale-neutral Fluent key describing the active syntax backend status.
    #[must_use]
    pub const fn statusbar_key(&self) -> &'static str {
        match self {
            Self::Ready { .. } => "syntax-backend-treesitter",
            Self::Missing => "syntax-backend-fallback-missing",
            Self::IncompatibleAbi { .. } => "syntax-backend-fallback-abi",
            Self::LoadFailed(_) => "syntax-backend-fallback-error",
        }
    }
}

/// Lazy registry loading external `grammars/<lang>.dll` packs paired with `.scm` queries.
#[derive(Debug)]
pub struct GrammarRegistry {
    grammars_dir: PathBuf,
    queries_dir: PathBuf,
    grammars: BTreeMap<String, LoadedGrammar>,
    statuses: BTreeMap<String, GrammarStatus>,
}

impl GrammarRegistry {
    /// Creates a registry pointing at external `grammars/` and `assets/queries/` directories.
    #[must_use]
    pub fn new(grammars_dir: impl Into<PathBuf>, queries_dir: impl Into<PathBuf>) -> Self {
        Self {
            grammars_dir: grammars_dir.into(),
            queries_dir: queries_dir.into(),
            grammars: BTreeMap::new(),
            statuses: BTreeMap::new(),
        }
    }

    /// Returns the recorded status for `lang_id`, lazily loading on first request.
    pub fn ensure_loaded(&mut self, lang_id: &str) -> &GrammarStatus {
        if !self.statuses.contains_key(lang_id) {
            let scm = std::fs::read_to_string(
                self.queries_dir.join(lang_id).join("highlights.scm"),
            )
            .ok();
            match LoadedGrammar::load(&self.grammars_dir, lang_id, scm.as_deref()) {
                Ok(grammar) => {
                    let abi_version = grammar.abi_version();
                    self.grammars.insert(lang_id.to_owned(), grammar);
                    self.statuses
                        .insert(lang_id.to_owned(), GrammarStatus::Ready { abi_version });
                }
                Err(GrammarLoadError::Missing(_)) => {
                    self.statuses
                        .insert(lang_id.to_owned(), GrammarStatus::Missing);
                }
                Err(GrammarLoadError::IncompatibleAbi { got, min, max }) => {
                    self.statuses.insert(
                        lang_id.to_owned(),
                        GrammarStatus::IncompatibleAbi { got, min, max },
                    );
                }
                Err(err) => {
                    self.statuses.insert(
                        lang_id.to_owned(),
                        GrammarStatus::LoadFailed(format!("{err:?}")),
                    );
                }
            }
        }
        self.statuses
            .get(lang_id)
            .unwrap_or(&GrammarStatus::Missing)
    }

    /// Borrows a loaded grammar if it passed confinement and ABI validation.
    #[must_use]
    pub fn grammar(&self, lang_id: &str) -> Option<&LoadedGrammar> {
        self.grammars.get(lang_id)
    }

    /// Returns the last known status without triggering disk I/O.
    #[must_use]
    pub fn cached_status(&self, lang_id: &str) -> Option<&GrammarStatus> {
        self.statuses.get(lang_id)
    }

    /// Returns the configured `grammars/` directory path.
    #[must_use]
    pub fn grammars_dir(&self) -> &Path {
        &self.grammars_dir
    }
}

/// Pluggable syntax engine preferring a loaded `tree-sitter` DLL and falling back to `FastLexer`.
#[derive(Debug)]
pub struct TreeSitterEngine {
    registry: std::sync::Mutex<GrammarRegistry>,
}

impl TreeSitterEngine {
    /// Creates an engine backed by `registry`.
    #[must_use]
    pub const fn new(registry: GrammarRegistry) -> Self {
        Self {
            registry: std::sync::Mutex::new(registry),
        }
    }

    /// Opens an incremental `TsDocument` for `lang_id` when its external DLL is loaded.
    pub fn open_document(&self, lang_id: &str) -> Option<TsDocument> {
        let mut reg = self.registry.lock().ok()?;
        let _ = reg.ensure_loaded(lang_id);
        reg.grammar(lang_id).and_then(LoadedGrammar::new_document)
    }

    /// Returns the backend status (loading lazily if unseen).
    pub fn status(&self, lang_id: &str) -> GrammarStatus {
        let Ok(mut reg) = self.registry.lock() else {
            return GrammarStatus::LoadFailed("registry lock poisoned".to_owned());
        };
        reg.ensure_loaded(lang_id).clone()
    }
}

impl PluggableSyntaxEngine for TreeSitterEngine {
    fn backend_name(&self) -> &'static str {
        "tree-sitter-dll"
    }

    fn highlight_line(
        &self,
        language_id: &str,
        line: &str,
        _queries: Option<&HighlightQueryTable>,
    ) -> Vec<HighlightSpan> {
        if let Ok(mut reg) = self.registry.lock() {
            let _ = reg.ensure_loaded(language_id);
            if let Some(grammar) = reg.grammar(language_id)
                && let Some(mut doc) = grammar.new_document()
                && doc.parse(line)
            {
                return grammar.query_spans(&doc, 0, line.len());
            }
        }
        // Graceful fallback to pure-Rust FastLexer when DLL is missing, incompatible, or fails.
        let mut out = Vec::new();
        if let Some(lexer) = FastLexer::from_path(&format!("file.{language_id}")) {
            let _ = lexer.tokenize_line(line, LexerState::INITIAL, &mut out);
        }
        out
    }
}
