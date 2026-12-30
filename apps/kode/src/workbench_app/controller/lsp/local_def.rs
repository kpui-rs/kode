// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-LSP AST-backed local and workspace definition resolver for `F12` / `Ctrl+Click`.
//!
//! Priority 1 scans the active document using the workbench's comment-aware symbol extractors
//! (plus Rust `static` declarations). Priority 2 performs a bounded, gitignore-aware workspace
//! walk across compatible language extensions so the UI never blocks on large repositories.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use kode_core::workspace::GitignoreMatcher;
use kode_lsp::NavLocation;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::lsp::real_ops::async_navigation::NavigationTarget;
use crate::workbench_app::quick_open::symbols::SymbolLanguage;
use crate::workbench_app::quick_open::{OutlineSymbol, SymbolKind, extract_symbols};

/// Maximum workspace files inspected during a fallback definition scan.
const MAX_SCAN_FILES: usize = 1_500;
/// Maximum cumulative bytes read from disk during a fallback definition scan.
const MAX_SCAN_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum bytes read from any single candidate source file.
const MAX_FILE_BYTES: u64 = 512 * 1024;
/// Maximum definition targets returned to the navigation handler / picker.
const MAX_RESULTS: usize = 24;
/// Maximum preview line length matching the LSP navigation picker.
const MAX_PREVIEW_CHARS: usize = 100;

/// Resolves definition targets for the identifier at `byte_offset` in the active document.
#[must_use]
pub(crate) fn resolve_for_controller(
    controller: &KodeWorkbench,
    byte_offset: u64,
) -> Vec<NavigationTarget> {
    let Some(origin) = controller.lsp_origin_at_offset(byte_offset) else {
        return Vec::new();
    };
    let Some((source, _rev)) = controller.active_document_snapshot() else {
        return Vec::new();
    };
    let root_str = controller.workspace_root_str();
    let root = Path::new(&root_str);
    resolve_local_definitions(root, &origin.path, &source, origin.line, origin.col)
}

/// Resolves definition targets inside `active_source` first, then across compatible workspace files.
///
/// `cursor_line` and `cursor_col` are 1-based (`cursor_col` is a UTF-8 byte column within the line).
#[must_use]
pub(crate) fn resolve_local_definitions(
    root: &Path,
    active_path: &str,
    active_source: &str,
    cursor_line: u64,
    cursor_col: u64,
) -> Vec<NavigationTarget> {
    let Some(ident) = identifier_at_byte_col(active_source, cursor_line, cursor_col) else {
        return Vec::new();
    };
    let active_lang = SymbolLanguage::from_path(active_path);

    // Priority 1: Active file declarations (skipping the exact line if caret sits on it).
    let active_hits = find_symbol_matches(active_path, active_source, &ident, Some(cursor_line));
    if !active_hits.is_empty() {
        return active_hits;
    }

    // Priority 2: Bounded gitignore-aware workspace fallback across compatible extensions.
    if active_lang == SymbolLanguage::Unknown || !root.is_dir() {
        return Vec::new();
    }
    let active_norm = normalize_rel_path(active_path);
    scan_workspace_definitions(root, &active_norm, active_lang, &ident)
}

