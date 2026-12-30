// @author kongweiguang
#![deny(unsafe_code)]

//! Worker-thread-only Tree-sitter registry, per-document incremental trees, and chunked queries.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use kode_core::services::DocumentId;
use kode_editor::{GrammarStatus, Language, TsDocument, TsGrammarRegistry};

mod chunk;
mod incremental;

use self::chunk::{LineIndex, build_chunk, query_spans_chunked};
use self::incremental::{IncrementalPlan, plan_incremental_edits};
use super::highlight::{HighlightChunk, MAX_SYNTAX_DOCUMENT_BYTES, SyntaxHighlightJob};
use super::publish_ts_ready;

/// Maximum retained per-document syntax trees on the worker thread.
const MAX_RETAINED_DOCS: usize = 4;
/// Maximum retained source bytes across all worker-owned syntax trees.
const MAX_RETAINED_BYTES: usize = 8 * 1024 * 1024;

/// External `grammars/` and `.scm` query locations for one worker-owned Tree-sitter registry.
#[derive(Clone, Debug)]
pub(crate) struct SyntaxEngineConfig {
    pub(crate) grammars_dir: PathBuf,
    pub(crate) queries_dir: PathBuf,
}

impl SyntaxEngineConfig {
    /// Creates an explicit configuration used by tests and isolated launchers.
    #[cfg(test)]
    pub(crate) fn new(grammars_dir: impl Into<PathBuf>, queries_dir: impl Into<PathBuf>) -> Self {
        Self {
            grammars_dir: grammars_dir.into(),
            queries_dir: queries_dir.into(),
        }
    }

    /// Resolves the production layout next to the running executable.
    pub(crate) fn default_dirs() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let grammars_dir = exe_dir.join("grammars");
        let external_queries = exe_dir.join("queries");
        let queries_dir = if external_queries.is_dir() {
            external_queries
        } else {
            exe_dir.join("assets").join("queries")
        };
        Self {
            grammars_dir,
            queries_dir,
        }
    }
}

struct RetainedDocument {
    ts_lang_id: &'static str,
    source: String,
    revision: u64,
    doc: TsDocument,
    last_used: u64,
}

/// Single-thread-owned Tree-sitter registry and bounded per-document tree cache.
pub(crate) struct TreeSitterWorker {
    registry: TsGrammarRegistry,
    docs: BTreeMap<DocumentId, RetainedDocument>,
    tick: u64,
    total_bytes: usize,
    #[cfg(test)]
    incremental_parses: u64,
    #[cfg(test)]
    full_parses: u64,
    #[cfg(test)]
    last_incremental_edits: usize,
    #[cfg(test)]
    last_used_envelope: bool,
}

impl TreeSitterWorker {
    /// Constructs the registry lazily; no DLL is loaded until the first matching job.
    pub(crate) fn new(config: SyntaxEngineConfig) -> Self {
        Self {
            registry: TsGrammarRegistry::new(config.grammars_dir, config.queries_dir),
            docs: BTreeMap::new(),
            tick: 0,
            total_bytes: 0,
            #[cfg(test)]
            incremental_parses: 0,
            #[cfg(test)]
            full_parses: 0,
            #[cfg(test)]
            last_incremental_edits: 0,
            #[cfg(test)]
            last_used_envelope: false,
        }
    }

