// @author kongweiguang
#![deny(unsafe_code)]

//! Helix-style lazy `grammars/<lang>.dll` registry, query injection support, and graceful
//! `FastLexer` fallback bridge.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::query_map::{HighlightQueryTable, PluggableSyntaxEngine};
use super::ts_loader_win32::{GrammarLoadError, LoadedGrammar, TsDocument};
use super::ts_predicates::{canonical_injection_lang, overlay_injected_spans};
use super::FastLexer;
use crate::{HighlightSpan, LexerState, SyntaxBackend};

const MAX_INJECTION_DEPTH: usize = 2;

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

/// Lazy grammar pack state inspired by declarative language registries and CLI health checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrammarStatus {
    /// No external DLL was found under `grammars/`; using built-in lexer fallback.
    Missing,
    /// Loaded, ABI-validated, and paired with a compiled `highlights.scm` query.
    Ready { abi_version: u32 },
    /// Rejected because the DLL's ABI version falls outside `13..=15`.
    IncompatibleAbi { got: u32, min: u32, max: u32 },
    /// Failed to confine, load, resolve `tree_sitter_<lang>`, or compile `highlights.scm`.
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
    /// Creates a registry pointing at external `grammars/` and `queries/` directories.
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
    ///
    /// A grammar is only marked `Ready` when both its DLL and `highlights.scm` succeed; missing
    /// or invalid queries record `LoadFailed` so callers fall back to `FastLexer` instead of
    /// painting source text white.
    pub fn ensure_loaded(&mut self, lang_id: &str) -> &GrammarStatus {
        if !self.statuses.contains_key(lang_id) {
            let lang_dir = self.queries_dir.join(lang_id);
            let highlights = std::fs::read_to_string(lang_dir.join("highlights.scm"))
                .ok()
                .map(|src| kode_core::decode_text_input(&src).to_owned());
            let injections = std::fs::read_to_string(lang_dir.join("injections.scm"))
                .ok()
                .map(|src| kode_core::decode_text_input(&src).to_owned());
            match LoadedGrammar::load_bundle(
                &self.grammars_dir,
                lang_id,
                highlights.as_deref(),
                injections.as_deref(),
            ) {
                Ok(grammar) => {
                    if let Some((offset, code)) = grammar.query_error() {
                        self.statuses.insert(
                            lang_id.to_owned(),
                            GrammarStatus::LoadFailed(format!(
                                "highlights.scm compile error {code} at byte {offset}"
                            )),
                        );
                    } else if !grammar.has_query() {
                        self.statuses.insert(
                            lang_id.to_owned(),
                            GrammarStatus::LoadFailed("missing highlights.scm".to_owned()),
                        );
                    } else {
                        let abi_version = grammar.abi_version();
                        self.grammars.insert(lang_id.to_owned(), grammar);
                        self.statuses
                            .insert(lang_id.to_owned(), GrammarStatus::Ready { abi_version });
                    }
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

    /// Queries flattened highlights for `doc` and overlays embedded `injections.scm` spans.
    pub fn query_spans_with_injections(
        &mut self,
        lang_id: &str,
        doc: &TsDocument,
        source: &str,
        range_start: usize,
        range_end: usize,
    ) -> Vec<HighlightSpan> {
        self.query_spans_recursive(lang_id, doc, source, range_start, range_end, 0)
    }

    fn query_spans_recursive(
        &mut self,
        lang_id: &str,
        doc: &TsDocument,
        source: &str,
        range_start: usize,
        range_end: usize,
        depth: usize,
    ) -> Vec<HighlightSpan> {
        let Some(base_grammar) = self.grammars.get(lang_id) else {
            return Vec::new();
        };
        let mut spans = base_grammar.query_spans(doc, source, range_start, range_end);
        if depth >= MAX_INJECTION_DEPTH || !base_grammar.has_injections() {
            return spans;
        }
        let regions = base_grammar.query_injections(doc, source, range_start, range_end);
        for region in regions {
            if lang_id == "markdown"
                && region.language.trim().eq_ignore_ascii_case("markdown_inline")
            {
                spans = apply_markdown_inline_fallback(
                    &spans,
                    source,
                    region.start_byte,
                    region.end_byte,
                );
                continue;
            }
            let Some(child_lang) = canonical_injection_lang(&region.language) else {
                continue;
            };
            if child_lang == lang_id {
                continue;
            }
            let Some(slice) = source.get(region.start_byte..region.end_byte) else {
                continue;
            };
            if slice.trim().is_empty() {
                continue;
            }
            if !matches!(self.ensure_loaded(child_lang), GrammarStatus::Ready { .. }) {
                continue;
            }
            let Some(mut child_doc) = self.grammars.get(child_lang).and_then(LoadedGrammar::new_document) else {
                continue;
            };
            if !child_doc.parse(slice) {
                continue;
            }
            let mut child_spans =
                self.query_spans_recursive(child_lang, &child_doc, slice, 0, slice.len(), depth + 1);
            let Ok(base_off) = u32::try_from(region.start_byte) else { continue };
            let Ok(end_off) = u32::try_from(region.end_byte) else { continue };
            for s in &mut child_spans {
                s.start_byte = s.start_byte.saturating_add(base_off);
                s.end_byte = s.end_byte.saturating_add(base_off);
            }
            spans = overlay_injected_spans(&spans, &child_spans, base_off, end_off);
        }
        spans
    }

    /// Borrows a loaded grammar if it passed confinement, ABI validation, and query compilation.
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

/// Overlays inline Markdown tokens and dropped quote/list prefixes for block-only grammars.
///
/// External `markdown.dll` omits `markdown_inline` rules and maps `>`/`-`/`1.` to neutral
/// `@punctuation.special`. Overlaying `FastLexer`'s inline tokenizer restores `**bold**`,
/// `*italic*`, `***bold italic***`, `~~strike~~`, `` `code` ``, `[text](url)`, and prefix
/// markers while preserving existing heading/base spans across unstyled gaps.
fn apply_markdown_inline_fallback(
    base: &[HighlightSpan],
    source: &str,
    region_start: usize,
    region_end: usize,
) -> Vec<HighlightSpan> {
    let Some(slice) = source.get(region_start..region_end) else {
        return base.to_vec();
    };
    let mut injected = Vec::new();
    let mut prefix_buf = Vec::new();
    let mut line_buf = Vec::new();
    let mut rel_offset = 0_usize;

    for raw_line in slice.split_inclusive('\n') {
        let abs_start = region_start.saturating_add(rel_offset);
        let line_no_eol = raw_line.trim_end_matches(['\r', '\n']);
        if !line_no_eol.is_empty() {
            FastLexer::tokenize_markdown_inline(line_no_eol, &mut line_buf);
            if let Ok(base_off) = u32::try_from(abs_start) {
                for span in &line_buf {
                    injected.push(HighlightSpan::new(
                        span.start_byte.saturating_add(base_off),
                        span.end_byte.saturating_add(base_off),
                        span.token_kind,
                        span.flags,
                    ));
                }
            }
        }
        // Restore blockquote (`> `) and list (`- `, `* `, `1. `) markers on this physical line.
        let phys_start = source[..abs_start]
            .rfind('\n')
            .map_or(0, |pos| pos.saturating_add(1));
        if phys_start < abs_start
            && let Some(line_text) = source.get(phys_start..abs_start)
            && let Ok(phys_off) = u32::try_from(phys_start)
        {
            prefix_buf.clear();
            FastLexer::tokenize_markdown_prefix(line_text, abs_start - phys_start, &mut prefix_buf);
            for span in &prefix_buf {
                injected.push(HighlightSpan::new(
                    span.start_byte.saturating_add(phys_off),
                    span.end_byte.saturating_add(phys_off),
                    span.token_kind,
                    span.flags,
                ));
            }
        }
        rel_offset = rel_offset.saturating_add(raw_line.len());
    }

    if injected.is_empty() {
        return base.to_vec();
    }
    injected.sort_unstable_by_key(|s| (s.start_byte, s.end_byte));
    subtract_and_merge_spans(base, &injected)
}

/// Overlays `injected` spans onto `base`, keeping `base` intact across every uncovered gap.
fn subtract_and_merge_spans(base: &[HighlightSpan], injected: &[HighlightSpan]) -> Vec<HighlightSpan> {
    let mut out = Vec::with_capacity(base.len() + injected.len());
    for &b in base {
        let mut cursor = b.start_byte;
        for &ov in injected {
            if ov.end_byte <= cursor {
                continue;
            }
            if ov.start_byte >= b.end_byte {
                break;
            }
            if ov.start_byte > cursor {
                out.push(HighlightSpan::new(cursor, ov.start_byte, b.token_kind, b.flags));
            }
            cursor = cursor.max(ov.end_byte);
            if cursor >= b.end_byte {
                break;
            }
        }
        if cursor < b.end_byte {
            out.push(HighlightSpan::new(cursor, b.end_byte, b.token_kind, b.flags));
        }
    }
    out.extend_from_slice(injected);
    out.sort_unstable_by_key(|s| (s.start_byte, s.end_byte));
    out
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

    /// Opens an incremental `TsDocument` for `lang_id` when its external DLL and query are ready.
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
                return reg.query_spans_with_injections(language_id, &doc, line, 0, line.len());
            }
        }
        // Graceful fallback to pure-Rust FastLexer when DLL or query is missing or fails.
        let mut out = Vec::new();
        if let Some(lexer) = FastLexer::from_path(&format!("file.{language_id}")) {
            let _ = lexer.tokenize_line(line, LexerState::INITIAL, &mut out);
        }
        out
    }
}
