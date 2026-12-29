// @author kongweiguang
#![deny(unsafe_code)]

//! Language-aware line comment prefix lookup and uniform block toggling.

use crate::Language;

/// Returns the `(prefix, suffix)` comment delimiter pair for line-comment toggling.
///
/// Returns `None` when no language is selected or when the format has no single-line
/// toggle convention (such as Markdown).
#[must_use]
pub const fn comment_prefix_for(
    language: Option<Language>,
) -> Option<(&'static str, &'static str)> {
    let Some(language) = language else {
        return None;
    };
    match language {
        Language::Rust
        | Language::C
        | Language::Cpp
        | Language::CSharp
        | Language::Hlsl
        | Language::Glsl
        | Language::Wgsl
        | Language::Java
        | Language::Kotlin
        | Language::JavaScript
        | Language::TypeScript
        | Language::Jsx
        | Language::Tsx
        | Language::Go
        | Language::Php
        | Language::Swift
        | Language::Zig
        | Language::Json => Some(("// ", "")),
        Language::Python
        | Language::Ruby
        | Language::Toml
        | Language::Yaml
        | Language::GitIgnore
        | Language::Shell
        | Language::PowerShell
        | Language::Dockerfile
        | Language::Makefile
        | Language::CMake => Some(("# ", "")),
        Language::Sql | Language::Lua => Some(("-- ", "")),
        Language::Ini => Some(("; ", "")),
        Language::Html | Language::Xml => Some(("<!-- ", " -->")),
        Language::Css => Some(("/* ", " */")),
        Language::Markdown => None,
    }
}

/// Uniformly comments or uncomments `lines` using `(prefix, suffix)`.
///
/// Non-empty lines are uncommented only when every non-empty line is already commented.
/// When commenting, `prefix` is inserted at the shared minimum indentation across all
/// non-empty lines so blocks stay visually aligned and round-trip cleanly.
#[must_use]
pub fn toggle_line_comments(lines: &[&str], prefix: &str, suffix: &str) -> Vec<String> {
    if lines.is_empty() || (prefix.is_empty() && suffix.is_empty()) {
        return lines.iter().map(|line| (*line).to_owned()).collect();
    }
    let mut has_non_empty = false;
    let mut all_commented = true;
    let mut min_indent = usize::MAX;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        has_non_empty = true;
        if !line_is_commented(line, prefix, suffix) {
            all_commented = false;
        }
        let indent = line.len() - line.trim_start().len();
        min_indent = min_indent.min(indent);
    }
    if !has_non_empty {
        return lines.iter().map(|line| (*line).to_owned()).collect();
    }
    if all_commented {
        lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    (*line).to_owned()
                } else {
                    uncomment_line(line, prefix, suffix)
                }
            })
            .collect()
    } else {
        lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    (*line).to_owned()
                } else {
                    let insert_at = super::clamp_char_boundary(line, min_indent);
                    let mut out = String::with_capacity(line.len() + prefix.len() + suffix.len());
                    out.push_str(&line[..insert_at]);
                    out.push_str(prefix);
                    out.push_str(&line[insert_at..]);
                    out.push_str(suffix);
                    out
                }
            })
            .collect()
    }
}

/// Reports whether a non-empty line already carries the comment prefix (and suffix, if any).
fn line_is_commented(line: &str, prefix: &str, suffix: &str) -> bool {
    let body = line.trim_start();
    let trimmed_prefix = prefix.trim_end();
    let has_prefix = body.starts_with(prefix)
        || (!trimmed_prefix.is_empty() && body.starts_with(trimmed_prefix));
    if !has_prefix {
        return false;
    }
    if suffix.is_empty() {
        return true;
    }
    let tail = body.trim_end();
    let trimmed_suffix = suffix.trim_start();
    tail.ends_with(suffix) || (!trimmed_suffix.is_empty() && tail.ends_with(trimmed_suffix))
}

/// Removes one comment prefix/suffix pair from a line previously validated by `line_is_commented`.
fn uncomment_line(line: &str, prefix: &str, suffix: &str) -> String {
    let leading_len = line.len() - line.trim_start().len();
    let leading = &line[..leading_len];
    let body = &line[leading_len..];
    let trimmed_prefix = prefix.trim_end();
    let after_prefix = body
        .strip_prefix(prefix)
        .or_else(|| {
            (!trimmed_prefix.is_empty())
                .then(|| body.strip_prefix(trimmed_prefix))
                .flatten()
        })
        .unwrap_or(body);
    let inner = if suffix.is_empty() {
        after_prefix
    } else {
        let trimmed_end_len = after_prefix.trim_end().len();
        let without_trailing = &after_prefix[..trimmed_end_len];
        let trimmed_suffix = suffix.trim_start();
        without_trailing
            .strip_suffix(suffix)
            .or_else(|| {
                (!trimmed_suffix.is_empty())
                    .then(|| without_trailing.strip_suffix(trimmed_suffix))
                    .flatten()
            })
            .unwrap_or(without_trailing)
    };
    let mut out = String::with_capacity(leading.len() + inner.len());
    out.push_str(leading);
    out.push_str(inner);
    out
}