/// Extracts the Unicode identifier covering 1-based `(line, byte_col)` in `source`.
#[must_use]
pub(crate) fn identifier_at_byte_col(source: &str, line: u64, byte_col: u64) -> Option<String> {
    let raw_line = source.split('\n').nth(line.saturating_sub(1) as usize)?;
    let line_text = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let max_idx = line_text.len();
    if max_idx == 0 {
        return None;
    }
    let raw_col = usize::try_from(byte_col.saturating_sub(1)).ok()?;
    let probe = clamp_to_char_boundary(line_text, raw_col.min(max_idx));
    let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_';

    // Allow caret immediately at the end of an identifier (common after typing or F12).
    let anchor = if probe < max_idx && line_text[probe..].chars().next().is_some_and(is_ident) {
        probe
    } else if probe > 0 {
        let prev = prev_char_boundary(line_text, probe);
        if line_text[prev..].chars().next().is_some_and(is_ident) {
            prev
        } else {
            return None;
        }
    } else {
        return None;
    };

    let start = line_text[..anchor]
        .char_indices()
        .rev()
        .find(|(_, ch)| !is_ident(*ch))
        .map_or(0, |(idx, ch)| idx + ch.len_utf8());
    let end = line_text[anchor..]
        .char_indices()
        .find(|(_, ch)| !is_ident(*ch))
        .map_or(max_idx, |(rel, _)| anchor + rel);
    let word = &line_text[start..end];
    if word.is_empty() || word.chars().all(|ch| ch.is_ascii_digit()) {
        None
    } else {
        Some(word.to_owned())
    }
}

/// Finds matching declarations in `source`, preferring primary declarations over `impl` blocks.
fn find_symbol_matches(
    path: &str,
    source: &str,
    ident: &str,
    skip_line: Option<u64>,
) -> Vec<NavigationTarget> {
    if !source.contains(ident) {
        return Vec::new();
    }
    let mut symbols = extract_symbols(path, source);
    if SymbolLanguage::from_path(path) == SymbolLanguage::Rust {
        append_rust_statics(source, &mut symbols);
    }

    let mut primary = Vec::new();
    let mut impls = Vec::new();
    for sym in symbols {
        if sym.name != ident {
            continue;
        }
        if skip_line.is_some_and(|line| sym.line == line) {
            continue;
        }
        let target = symbol_to_target(path, source, &sym);
        if sym.kind == SymbolKind::Impl {
            impls.push(target);
        } else {
            primary.push(target);
        }
    }
    let mut chosen = if !primary.is_empty() { primary } else { impls };
    chosen.truncate(MAX_RESULTS);
    chosen
}

/// Supplements Rust outline extraction with `static` item declarations (e.g. `pub static FOO:`).
fn append_rust_statics(source: &str, out: &mut Vec<OutlineSymbol>) {
    let mut line_start_byte = 0_usize;
    let mut in_block_comment = false;
    for (idx, raw_line) in source.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let code = strip_comment_fragment(line, &mut in_block_comment);
        if let Some(name) = parse_rust_static_name(code) {
            let col_byte = find_whole_word(line, &name).unwrap_or(0);
            out.push(OutlineSymbol {
                name,
                kind: SymbolKind::Const,
                line: (idx + 1) as u64,
                col: (col_byte + 1) as u64,
                byte_offset: line_start_byte.saturating_add(col_byte),
                detail: "static".to_owned(),
            });
        }
        line_start_byte = line_start_byte.saturating_add(raw_line.len() + 1);
    }
}

/// Extracts the identifier name from a Rust `static [mut] NAME:` declaration line.
fn parse_rust_static_name(code: &str) -> Option<String> {
    let mut rest = code.trim_start();
    if let Some(after_pub) = strip_keyword(rest, "pub") {
        let after_pub = after_pub.trim_start();
        rest = if let Some(inside) = after_pub.strip_prefix('(') {
            inside.split_once(')')?.1.trim_start()
        } else {
            after_pub
        };
    }
    let mut after_static = strip_keyword(rest, "static")?.trim_start();
    if let Some(after_mut) = strip_keyword(after_static, "mut") {
        after_static = after_mut.trim_start();
    }
    let name: String = after_static
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect();
    if name.is_empty() { None } else { Some(name) }
}

/// Strips `/* ... */` and `//` comment segments for lightweight Rust `static` detection.
fn strip_comment_fragment<'a>(line: &'a str, in_block_comment: &mut bool) -> &'a str {
    let mut work = line;
    if *in_block_comment {
        let Some((_, after)) = work.split_once("*/") else {
            return "";
        };
        *in_block_comment = false;
        work = after;
    }
    if let Some(open) = work.find("/*") {
        if !work[open + 2..].contains("*/") {
            *in_block_comment = true;
        }
        work = &work[..open];
    }
    work.split("//").next().unwrap_or("")
}

