// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-regex per-language declaration parsers for `@` outline symbol extraction.

use super::symbols::SymbolLanguage;
use super::{OutlineSymbol, SymbolKind};

/// Parses ATX headings in Markdown while skipping lines inside fenced code blocks.
pub(super) fn parse_markdown_line(
    line: &str,
    line_no: u64,
    line_start_byte: usize,
    fence_char: &mut Option<char>,
    out: &mut Vec<OutlineSymbol>,
) {
    let trimmed = line.trim_start();
    if let Some(marker) = *fence_char {
        if trimmed.len() >= 3 && trimmed.chars().take(3).all(|ch| ch == marker) {
            *fence_char = None;
        }
        return;
    }
    if trimmed.starts_with("```") {
        *fence_char = Some('`');
        return;
    }
    if trimmed.starts_with("~~~") {
        *fence_char = Some('~');
        return;
    }
    let hashes = trimmed.chars().take_while(|&ch| ch == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let title = rest.trim().trim_end_matches('#').trim();
            if !title.is_empty() {
                let col_byte = line.find(title).unwrap_or(0);
                out.push(OutlineSymbol {
                    name: title.to_owned(),
                    kind: SymbolKind::Heading,
                    line: line_no,
                    col: (col_byte + 1) as u64,
                    byte_offset: line_start_byte.saturating_add(col_byte),
                    detail: format!("H{hashes}"),
                });
            }
        }
    }
}

/// Dispatches one comment-stripped line to its language parser.
pub(super) fn parse_code_line(
    lang: SymbolLanguage,
    code: &str,
    original_line: &str,
    line_no: u64,
    line_start_byte: usize,
    out: &mut Vec<OutlineSymbol>,
) {
    let parsed = match lang {
        SymbolLanguage::Rust => parse_rust(code),
        SymbolLanguage::JavaScript | SymbolLanguage::TypeScript => parse_js_ts(code),
        SymbolLanguage::Python => parse_python(code),
        SymbolLanguage::Java | SymbolLanguage::Kotlin => parse_java_kotlin(code),
        SymbolLanguage::Go => parse_go(code),
        SymbolLanguage::C | SymbolLanguage::Cpp => parse_c_cpp(code),
        SymbolLanguage::Markdown | SymbolLanguage::Unknown => None,
    };
    if let Some((kind, name, detail)) = parsed {
        let col_byte = find_ident_byte(original_line, &name).unwrap_or(0);
        out.push(OutlineSymbol {
            name,
            kind,
            line: line_no,
            col: (col_byte + 1) as u64,
            byte_offset: line_start_byte.saturating_add(col_byte),
            detail,
        });
    }
}

/// Strips single-line and block comments for C-family and Python languages.
pub(super) fn strip_line_comments<'a>(
    line: &'a str,
    lang: SymbolLanguage,
    in_block_comment: &mut bool,
) -> &'a str {
    if lang == SymbolLanguage::Python {
        return line.split('#').next().unwrap_or("");
    }
    let mut work = line;
    if *in_block_comment {
        let Some((_, after)) = work.split_once("*/") else {
            return "";
        };
        *in_block_comment = false;
        work = after;
    }
    if let Some(open) = work.find("/*") {
        if work[open + 2..].contains("*/") {
            work = &work[..open];
        } else {
            *in_block_comment = true;
            work = &work[..open];
        }
    }
    work.split("//").next().unwrap_or("")
}

/// Extracts Rust items (`fn`, `struct`, `enum`, `trait`, `impl`, `mod`, `const`, `type`).
fn parse_rust(line: &str) -> Option<(SymbolKind, String, String)> {
    let mut rest = line.trim_start();
    loop {
        if let Some(after) = strip_rust_visibility(rest) {
            rest = after.trim_start();
        } else if let Some(after) = strip_kw(rest, "async")
            .or_else(|| strip_kw(rest, "unsafe"))
            .or_else(|| strip_kw(rest, "default"))
        {
            rest = after.trim_start();
        } else if let Some(after) = strip_extern_prefix(rest) {
            rest = after.trim_start();
        } else if let Some(after) = strip_kw(rest, "const") {
            let after_trim = after.trim_start();
            if strip_kw(after_trim, "fn").is_some() {
                rest = after_trim;
            } else {
                let name = take_ident(after_trim)?;
                return Some((SymbolKind::Const, name, "const".to_owned()));
            }
        } else {
            break;
        }
    }
    if let Some((kind, name, detail)) = match_named_keyword(
        rest,
        &[
            ("fn", SymbolKind::Function),
            ("struct", SymbolKind::Struct),
            ("enum", SymbolKind::Enum),
            ("trait", SymbolKind::Trait),
            ("mod", SymbolKind::Module),
            ("type", SymbolKind::Type),
        ],
    ) {
        return Some((kind, name, detail));
    }
    let after = strip_kw(rest, "impl")?;
    let target = after.trim().trim_end_matches('{').trim();
    let target = strip_generics(target).trim();
    if target.is_empty() {
        return None;
    }
    let name = target.split_whitespace().next().map(str::to_owned)?;
    Some((SymbolKind::Impl, name, target.to_owned()))
}