    /// Processes one syntax job entirely on the worker thread.
    #[allow(
        clippy::too_many_lines,
        reason = "One worker pass handles readiness, incremental parse, range clamping, and chunked queries"
    )]
    pub(crate) fn process(
        &mut self,
        job: &SyntaxHighlightJob,
        source: &str,
        cancel: &AtomicBool,
    ) -> Vec<HighlightChunk> {
        if is_cancelled(cancel) {
            return Vec::new();
        }
        let Some(language) = job
            .language_override
            .map_or_else(|| Language::from_path(&job.path), kode_editor::LanguageResolution::language)
        else {
            self.drop_document(job.document_id);
            return fallback_chunks(job);
        };
        let Some(ts_lang_id) = treesitter_lang_id(language) else {
            self.drop_document(job.document_id);
            publish_ts_ready(language, false);
            return fallback_chunks(job);
        };
        let status = self.registry.ensure_loaded(ts_lang_id).clone();
        let ready = matches!(status, GrammarStatus::Ready { .. });
        publish_ts_ready(language, ready);
        if !ready || source.len() as u64 > MAX_SYNTAX_DOCUMENT_BYTES {
            self.drop_document(job.document_id);
            return fallback_chunks(job);
        }
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let already_current = self.docs.get(&job.document_id).is_some_and(|existing| {
            existing.ts_lang_id == ts_lang_id
                && existing.revision == job.revision
                && existing.source == source
        });
        if !already_current {
            let applied = self.apply_incremental(job, source, ts_lang_id, tick);
            if !applied && !self.full_parse(job, source, ts_lang_id, tick) {
                return fallback_chunks(job);
            }
        } else if let Some(existing) = self.docs.get_mut(&job.document_id) {
            existing.last_used = tick;
        }
        if is_cancelled(cancel) {
            return Vec::new();
        }
        let line_index = LineIndex::new(source);
        let mut chunks = Vec::with_capacity(job.ranges.len());
        let Self { registry, docs, .. } = self;
        let Some(retained) = docs.get(&job.document_id) else {
            return fallback_chunks(job);
        };
        for range in &job.ranges {
            let line_count = line_index.line_count();
            let start = range.start_line.min(line_count);
            let end = range.end_line.min(line_count).max(start);
            if start >= end {
                chunks.push(HighlightChunk::fallback(
                    job.document_id,
                    job.revision,
                    start,
                    start,
                ));
                continue;
            }
            let byte_start = line_index.starts[start as usize];
            let byte_end = if end as usize >= line_count as usize {
                source.len()
            } else {
                line_index.starts[end as usize]
            };
            let spans = query_spans_chunked(
                registry,
                ts_lang_id,
                &retained.doc,
                source,
                byte_start,
                byte_end,
            );
            if is_cancelled(cancel) {
                return Vec::new();
            }
            chunks.push(build_chunk(
                job,
                source,
                language,
                &line_index,
                start,
                end,
                &spans,
            ));
        }
        chunks
    }

    fn apply_incremental(
        &mut self,
        job: &SyntaxHighlightJob,
        source: &str,
        ts_lang_id: &'static str,
        tick: u64,
    ) -> bool {
        let Some(existing) = self.docs.get_mut(&job.document_id) else {
            return false;
        };
        if existing.ts_lang_id != ts_lang_id
            || existing.revision != job.base_revision
            || job.deltas.is_empty()
        {
            return false;
        }
        let Some(plan) = plan_incremental_edits(&existing.source, source, &job.deltas) else {
            return false;
        };
        let (edits_applied, used_envelope) = match plan {
            IncrementalPlan::Sequential(edits) => {
                let count = edits.len();
                for edit in edits {
                    existing.doc.edit(edit);
                }
                (count, false)
            }
            IncrementalPlan::Envelope(edit) => {
                existing.doc.edit(edit);
                (1, true)
            }
        };
        if !existing.doc.parse(source) {
            return false;
        }
        let old_len = existing.source.len();
        existing.source = source.to_owned();
        existing.revision = job.revision;
        existing.last_used = tick;
        self.total_bytes = self
            .total_bytes
            .saturating_sub(old_len)
            .saturating_add(source.len());
        #[cfg(test)]
        {
            self.incremental_parses = self.incremental_parses.saturating_add(1);
            self.last_incremental_edits = edits_applied;
            self.last_used_envelope = used_envelope;
        }
        #[cfg(not(test))]
        let _ = (edits_applied, used_envelope);
        self.evict_retained(job.document_id);
        true
    }

    fn full_parse(
        &mut self,
        job: &SyntaxHighlightJob,
        source: &str,
        ts_lang_id: &'static str,
        tick: u64,
    ) -> bool {
        let Some(mut doc) = self
            .registry
            .grammar(ts_lang_id)
            .and_then(|grammar| grammar.new_document())
        else {
            self.drop_document(job.document_id);
            return false;
        };
        if !doc.parse(source) {
            self.drop_document(job.document_id);
            return false;
        }
        self.drop_document(job.document_id);
        self.total_bytes = self.total_bytes.saturating_add(source.len());
        self.docs.insert(
            job.document_id,
            RetainedDocument {
                ts_lang_id,
                source: source.to_owned(),
                revision: job.revision,
                doc,
                last_used: tick,
            },
        );
        #[cfg(test)]
        {
            self.full_parses = self.full_parses.saturating_add(1);
        }
        self.evict_retained(job.document_id);
        true
    }

    fn drop_document(&mut self, document_id: DocumentId) {
        if let Some(removed) = self.docs.remove(&document_id) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.source.len());
        }
    }

    fn evict_retained(&mut self, keep: DocumentId) {
        while self.docs.len() > MAX_RETAINED_DOCS || self.total_bytes > MAX_RETAINED_BYTES {
            let victim = self
                .docs
                .iter()
                .filter(|(document_id, _)| **document_id != keep)
                .min_by_key(|(_, retained)| retained.last_used)
                .map(|(document_id, _)| *document_id);
            let Some(victim) = victim else {
                break;
            };
            self.drop_document(victim);
        }
    }

    /// Returns retained document count for lifecycle assertions.
    #[cfg(test)]
    pub(crate) fn retained_count(&self) -> usize {
        self.docs.len()
    }

    /// Returns retained source bytes for budget assertions.
    #[cfg(test)]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns parse-path counters proving incremental vs full-parse dispatch in tests.
    #[cfg(test)]
    pub(crate) const fn parse_counters(&self) -> (u64, u64, usize, bool) {
        (
            self.incremental_parses,
            self.full_parses,
            self.last_incremental_edits,
            self.last_used_envelope,
        )
    }
}

