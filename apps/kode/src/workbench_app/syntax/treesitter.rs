// @author kongweiguang

//! Lazy Helix-style `grammars/<lang>.dll` bridge with bounded per-buffer incremental `TsDocument`
//! caching so multi-line edits reuse `ts_tree_edit` instead of spawning a parser per line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use kode_editor::{
    GrammarStatus, HighlightSpan, Language, MAX_QUERY_RANGE_BYTES, TsDocument, TsGrammarRegistry,
    TsInputEdit, TsPoint,
};

const MAX_CACHED_TS_DOCS: usize = 8;
const MAX_CACHED_TS_BYTES: usize = 4 * 1024 * 1024;

struct CachedTsDoc {
    lang_id: &'static str,
    source: String,
    doc: TsDocument,
    last_used: u64,
}

#[derive(Default)]
struct TsDocCache {
    docs: BTreeMap<String, CachedTsDoc>,
    tick: u64,
    total_bytes: usize,
}

impl TsDocCache {
    fn highlight_window(
        &mut self,
        registry: &mut TsGrammarRegistry,
        path: &str,
        lang_id: &'static str,
        lines: &[String],
    ) -> Option<Vec<Vec<HighlightSpan>>> {
        if !matches!(registry.ensure_loaded(lang_id), GrammarStatus::Ready { .. }) {
            return None;
        }
        let grammar = registry.grammar(lang_id)?;
        let mut full = String::with_capacity(lines.iter().map(|l| l.len() + 1).sum());
        let mut line_starts = Vec::with_capacity(lines.len());
        for line in lines {
            line_starts.push(full.len());
            full.push_str(line);
            full.push('\n');
        }
        if full.len() > MAX_CACHED_TS_BYTES {
            return None;
        }
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let entry = if let Some(existing) = self.docs.get_mut(path)
            && existing.lang_id == lang_id
        {
            if existing.source != full {
                let edit = compute_single_edit(&existing.source, &full);
                existing.doc.edit(edit);
                if !existing.doc.parse(&full) {
                    return None;
                }
                self.total_bytes = self
                    .total_bytes
                    .saturating_sub(existing.source.len())
                    .saturating_add(full.len());
                existing.source = full;
            }
            existing.last_used = tick;
            existing
        } else {
            self.evict_for(path, full.len());
            let mut doc = grammar.new_document()?;
            if !doc.parse(&full) {
                return None;
            }
            self.total_bytes = self.total_bytes.saturating_add(full.len());
            self.docs.insert(
                path.to_owned(),
                CachedTsDoc {
                    lang_id,
                    source: full,
                    doc,
                    last_used: tick,
                },
            );
            self.docs.get_mut(path)?
        };
        let query_end = entry.source.len().min(MAX_QUERY_RANGE_BYTES);
        let spans =
            registry.query_spans_with_injections(lang_id, &entry.doc, &entry.source, 0, query_end);
        Some(slice_spans_to_lines(&spans, &line_starts, lines))
    }

    fn evict_for(&mut self, incoming_path: &str, incoming_bytes: usize) {
        if let Some(prev) = self.docs.remove(incoming_path) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.source.len());
        }
        while self.docs.len() >= MAX_CACHED_TS_DOCS
            || (self.total_bytes.saturating_add(incoming_bytes) > MAX_CACHED_TS_BYTES
                && !self.docs.is_empty())
        {
            let oldest = self
                .docs
                .iter()
                .min_by_key(|(_, doc)| doc.last_used)
                .map(|(k, _)| k.clone());
            let Some(key) = oldest else { break };
            if let Some(removed) = self.docs.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.source.len());
            }
        }
    }
}

struct SharedState {
    registry: TsGrammarRegistry,
    cache: TsDocCache,
}

fn shared_state() -> &'static Mutex<SharedState> {
    static STATE: OnceLock<Mutex<SharedState>> = OnceLock::new();
    STATE.get_or_init(|| {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let grammars = exe_dir.join("grammars");
        let queries = {
            let external = exe_dir.join("queries");
            if external.is_dir() {
                external
            } else {
                exe_dir.join("assets").join("queries")
            }
        };
        Mutex::new(SharedState {
            registry: TsGrammarRegistry::new(grammars, queries),
            cache: TsDocCache::default(),
        })
    })
}

/// Incrementally highlights a multi-line window using a cached per-buffer `TsDocument`.
pub(super) fn highlight_window(
    path: &str,
    lang: Language,
    lines: &[String],
) -> Option<Vec<Vec<HighlightSpan>>> {
    let ts_id = treesitter_lang_id(lang)?;
    let mut state = shared_state().lock().ok()?;
    let SharedState { registry, cache } = &mut *state;
    cache.highlight_window(registry, path, ts_id, lines)
}