/// Extracts `JavaScript` and `TypeScript` declarations including `export` variants.
fn parse_js_ts(line: &str) -> Option<(SymbolKind, String, String)> {
    let raw_trimmed = line.trim_start();
    let mut rest = raw_trimmed;
    for prefix in ["export", "default", "declare", "async", "abstract"] {
        if let Some(after) = strip_kw(rest, prefix) {
            rest = after.trim_start();
        }
    }
    if let Some(after) = strip_kw(rest, "function") {
        let after = after.trim_start().trim_start_matches('*').trim_start();
        let name = take_ident(after)?;
        return Some((SymbolKind::Function, name, "function".to_owned()));
    }
    if let Some(hit) = match_named_keyword(
        rest,
        &[
            ("class", SymbolKind::Class),
            ("interface", SymbolKind::Interface),
            ("type", SymbolKind::Type),
            ("enum", SymbolKind::Enum),
        ],
    ) {
        return Some(hit);
    }
    if raw_trimmed.starts_with("export ")
        && let Some(after) = strip_kw(rest, "const")
    {
        let name = take_ident(after.trim_start())?;
        return Some((SymbolKind::Const, name, "export const".to_owned()));
    }
    None
}

/// Extracts Python `def`, `async def`, and `class` declarations.
fn parse_python(line: &str) -> Option<(SymbolKind, String, String)> {
    let indent = line.len().saturating_sub(line.trim_start().len());
    let mut rest = line.trim_start();
    if let Some(after) = strip_kw(rest, "async") {
        rest = after.trim_start();
    }
    if let Some(after) = strip_kw(rest, "def") {
        let name = take_ident(after.trim_start())?;
        let (kind, detail) = if indent > 0 {
            (SymbolKind::Method, "method")
        } else {
            (SymbolKind::Function, "def")
        };
        return Some((kind, name, detail.to_owned()));
    }
    if let Some(after) = strip_kw(rest, "class") {
        let name = take_ident(after.trim_start())?;
        return Some((SymbolKind::Class, name, "class".to_owned()));
    }
    None
}