/// Performs a bounded, depth-first gitignore-aware scan across compatible workspace source files.
fn scan_workspace_definitions(
    root: &Path,
    active_norm: &str,
    active_lang: SymbolLanguage,
    ident: &str,
) -> Vec<NavigationTarget> {
    let mut matcher = GitignoreMatcher::new();
    let mut stack = vec![String::new()];
    let mut visited_files = 0_usize;
    let mut scanned_bytes = 0_u64;
    let mut results = Vec::new();
    let mut seen_locs = BTreeSet::new();
    let active_lower = normalize_case(active_norm);

    while let Some(dir_rel) = stack.pop() {
        if scan_budget_exhausted(visited_files, scanned_bytes, results.len()) {
            break;
        }
        let dir_path = if dir_rel.is_empty() { root.to_path_buf() } else { root.join(&dir_rel) };
        load_gitignore_if_present(&mut matcher, &dir_rel, &dir_path);
        let (subdirs, files) = collect_dir_entries(&mut matcher, &dir_rel, &dir_path);
        for sub in subdirs.into_iter().rev() {
            stack.push(sub);
        }
        for (rel, full_path) in files {
            if scan_budget_exhausted(visited_files, scanned_bytes, results.len()) {
                break;
            }
            if normalize_case(&rel) == active_lower
                || !languages_compatible(active_lang, SymbolLanguage::from_path(&rel))
            {
                continue;
            }
            let Some(text) = read_bounded_utf8(&full_path, &mut scanned_bytes) else {
                continue;
            };
            visited_files = visited_files.saturating_add(1);
            for target in find_symbol_matches(&rel, &text, ident, None) {
                let key = (normalize_case(&target.location.path), target.location.line, target.location.col);
                if seen_locs.insert(key) {
                    results.push(target);
                    if results.len() >= MAX_RESULTS {
                        break;
                    }
                }
            }
        }
    }
    results
}

const fn scan_budget_exhausted(visited_files: usize, scanned_bytes: u64, result_count: usize) -> bool {
    visited_files >= MAX_SCAN_FILES || scanned_bytes >= MAX_SCAN_BYTES || result_count >= MAX_RESULTS
}

/// Lists non-ignored subdirectories and files under `dir_path` in deterministic sorted order.
fn collect_dir_entries(
    matcher: &mut GitignoreMatcher,
    dir_rel: &str,
    dir_path: &Path,
) -> (Vec<String>, Vec<(String, std::path::PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir_path) else {
        return (Vec::new(), Vec::new());
    };
    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if dir_rel.is_empty() { name.clone() } else { format!("{dir_rel}/{name}") };
        if ft.is_dir() {
            if !kode_core::file_index::is_pruned_walk_dir(&name) && !matcher.is_ignored(&rel, true) {
                subdirs.push(rel);
            }
        } else if ft.is_file() && !matcher.is_ignored(&rel, false) {
            files.push((rel, entry.path()));
        }
    }
    subdirs.sort();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    (subdirs, files)
}

/// Loads `.gitignore` rules from `dir_path` into `matcher` when readable.
fn load_gitignore_if_present(matcher: &mut GitignoreMatcher, dir_rel: &str, dir_path: &Path) {
    let ignore_path = dir_path.join(".gitignore");
    if let Ok(contents) = std::fs::read_to_string(ignore_path) {
        let _ = matcher.add_file(dir_rel, &contents);
    }
}

