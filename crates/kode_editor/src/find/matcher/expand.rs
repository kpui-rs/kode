// @author kongweiguang
#![deny(unsafe_code)]

//! Replacement template expansion (`$0..$9`, `${name}`, `\n`, `\t`) and `preserve_case`.

/// Unescapes `\n`, `\t`, `\r`, and `\\` in literal replacement strings.
pub(super) fn unescape_literal_replacement(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Expands `$0..$9`, `${name}`, `$$`, `\n`, `\t`, `\r`, and `\\` in replacement templates.
#[must_use]
pub fn expand_replacement(
    template: &str,
    numbered: &[String],
    named: &[(String, String)],
) -> String {
    let mut out = String::with_capacity(template.len());
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' if i + 1 < chars.len() => {
                match chars[i + 1] {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '\\' => out.push('\\'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
                i += 2;
            }
            '$' if i + 1 < chars.len() => {
                let next = chars[i + 1];
                if next == '$' {
                    out.push('$');
                    i += 2;
                } else if next == '{' {
                    if let Some(close) = chars[i + 2..].iter().position(|&c| c == '}') {
                        let key: String = chars[i + 2..i + 2 + close].iter().collect();
                        if let Ok(idx) = key.parse::<usize>() {
                            if let Some(val) = numbered.get(idx) {
                                out.push_str(val);
                            }
                        } else if let Some((_, val)) = named.iter().find(|(k, _)| k == &key) {
                            out.push_str(val);
                        }
                        i += 3 + close;
                    } else {
                        out.push('$');
                        i += 1;
                    }
                } else if next.is_ascii_digit() {
                    let idx = (next as u8 - b'0') as usize;
                    if let Some(val) = numbered.get(idx) {
                        out.push_str(val);
                    }
                    i += 2;
                } else {
                    out.push('$');
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Applies the casing style of `matched` onto `replacement` (`UPPER`, `lower`, `Title`).
#[must_use]
pub fn preserve_case(replacement: &str, matched: &str) -> String {
    let letters: Vec<char> = matched.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() || replacement.is_empty() {
        return replacement.to_string();
    }
    if letters.iter().all(|c| c.is_uppercase()) {
        return replacement.to_uppercase();
    }
    if letters.iter().all(|c| c.is_lowercase()) {
        return replacement.to_lowercase();
    }
    if letters[0].is_uppercase() && letters[1..].iter().all(|c| c.is_lowercase()) {
        let mut chars = replacement.chars();
        if let Some(first) = chars.next() {
            let mut out: String = first.to_uppercase().collect();
            out.push_str(&chars.as_str().to_lowercase());
            return out;
        }
    }
    replacement.to_string()
}
