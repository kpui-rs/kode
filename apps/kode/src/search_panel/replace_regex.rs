// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency regex syntax diagnostics and capture-group replacement preview expander.
//!
//! Supports `$0`, `$1..$99`, `${name}`, `$$`, `\n`, `\t` expansion for live Replace-in-Files
//! row previews without adding extra crate dependencies to `apps/kode/Cargo.toml`.

#[path = "replace_regex_match.rs"]
mod matcher;

use self::matcher::{CaptureResult, capture_groups_for_match};

/// Validates common regex syntax errors with concrete position/reason details for the UI banner.
#[must_use]
pub(crate) fn validate_regex_syntax_detail(pattern: &str) -> Option<String> {
    if pattern.is_empty() {
        return None;
    }
    let bytes = pattern.as_bytes();
    let mut i = 0_usize;
    let mut paren_stack: Vec<usize> = Vec::new();
    let mut prev_quantifiable = false;
    while i < bytes.len() {
        let (next_i, next_q, err) =
            step_syntax_byte(bytes, i, &mut paren_stack, prev_quantifiable);
        if let Some(msg) = err {
            return Some(msg);
        }
        i = next_i;
        prev_quantifiable = next_q;
    }
    paren_stack.last().copied().map(|open_at| {
        format!(
            "invalid regex: unclosed '(' group at column {}",
            open_at + 1
        )
    })
}

fn step_syntax_byte(
    bytes: &[u8],
    i: usize,
    paren_stack: &mut Vec<usize>,
    prev_quantifiable: bool,
) -> (usize, bool, Option<String>) {
    match bytes[i] {
        b'\\' => {
            if i + 1 >= bytes.len() {
                (
                    i + 1,
                    true,
                    Some(format!(
                        "invalid regex: trailing escape '\\' at column {}",
                        i + 1
                    )),
                )
            } else {
                (i + 2, true, None)
            }
        }
        b'[' => scan_char_class_syntax(bytes, i),
        b'(' => {
            paren_stack.push(i);
            (i + 1, false, None)
        }
        b')' => {
            if paren_stack.pop().is_none() {
                (
                    i + 1,
                    true,
                    Some(format!("invalid regex: unmatched ')' at column {}", i + 1)),
                )
            } else {
                (i + 1, true, None)
            }
        }
        b'*' | b'+' | b'?' => {
            if !prev_quantifiable {
                return (
                    i + 1,
                    false,
                    Some(format!(
                        "invalid regex: quantifier '{}' has nothing to repeat at column {}",
                        bytes[i] as char,
                        i + 1
                    )),
                );
            }
            let next = if i + 1 < bytes.len() && bytes[i + 1] == b'?' {
                i + 2
            } else {
                i + 1
            };
            (next, false, None)
        }
        b'{' => {
            if let Some((end_idx, err)) = parse_brace_quantifier(bytes, i) {
                if err.is_some() {
                    return (end_idx, false, err);
                }
                if !prev_quantifiable {
                    return (
                        end_idx,
                        false,
                        Some(format!(
                            "invalid regex: quantifier '{{...}}' has nothing to repeat at column {}",
                            i + 1
                        )),
                    );
                }
                (end_idx, false, None)
            } else {
                (i + 1, true, None)
            }
        }
        b'|' | b'^' | b'$' => (i + 1, false, None),
        _ => (i + 1, true, None),
    }
}

fn scan_char_class_syntax(bytes: &[u8], start: usize) -> (usize, bool, Option<String>) {
    let mut i = start + 1;
    if i < bytes.len() && bytes[i] == b'^' {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b']' {
        i += 1;
    }
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b']' {
            return (i + 1, true, None);
        }
        i += 1;
    }
    (
        i,
        true,
        Some(format!(
            "invalid regex: unclosed character class '[' at column {}",
            start + 1
        )),
    )
}

/// Shared replacement resolver used identically by previews, disk writes, dirty buffers, and single-hit edits.
///
/// Threading one template value across all execution paths guarantees preview text and committed
/// mutations stay byte-for-byte identical for regex capture groups and `preserve_case`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplacementTemplate {
    pub(crate) pattern: String,
    pub(crate) replacement: String,
    pub(crate) case_sensitive: bool,
    pub(crate) is_regex: bool,
    pub(crate) preserve_case: bool,
}

impl ReplacementTemplate {
    /// Builds a plain literal replacement template without regex capture expansion or case folding.
    #[must_use]
    pub(crate) fn literal(replacement: impl Into<String>) -> Self {
        Self {
            pattern: String::new(),
            replacement: replacement.into(),
            case_sensitive: true,
            is_regex: false,
            preserve_case: false,
        }
    }

    /// Builds a template from query matching options and raw replacement text.
    #[must_use]
    pub(crate) fn new(
        pattern: impl Into<String>,
        replacement: impl Into<String>,
        options: super::replace::preview::ReplacePreviewOptions,
    ) -> Self {
        Self {
            pattern: pattern.into(),
            replacement: replacement.into(),
            case_sensitive: options.case_sensitive,
            is_regex: options.is_regex,
            preserve_case: options.preserve_case,
        }
    }

    /// Resolves the concrete replacement string for one matched slice.
    #[must_use]
    pub(crate) fn resolve(&self, matched_text: &str) -> String {
        let expanded = expand_replacement_preview(
            &self.pattern,
            &self.replacement,
            matched_text,
            super::replace::preview::ReplacePreviewOptions {
                case_sensitive: self.case_sensitive,
                is_regex: self.is_regex,
                preserve_case: self.preserve_case,
            },
        );
        if self.preserve_case {
            kode_editor::preserve_case(&expanded, matched_text)
        } else {
            expanded
        }
    }
}