/// Reads up to `MAX_FILE_BYTES` as UTF-8 while enforcing the cumulative scan byte budget.
fn read_bounded_utf8(path: &Path, scanned_bytes: &mut u64) -> Option<String> {
    let remaining = MAX_SCAN_BYTES.saturating_sub(*scanned_bytes);
    if remaining == 0 {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE_BYTES || meta.len() == 0 {
        return None;
    }
    let limit = meta.len().min(remaining).min(MAX_FILE_BYTES);
    let file = File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(limit.min(64 * 1024) as usize);
    file.take(limit).read_to_end(&mut bytes).ok()?;
    *scanned_bytes = scanned_bytes.saturating_add(bytes.len() as u64);
    String::from_utf8(bytes).ok()
}

/// Reports whether a candidate file extension can define symbols referenced by `active`.
const fn languages_compatible(active: SymbolLanguage, candidate: SymbolLanguage) -> bool {
    use SymbolLanguage::{C, Cpp, Java, JavaScript, Kotlin, TypeScript, Unknown};
    if matches!(active, Unknown) || matches!(candidate, Unknown) {
        return false;
    }
    if matches!((active, candidate), (JavaScript, TypeScript) | (TypeScript, JavaScript)) {
        return true;
    }
    if matches!((active, candidate), (C, Cpp) | (Cpp, C)) {
        return true;
    }
    if matches!((active, candidate), (Java, Kotlin) | (Kotlin, Java)) {
        return true;
    }
    discriminant_eq(active, candidate)
}

const fn discriminant_eq(a: SymbolLanguage, b: SymbolLanguage) -> bool {
    matches!(
        (a, b),
        (SymbolLanguage::Rust, SymbolLanguage::Rust)
            | (SymbolLanguage::JavaScript, SymbolLanguage::JavaScript)
            | (SymbolLanguage::TypeScript, SymbolLanguage::TypeScript)
            | (SymbolLanguage::Python, SymbolLanguage::Python)
            | (SymbolLanguage::Java, SymbolLanguage::Java)
            | (SymbolLanguage::Kotlin, SymbolLanguage::Kotlin)
            | (SymbolLanguage::Go, SymbolLanguage::Go)
            | (SymbolLanguage::C, SymbolLanguage::C)
            | (SymbolLanguage::Cpp, SymbolLanguage::Cpp)
            | (SymbolLanguage::Markdown, SymbolLanguage::Markdown)
    )
}

fn symbol_to_target(path: &str, source: &str, sym: &OutlineSymbol) -> NavigationTarget {
    let preview = source
        .split('\n')
        .nth(sym.line.saturating_sub(1) as usize)
        .map(|line| {
            line.strip_suffix('\r')
                .unwrap_or(line)
                .trim()
                .chars()
                .take(MAX_PREVIEW_CHARS)
                .collect::<String>()
        })
        .unwrap_or_default();
    NavigationTarget {
        location: NavLocation::new(normalize_rel_path(path), sym.line, sym.col),
        preview,
    }
}

fn strip_keyword<'a>(input: &'a str, kw: &str) -> Option<&'a str> {
    let rest = input.strip_prefix(kw)?;
    match rest.chars().next() {
        None => Some(rest),
        Some(ch) if ch.is_whitespace() => Some(rest),
        Some(_) => None,
    }
}

fn find_whole_word(line: &str, ident: &str) -> Option<usize> {
    let mut start = 0_usize;
    while let Some(rel) = line[start..].find(ident) {
        let pos = start + rel;
        let end = pos + ident.len();
        let left_ok = line[..pos]
            .chars()
            .next_back()
            .is_none_or(|ch| !(ch.is_alphanumeric() || ch == '_'));
        let right_ok = line[end..]
            .chars()
            .next()
            .is_none_or(|ch| !(ch.is_alphanumeric() || ch == '_'));
        if left_ok && right_ok {
            return Some(pos);
        }
        start = pos + ident.len().max(1);
    }
    None
}

fn clamp_to_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn prev_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.saturating_sub(1).min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn normalize_rel_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    replaced.strip_prefix("./").unwrap_or(&replaced).to_owned()
}

fn normalize_case(path: &str) -> String {
    if cfg!(windows) {
        path.to_ascii_lowercase()
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
#[path = "local_def_tests.rs"]
mod tests;
