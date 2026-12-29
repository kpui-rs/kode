// @author kongweiguang
#![deny(unsafe_code)]

//! Real bounded local completion, hover documentation, and signature-help extractors.
//!
//! Used directly by `input/diff_lsp_events.rs` (`Ctrl+Space`, `Ctrl+Q`, `Ctrl+P`) when no external
//! LSP server response is cached, avoiding empty stubs or hardcoded placeholder strings.

use std::collections::BTreeSet;

use kode_buffer::{ByteOffset, MAX_BOUNDED_WINDOW_BYTES};
use kode_lsp::CompletionEditItem;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::quick_open::extract_symbols;

/// Maximum completion candidates returned from the active buffer.
const MAX_LOCAL_COMPLETIONS: usize = 32;

/// Reads a bounded prefix window (`<= 256 KiB`) plus `(path, line, col)` from the active document.
fn active_bounded_source(controller: &KodeWorkbench) -> Option<(String, String, u64, u64)> {
    let tab = controller.active_tab()?;
    let path = tab.display_path().to_owned();
    let source = tab
        .buffer()
        .read_bounded_text_window(ByteOffset::ZERO, MAX_BOUNDED_WINDOW_BYTES)
        .ok()?;
    let (_, line, col) = controller
        .active_nav_location()
        .unwrap_or_else(|| (path.clone(), 1, 1));
    Some((path, source, line.max(1), col.max(1)))
}

/// Reads the identifier prefix and its UTF-8 byte start column on the active line.
#[must_use]
pub(super) fn current_completion_prefix_and_start(controller: &KodeWorkbench) -> (String, usize) {
    let Some((_path, source, line, col)) = active_bounded_source(controller) else {
        return (String::new(), 0);
    };
    let line_text = source
        .lines()
        .nth((line.saturating_sub(1)) as usize)
        .unwrap_or("");
    let prefix = word_before_col(line_text, col as usize);
    let col_byte = slice_before_col(line_text, col as usize).len();
    let start_col = col_byte.saturating_sub(prefix.len());
    (prefix.to_owned(), start_col)
}

/// Extracts real completion items from the active document symbols and identifiers.
#[must_use]
pub(super) fn build_local_completions(controller: &KodeWorkbench) -> Vec<CompletionEditItem> {
    let Some((path, source, line, col)) = active_bounded_source(controller) else {
        return Vec::new();
    };
    let line_text = source.lines().nth((line - 1) as usize).unwrap_or("");
    let prefix = word_before_col(line_text, col as usize);
    let prefix_lower = prefix.to_ascii_lowercase();
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();

    for sym in extract_symbols(&path, &source) {
        if items.len() >= MAX_LOCAL_COMPLETIONS {
            break;
        }
        if !prefix_lower.is_empty() && !sym.name.to_ascii_lowercase().starts_with(&prefix_lower) {
            continue;
        }
        if seen.insert(sym.name.clone()) {
            use crate::workbench_app::quick_open::SymbolKind;
            let kind = Some(match sym.kind {
                SymbolKind::Function | SymbolKind::Method => 3,
                SymbolKind::Struct => 22,
                SymbolKind::Enum => 13,
                SymbolKind::Trait | SymbolKind::Interface => 8,
                SymbolKind::Module => 9,
                SymbolKind::Const => 21,
                SymbolKind::Class => 7,
                SymbolKind::Type => 25,
                SymbolKind::Impl | SymbolKind::Heading => 6,
            });
            items.push(CompletionEditItem {
                label: sym.name,
                kind,
                detail: Some(format!("line {}", sym.line)),
                ..CompletionEditItem::default()
            });
        }
    }

    for token in source.split(|ch: char| !is_ident_char(ch)) {
        if items.len() >= MAX_LOCAL_COMPLETIONS {
            break;
        }
        if token.len() < 2 || token == prefix {
            continue;
        }
        if !prefix_lower.is_empty() && !token.to_ascii_lowercase().starts_with(&prefix_lower) {
            continue;
        }
        if seen.insert(token.to_owned()) {
            items.push(CompletionEditItem {
                label: token.to_owned(),
                detail: Some(path.clone()),
                ..CompletionEditItem::default()
            });
        }
    }
    items
}