/// Expands a replacement template for one matched substring, supporting `$0`, `$1`, `${name}`, `$$`, `\n`, `\t`.
#[must_use]
pub(crate) fn expand_replacement_preview(
    pattern: &str,
    replacement: &str,
    matched_text: &str,
    options: super::replace::preview::ReplacePreviewOptions,
) -> String {
    if !options.is_regex {
        return replacement.to_owned();
    }
    let captures = capture_groups_for_match(pattern, matched_text, options.case_sensitive);
    expand_template(replacement, matched_text, &captures)
}

/// Substitutes `$0`, `$1..`, `${name}`, `$$`, `\n`, `\t` inside `replacement`.
fn expand_template(replacement: &str, full_match: &str, caps: &CaptureResult) -> String {
    let bytes = replacement.as_bytes();
    let mut out = String::with_capacity(replacement.len());
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'$' => {
                    out.push('$');
                    i += 2;
                    continue;
                }
                b'{' => {
                    if let Some(rel_end) = replacement[i + 2..].find('}') {
                        let name = &replacement[i + 2..i + 2 + rel_end];
                        if let Ok(num) = name.parse::<usize>() {
                            if let Some(Some(val)) = caps.numbered.get(num) {
                                out.push_str(val);
                            }
                        } else if let Some(val) = caps.named.get(name) {
                            out.push_str(val);
                        }
                        i += 2 + rel_end + 1;
                        continue;
                    }
                }
                b if b.is_ascii_digit() => {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len() && bytes[end].is_ascii_digit() {
                        end += 1;
                    }
                    if let Ok(num) = replacement[start..end].parse::<usize>() {
                        if num == 0 {
                            out.push_str(full_match);
                        } else if let Some(Some(val)) = caps.numbered.get(num) {
                            out.push_str(val);
                        }
                    }
                    i = end;
                    continue;
                }
                _ => {}
            }
        } else if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                    continue;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(ch) = replacement[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn parse_brace_quantifier(bytes: &[u8], start: usize) -> Option<(usize, Option<String>)> {
    let mut i = start + 1;
    let mut first = String::new();
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        first.push(bytes[i] as char);
        i += 1;
    }
    if first.is_empty() {
        return None;
    }
    let min_val = first.parse::<usize>().ok();
    if i < bytes.len() && bytes[i] == b'}' {
        return Some((i + 1, None));
    }
    if i < bytes.len() && bytes[i] == b',' {
        i += 1;
        let mut second = String::new();
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            second.push(bytes[i] as char);
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'}' {
            if let (Some(lo), Ok(hi)) = (min_val, second.parse::<usize>())
                && hi < lo
            {
                return Some((
                    i + 1,
                    Some(format!(
                        "invalid regex: repetition range {{{lo},{hi}}} is inverted at column {}",
                        start + 1
                    )),
                ));
            }
            return Some((i + 1, None));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_numbered_named_and_escaped_groups() {
        use super::super::replace::preview::ReplacePreviewOptions;
        let rx = ReplacePreviewOptions {
            case_sensitive: true,
            is_regex: true,
            preserve_case: false,
        };
        assert_eq!(
            expand_replacement_preview(
                r"fn (\w+)\((\w+)\)",
                "pub fn $1($2_val) // $0",
                "fn add(x)",
                rx
            ),
            "pub fn add(x_val) // fn add(x)"
        );
        assert_eq!(
            expand_replacement_preview(r"(\w+)_old", "$1_new", "alpha_old", rx),
            "alpha_new"
        );
        assert_eq!(
            expand_replacement_preview(
                r"(?P<k>\w+)=(?P<v>\d+)",
                "${k}: ${v} ($$)",
                "port=8080",
                rx
            ),
            "port: 8080 ($)"
        );
        assert_eq!(
            expand_replacement_preview(
                "foo",
                "$1",
                "foo",
                ReplacePreviewOptions {
                    case_sensitive: true,
                    is_regex: false,
                    preserve_case: false,
                }
            ),
            "$1"
        );
        let pc = ReplacementTemplate::new(
            "foo",
            "bar",
            ReplacePreviewOptions {
                case_sensitive: false,
                is_regex: false,
                preserve_case: true,
            },
        );
        assert_eq!(pc.resolve("foo"), "bar");
        assert_eq!(pc.resolve("Foo"), "Bar");
        assert_eq!(pc.resolve("FOO"), "BAR");
    }

    #[test]
    fn syntax_diagnostics_identify_exact_error_kind_and_column() {
        let unclosed_cls = validate_regex_syntax_detail("[unclosed").unwrap_or_default();
        assert!(unclosed_cls.contains("unclosed character class"), "{unclosed_cls}");
        assert!(unclosed_cls.contains("column 1"), "{unclosed_cls}");

        let unclosed_grp = validate_regex_syntax_detail("abc(def").unwrap_or_default();
        assert!(unclosed_grp.contains("unclosed '('"), "{unclosed_grp}");
        assert!(unclosed_grp.contains("column 4"), "{unclosed_grp}");

        let dangling_quant = validate_regex_syntax_detail("*bad").unwrap_or_default();
        assert!(dangling_quant.contains("nothing to repeat"), "{dangling_quant}");

        let inverted = validate_regex_syntax_detail("a{5,2}").unwrap_or_default();
        assert!(inverted.contains("inverted"), "{inverted}");

        assert_eq!(validate_regex_syntax_detail(r"fn\s+(\w+)"), None);
    }
}