/// Extracts Java and Kotlin types and Kotlin `fun` declarations.
fn parse_java_kotlin(line: &str) -> Option<(SymbolKind, String, String)> {
    let mut rest = line.trim_start();
    if rest.starts_with('@') {
        return None;
    }
    const MODS: &[&str] = &[
        "public",
        "private",
        "protected",
        "internal",
        "static",
        "final",
        "abstract",
        "open",
        "sealed",
        "data",
        "inline",
        "suspend",
        "override",
        "operator",
        "infix",
    ];
    loop {
        let mut stripped = false;
        for modifier in MODS {
            if let Some(after) = strip_kw(rest, modifier) {
                rest = after.trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    if let Some(after) = strip_kw(rest, "enum") {
        let after = strip_kw(after.trim_start(), "class").unwrap_or(after);
        let name = take_ident(after.trim_start())?;
        return Some((SymbolKind::Enum, name, "enum".to_owned()));
    }
    if let Some(hit) = match_named_keyword(
        rest,
        &[
            ("class", SymbolKind::Class),
            ("interface", SymbolKind::Interface),
            ("record", SymbolKind::Struct),
            ("object", SymbolKind::Module),
        ],
    ) {
        return Some(hit);
    }
    let after = strip_kw(rest, "fun")?;
    let after = strip_generics(after.trim_start()).trim_start();
    let name = take_ident(after)?;
    Some((SymbolKind::Function, name, "fun".to_owned()))
}

/// Extracts Go `func` (including method receivers) and `type` declarations.
fn parse_go(line: &str) -> Option<(SymbolKind, String, String)> {
    let rest = line.trim_start();
    if let Some(after) = strip_kw(rest, "func") {
        let after = after.trim_start();
        if let Some(inside) = after.strip_prefix('(') {
            let (_, tail) = inside.split_once(')')?;
            let name = take_ident(tail.trim_start())?;
            return Some((SymbolKind::Method, name, "method".to_owned()));
        }
        let name = take_ident(after)?;
        return Some((SymbolKind::Function, name, "func".to_owned()));
    }
    let after = strip_kw(rest, "type")?.trim_start();
    let name = take_ident(after)?;
    let tail = after[name.len()..].trim_start();
    let kind = if strip_kw(tail, "struct").is_some() {
        SymbolKind::Struct
    } else if strip_kw(tail, "interface").is_some() {
        SymbolKind::Interface
    } else {
        SymbolKind::Type
    };
    Some((kind, name, kind.badge().to_owned()))
}

/// Extracts C/C++ types, namespaces, macros, and top-level function definitions.
fn parse_c_cpp(line: &str) -> Option<(SymbolKind, String, String)> {
    let rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("#define")
        && after.starts_with(char::is_whitespace)
    {
        let name = take_ident(after.trim_start())?;
        return Some((SymbolKind::Const, name, "#define".to_owned()));
    }
    if let Some(hit) = match_named_keyword(
        rest,
        &[
            ("struct", SymbolKind::Struct),
            ("class", SymbolKind::Class),
            ("enum", SymbolKind::Enum),
            ("namespace", SymbolKind::Module),
        ],
    ) {
        return Some(hit);
    }
    if line.starts_with(char::is_whitespace) || rest.ends_with(';') || !rest.contains('(') {
        return None;
    }
    let before_paren = rest.split_once('(')?.0.trim_end();
    let candidate = before_paren
        .rsplit(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == ':'))
        .next()?;
    let short_name = candidate.rsplit("::").next().unwrap_or(candidate);
    let excluded = matches!(
        short_name,
        "if" | "for" | "while" | "switch" | "return" | "catch" | "sizeof"
    );
    let valid_start = short_name
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_');
    if short_name.is_empty() || excluded || before_paren == candidate || !valid_start {
        return None;
    }
    Some((SymbolKind::Function, short_name.to_owned(), "fn".to_owned()))
}

fn match_named_keyword(
    rest: &str,
    table: &[(&str, SymbolKind)],
) -> Option<(SymbolKind, String, String)> {
    for &(kw, kind) in table {
        if let Some(after) = strip_kw(rest, kw) {
            let name = take_ident(after.trim_start())?;
            return Some((kind, name, kw.to_owned()));
        }
    }
    None
}

fn strip_rust_visibility(rest: &str) -> Option<&str> {
    let after_pub = strip_kw(rest, "pub")?;
    let trimmed = after_pub.trim_start();
    if let Some(inside) = trimmed.strip_prefix('(') {
        let (_, tail) = inside.split_once(')')?;
        return Some(tail);
    }
    Some(trimmed)
}

fn strip_extern_prefix(rest: &str) -> Option<&str> {
    let after = strip_kw(rest, "extern")?.trim_start();
    if let Some(quoted) = after.strip_prefix('"') {
        let (_, tail) = quoted.split_once('"')?;
        return Some(tail);
    }
    Some(after)
}

fn strip_generics(input: &str) -> &str {
    if !input.starts_with('<') {
        return input;
    }
    let mut depth = 0_usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &input[idx + 1..];
                }
            }
            _ => {}
        }
    }
    input
}

fn strip_kw<'a>(input: &'a str, kw: &str) -> Option<&'a str> {
    let rest = input.strip_prefix(kw)?;
    match rest.chars().next() {
        None => Some(rest),
        Some(ch) if ch.is_whitespace() || ch == '(' || ch == '<' => Some(rest),
        Some(_) => None,
    }
}

fn take_ident(input: &str) -> Option<String> {
    let ident: String = input
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '$')
        .collect();
    if ident.is_empty() { None } else { Some(ident) }
}

fn find_ident_byte(line: &str, ident: &str) -> Option<usize> {
    let mut start = 0_usize;
    while let Some(rel) = line[start..].find(ident) {
        let pos = start + rel;
        let end = pos + ident.len();
        let left_ok = line[..pos]
            .chars()
            .next_back()
            .is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_'));
        let right_ok = line[end..]
            .chars()
            .next()
            .is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_'));
        if left_ok && right_ok {
            return Some(pos);
        }
        start = pos + ident.len().max(1);
    }
    line.find(ident)
}