/// Highlights one standalone line via the shared `TsGrammarRegistry` when its DLL is ready.
///
/// Shares `shared_state()` with `highlight_window` so grammar DLLs are never loaded twice.
pub(super) fn highlight_line(lang: Language, line: &str) -> Option<Vec<HighlightSpan>> {
    let ts_id = treesitter_lang_id(lang)?;
    let mut state = shared_state().lock().ok()?;
    if !matches!(
        state.registry.ensure_loaded(ts_id),
        GrammarStatus::Ready { .. }
    ) {
        return None;
    }
    let mut doc = state.registry.grammar(ts_id)?.new_document()?;
    if !doc.parse(line) {
        return None;
    }
    Some(state.registry.query_spans_with_injections(ts_id, &doc, line, 0, line.len()))
}

/// Returns the canonical `grammars/<id>.dll` stem for the 10 first-batch languages.
pub(super) const fn treesitter_lang_id(lang: Language) -> Option<&'static str> {
    match lang {
        Language::Rust => Some("rust"),
        Language::Toml => Some("toml"),
        Language::Json => Some("json"),
        Language::Markdown => Some("markdown"),
        Language::TypeScript => Some("typescript"),
        Language::Python => Some("python"),
        Language::C => Some("c"),
        Language::Shell => Some("bash"),
        Language::Yaml => Some("yaml"),
        Language::Html => Some("html"),
        _ => None,
    }
}

/// Returns `(fluent_key, is_fallback)` describing the active syntax backend for `lang`.
pub(crate) fn backend_status_for_language(lang: Option<Language>) -> (&'static str, bool) {
    let Some(ts_id) = lang.and_then(treesitter_lang_id) else {
        return ("syntax-backend-builtin", false);
    };
    let status = match shared_state().lock() {
        Ok(mut state) => state.registry.ensure_loaded(ts_id).clone(),
        Err(_) => return ("syntax-backend-fallback-error", true),
    };
    let is_fallback = !matches!(status, GrammarStatus::Ready { .. });
    (status.statusbar_key(), is_fallback)
}

fn compute_single_edit(old: &str, new: &str) -> TsInputEdit {
    let old_b = old.as_bytes();
    let new_b = new.as_bytes();
    let mut prefix = 0usize;
    let min_len = old_b.len().min(new_b.len());
    while prefix < min_len && old_b[prefix] == new_b[prefix] {
        prefix += 1;
    }
    let mut old_end = old_b.len();
    let mut new_end = new_b.len();
    while old_end > prefix && new_end > prefix && old_b[old_end - 1] == new_b[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    TsInputEdit {
        start_byte: prefix as u32,
        old_end_byte: old_end as u32,
        new_end_byte: new_end as u32,
        start_point: byte_to_point(&old_b[..prefix]),
        old_end_point: byte_to_point(&old_b[..old_end]),
        new_end_point: byte_to_point(&new_b[..new_end]),
    }
}

fn byte_to_point(bytes: &[u8]) -> TsPoint {
    let mut row = 0u32;
    let mut last_nl = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            row += 1;
            last_nl = idx + 1;
        }
    }
    TsPoint {
        row,
        column: (bytes.len() - last_nl) as u32,
    }
}

fn slice_spans_to_lines(
    spans: &[HighlightSpan],
    line_starts: &[usize],
    lines: &[String],
) -> Vec<Vec<HighlightSpan>> {
    let mut per_line = vec![Vec::new(); lines.len()];
    for span in spans {
        let s = span.start_byte as usize;
        let e = span.end_byte as usize;
        let first = line_starts.partition_point(|&start| start <= s).saturating_sub(1);
        for (idx, line) in lines.iter().enumerate().skip(first) {
            let ls = line_starts[idx];
            let le = ls + line.len();
            if ls >= e {
                break;
            }
            let cs = s.max(ls);
            let ce = e.min(le);
            if ce > cs {
                per_line[idx].push(HighlightSpan::new(
                    (cs - ls) as u32,
                    (ce - ls) as u32,
                    span.token_kind,
                    span.flags,
                ));
            }
        }
    }
    per_line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_edit_computes_exact_byte_and_point_delta() {
        let edit = compute_single_edit("fn main() {\n    let x = 1;\n}\n", "fn main() {\n    let x = 42;\n}\n");
        assert_eq!(edit.start_byte, 24);
        assert_eq!(edit.old_end_byte, 25);
        assert_eq!(edit.new_end_byte, 26);
        assert_eq!(edit.start_point, TsPoint { row: 1, column: 12 });
    }

    #[test]
    fn slice_spans_splits_multiline_comment_cleanly() {
        let lines = vec!["/* a".to_owned(), "b */".to_owned()];
        let starts = [0usize, 5usize];
        let spans = [HighlightSpan::new(0, 9, kode_editor::TOKEN_COMMENT, 0)];
        let sliced = slice_spans_to_lines(&spans, &starts, &lines);
        assert_eq!(sliced[0], vec![HighlightSpan::new(0, 4, kode_editor::TOKEN_COMMENT, 0)]);
        assert_eq!(sliced[1], vec![HighlightSpan::new(0, 4, kode_editor::TOKEN_COMMENT, 0)]);
    }
}