fn is_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(std::sync::atomic::Ordering::Acquire)
}

fn fallback_chunks(job: &SyntaxHighlightJob) -> Vec<HighlightChunk> {
    job.ranges
        .iter()
        .map(|range| {
            HighlightChunk::fallback(
                job.document_id,
                job.revision,
                range.start_line,
                range.end_line,
            )
        })
        .collect()
}

/// Returns the canonical `grammars/<id>.dll` stem for supported external grammars.
pub(crate) const fn treesitter_lang_id(lang: Language) -> Option<&'static str> {
    match lang {
        Language::Rust => Some("rust"),
        Language::Toml => Some("toml"),
        Language::Json => Some("json"),
        Language::Markdown => Some("markdown"),
        Language::TypeScript => Some("typescript"),
        Language::Tsx => Some("tsx"),
        Language::JavaScript | Language::Jsx => Some("javascript"),
        Language::Python => Some("python"),
        Language::Java => Some("java"),
        Language::C => Some("c"),
        Language::Cpp => Some("cpp"),
        Language::Shell => Some("bash"),
        Language::Yaml => Some("yaml"),
        Language::Html => Some("html"),
        _ => None,
    }
}

#[cfg(test)]
mod dd11_tests {
    use super::treesitter_lang_id;
    use super::super::syntax_engine_status;
    use super::publish_ts_ready;
    use kode_editor::{Language, TsGrammarRegistry};

    #[test]
    fn treesitter_maps_java_js_jsx_tsx_cpp_and_gracefully_falls_back() {
        assert_eq!(treesitter_lang_id(Language::Java), Some("java"));
        assert_eq!(treesitter_lang_id(Language::JavaScript), Some("javascript"));
        assert_eq!(treesitter_lang_id(Language::Jsx), Some("javascript"));
        assert_eq!(treesitter_lang_id(Language::Tsx), Some("tsx"));
        assert_eq!(treesitter_lang_id(Language::Cpp), Some("cpp"));

        // Verify absent DLL reports built-in fallback status cleanly.
        publish_ts_ready(Language::Cpp, false);
        assert_eq!(syntax_engine_status("C++"), "Built-in fallback");
        publish_ts_ready(Language::Cpp, true);
        assert_eq!(syntax_engine_status("C++"), "Tree-sitter");
        publish_ts_ready(Language::Cpp, false);

        // Verify all 4 new highlight query bundles exist on disk and compile against built DLLs.
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let queries_dir = manifest.join("assets/queries");
        let grammars_dir = manifest.join("../../target/debug/grammars");
        let samples = [
            ("java", "class App { public static void main(String[] args) { String s = \"hi\"; } }\n"),
            ("javascript", "const App = () => <div className=\"x\">{\"hi\"}</div>;\n"),
            ("tsx", "interface Props { title: string; } export const Card = (p: Props) => <span>{p.title}</span>;\n"),
            ("cpp", "#include <string>\nnamespace Core { constexpr int N = 1; auto s = \"ok\"; }\n"),
        ];
        for (lang, sample) in samples {
            let path = queries_dir.join(lang).join("highlights.scm");
            let content = std::fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("missing {}: {err}", path.display()));
            assert!(
                content.contains("@keyword") && content.contains("@string"),
                "query {lang}/highlights.scm is incomplete"
            );
            if grammars_dir.join(format!("{lang}.dll")).is_file() {
                let mut registry = TsGrammarRegistry::new(&grammars_dir, &queries_dir);
                let status = registry.ensure_loaded(lang).clone();
                assert!(
                    matches!(status, kode_editor::GrammarStatus::Ready { .. }),
                    "expected {lang}.dll + highlights.scm to compile cleanly, got {status:?}"
                );
                let mut doc = registry
                    .grammar(lang)
                    .and_then(|g| g.new_document())
                    .unwrap_or_else(|| panic!("new_document failed for {lang}"));
                assert!(doc.parse(sample), "parse failed for {lang}");
                let spans = registry.query_spans_with_injections(lang, &doc, sample, 0, sample.len());
                assert!(!spans.is_empty(), "expected non-empty highlight spans for {lang}");
            }
        }
    }
}