/// Builds real hover documentation text from the symbol/line and preceding doc comments.
#[must_use]
pub(super) fn build_local_hover_doc(controller: &KodeWorkbench) -> Option<(String, u64, u64)> {
    let (path, source, line, col) = active_bounded_source(controller)?;
    let lines: Vec<&str> = source.lines().collect();
    let idx = (line - 1) as usize;
    let cur_line = lines.get(idx).copied().unwrap_or("").trim();
    let word = lines
        .get(idx)
        .map_or("", |l| word_at_col(l, col as usize))
        .trim();

    if !word.is_empty() {
        for sym in extract_symbols(&path, &source) {
            if sym.name == word {
                let def_idx = sym.line.saturating_sub(1) as usize;
                let doc = collect_leading_doc(&lines, def_idx);
                let def_line = lines.get(def_idx).copied().unwrap_or("").trim();
                let body = if doc.is_empty() {
                    format!("{def_line} ({path}:{})", sym.line)
                } else {
                    format!("{def_line}\n{doc}\n({path}:{})", sym.line)
                };
                return Some((body, line, col));
            }
        }
    }

    let doc = collect_leading_doc(&lines, idx);
    let summary = if !doc.is_empty() {
        format!("{cur_line}\n{doc}")
    } else if !cur_line.is_empty() {
        format!("{cur_line} ({path}:{line}:{col})")
    } else {
        format!("{path}:{line}:{col}")
    };
    Some((summary, line, col))
}

/// Extracts real enclosing call signatures and active parameter index from the active document.
#[must_use]
pub(super) fn build_local_signature_help(controller: &KodeWorkbench) -> (Vec<String>, usize) {
    let Some((_path, source, line, col)) = active_bounded_source(controller) else {
        return (Vec::new(), 0);
    };
    let line_text = source.lines().nth((line - 1) as usize).unwrap_or("");
    let prefix = slice_before_col(line_text, col as usize);
    let Some((call_name, active_param)) = enclosing_call(prefix) else {
        return (Vec::new(), 0);
    };
    let needle = format!("fn {call_name}(");
    let needle_alt = format!("def {call_name}(");
    let needle_js = format!("function {call_name}(");
    let mut sigs = Vec::new();
    for raw in source.lines() {
        let trimmed = raw.trim();
        if trimmed.contains(&needle)
            || trimmed.contains(&needle_alt)
            || trimmed.contains(&needle_js)
        {
            sigs.push(trimmed.trim_end_matches('{').trim().to_owned());
            if sigs.len() >= 4 {
                break;
            }
        }
    }
    if sigs.is_empty() {
        sigs.push(format!("{call_name}(...)"));
    }
    (sigs, active_param)
}

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn slice_before_col(line: &str, col_1based: usize) -> &str {
    let byte = line
        .char_indices()
        .nth(col_1based.saturating_sub(1))
        .map_or(line.len(), |(i, _)| i);
    &line[..byte]
}

fn word_before_col(line: &str, col_1based: usize) -> &str {
    let prefix = slice_before_col(line, col_1based);
    let start = prefix
        .rfind(|ch: char| !is_ident_char(ch))
        .map_or(0, |idx| {
            idx + prefix[idx..].chars().next().map_or(1, char::len_utf8)
        });
    &prefix[start..]
}

fn word_at_col(line: &str, col_1based: usize) -> &str {
    let byte = line
        .char_indices()
        .nth(col_1based.saturating_sub(1))
        .map_or(line.len(), |(i, _)| i);
    let start = line[..byte]
        .rfind(|ch: char| !is_ident_char(ch))
        .map_or(0, |idx| {
            idx + line[idx..].chars().next().map_or(1, char::len_utf8)
        });
    let end = line[byte..]
        .find(|ch: char| !is_ident_char(ch))
        .map_or(line.len(), |rel| byte + rel);
    &line[start..end]
}

fn collect_leading_doc(lines: &[&str], def_idx: usize) -> String {
    let mut collected = Vec::new();
    let mut cur = def_idx;
    while cur > 0 {
        cur -= 1;
        let trimmed = lines[cur].trim();
        if let Some(rest) = trimmed
            .strip_prefix("///")
            .or_else(|| trimmed.strip_prefix("//"))
            .or_else(|| trimmed.strip_prefix('#'))
        {
            collected.push(rest.trim().to_owned());
            if collected.len() >= 3 {
                break;
            }
        } else {
            break;
        }
    }
    collected.reverse();
    collected.join(" ")
}

fn enclosing_call(prefix: &str) -> Option<(&str, usize)> {
    let mut depth = 0_usize;
    let mut commas = 0_usize;
    let mut open_idx = None;
    for (idx, ch) in prefix.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    open_idx = Some(idx);
                    break;
                }
                depth -= 1;
            }
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    let open = open_idx?;
    let before = prefix[..open].trim_end();
    let start = before
        .rfind(|ch: char| !is_ident_char(ch))
        .map_or(0, |idx| {
            idx + before[idx..].chars().next().map_or(1, char::len_utf8)
        });
    let name = &before[start..];
    (!name.is_empty()).then_some((name, commas))
}
