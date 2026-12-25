// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-Rust `.editorconfig` parser and upward directory inheritance resolver.

use std::fs;
use std::path::Path;

use crate::LineEnding;

/// Indentation character style defined by `.editorconfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    /// Indent with ASCII spaces.
    Space,
    /// Indent with ASCII tabs.
    Tab,
}

/// Charset preference declared by `.editorconfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorConfigCharset {
    /// UTF-8 without BOM.
    Utf8,
    /// UTF-8 with BOM.
    Utf8Bom,
    /// Little-endian UTF-16.
    Utf16Le,
    /// Big-endian UTF-16.
    Utf16Be,
    /// ISO-8859-1 / Latin-1.
    Latin1,
}

/// Effective `.editorconfig` settings resolved for a single target file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorConfigSettings {
    /// `indent_style` (`space` or `tab`).
    pub indent_style: Option<IndentStyle>,
    /// `indent_size` (resolved to `tab_width` when set to `tab`).
    pub indent_size: Option<u32>,
    /// `tab_width` (defaults to `indent_size` when unset and `indent_size` is numeric).
    pub tab_width: Option<u32>,
    /// `end_of_line` (`lf`, `crlf`, or `cr`).
    pub end_of_line: Option<LineEnding>,
    /// `charset` (`utf-8`, `utf-8-bom`, `utf-16le`, `utf-16be`, `latin1`).
    pub charset: Option<EditorConfigCharset>,
    /// `trim_trailing_whitespace` boolean.
    pub trim_trailing_whitespace: Option<bool>,
    /// `insert_final_newline` boolean.
    pub insert_final_newline: Option<bool>,
    /// Raw internal marker recording `indent_size = tab` before finalization.
    indent_size_is_tab: bool,
}

impl EditorConfigSettings {
    /// Applies key-value rules from one `.editorconfig` section without clobbering unset fields.
    fn apply_pair(&mut self, key: &str, value: &str) {
        let key = key.trim().to_ascii_lowercase();
        let val = value.trim().to_ascii_lowercase();
        match key.as_str() {
            "indent_style" => match val.as_str() {
                "space" => self.indent_style = Some(IndentStyle::Space),
                "tab" => self.indent_style = Some(IndentStyle::Tab),
                _ => {}
            },
            "indent_size" => {
                if val == "tab" {
                    self.indent_size_is_tab = true;
                    self.indent_size = None;
                } else if let Ok(n) = val.parse::<u32>()
                    && n > 0
                {
                    self.indent_size_is_tab = false;
                    self.indent_size = Some(n);
                }
            }
            "tab_width" => {
                if let Ok(n) = val.parse::<u32>()
                    && n > 0
                {
                    self.tab_width = Some(n);
                }
            }
            "end_of_line" => match val.as_str() {
                "lf" => self.end_of_line = Some(LineEnding::Lf),
                "crlf" => self.end_of_line = Some(LineEnding::CrLf),
                "cr" => self.end_of_line = Some(LineEnding::Cr),
                _ => {}
            },
            "charset" => match val.as_str() {
                "utf-8" => self.charset = Some(EditorConfigCharset::Utf8),
                "utf-8-bom" => self.charset = Some(EditorConfigCharset::Utf8Bom),
                "utf-16le" => self.charset = Some(EditorConfigCharset::Utf16Le),
                "utf-16be" => self.charset = Some(EditorConfigCharset::Utf16Be),
                "latin1" => self.charset = Some(EditorConfigCharset::Latin1),
                _ => {}
            },
            "trim_trailing_whitespace" => match val.as_str() {
                "true" => self.trim_trailing_whitespace = Some(true),
                "false" => self.trim_trailing_whitespace = Some(false),
                _ => {}
            },
            "insert_final_newline" => match val.as_str() {
                "true" => self.insert_final_newline = Some(true),
                "false" => self.insert_final_newline = Some(false),
                _ => {}
            },
            _ => {}
        }
    }

    /// Finalizes `indent_size` <-> `tab_width` coupling per the `EditorConfig` specification.
    fn finalize(&mut self) {
        if self.indent_size_is_tab {
            self.indent_size = self.tab_width;
        } else if self.tab_width.is_none()
            && self.indent_size.is_some()
            && self.indent_style != Some(IndentStyle::Tab)
        {
            self.tab_width = self.indent_size;
        }
    }
}

/// Resolves effective `.editorconfig` settings for `target_path` by walking upward.
///
/// Stops at the first `.editorconfig` declaring `root = true` or at the filesystem root.
/// Closer directories override ancestor settings.
#[must_use]
pub fn resolve_editorconfig(target_path: &Path) -> EditorConfigSettings {
    let Some(start_dir) = target_path.parent() else {
        return EditorConfigSettings::default();
    };
    let mut configs: Vec<(std::path::PathBuf, String)> = Vec::new();
    let mut current = Some(start_dir);
    while let Some(dir) = current {
        let candidate = dir.join(".editorconfig");
        if let Ok(contents) = fs::read_to_string(&candidate) {
            let is_root = declares_root(&contents);
            configs.push((dir.to_path_buf(), contents));
            if is_root {
                break;
            }
        }
        current = dir.parent();
    }
    let mut resolved = EditorConfigSettings::default();
    for (dir, contents) in configs.into_iter().rev() {
        apply_editorconfig_str(&mut resolved, &contents, &dir, target_path);
    }
    resolved.finalize();
    resolved
}

/// Applies all matching sections from one `.editorconfig` body onto `settings`.
pub fn apply_editorconfig_str(
    settings: &mut EditorConfigSettings,
    contents: &str,
    config_dir: &Path,
    target_path: &Path,
) {
    let Ok(relative) = target_path.strip_prefix(config_dir) else {
        return;
    };
    let rel_str = relative.to_string_lossy().replace('\\', "/");
    let file_name = target_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut active_match = false;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[')
            && let Some(header) = rest.strip_suffix(']')
        {
            let pattern = header.trim();
            active_match = match_section_glob(pattern, &rel_str, &file_name);
            continue;
        }
        if !active_match {
            continue;
        }
        if let Some((key, value)) = line.split_once(['=', ':']) {
            settings.apply_pair(key, value);
        }
    }
}

/// Parses a single `.editorconfig` document string for a relative file path.
#[must_use]
pub fn parse_editorconfig_for_path(contents: &str, relative_path: &str) -> EditorConfigSettings {
    let base = Path::new("");
    let target = Path::new(relative_path);
    let mut settings = EditorConfigSettings::default();
    apply_editorconfig_str(&mut settings, contents, base, target);
    settings.finalize();
    settings
}

/// Returns whether the preamble (before the first `[section]`) sets `root = true`.
fn declares_root(contents: &str) -> bool {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            break;
        }
        if let Some((k, v)) = line.split_once(['=', ':'])
            && k.trim().eq_ignore_ascii_case("root")
        {
            return v.trim().eq_ignore_ascii_case("true");
        }
    }
    false
}

/// Matches an `EditorConfig` section pattern against the relative path or basename.
fn match_section_glob(pattern: &str, rel_path: &str, file_name: &str) -> bool {
    if let Some(anchored) = pattern.strip_prefix('/') {
        return glob_match(anchored, rel_path);
    }
    if pattern.contains('/') {
        glob_match(pattern, rel_path)
    } else {
        glob_match(pattern, file_name)
    }
}

/// Matches `EditorConfig` globs (`*`, `**`, `?`, `{a,b}`, `{n1..n2}`, `[abc]`, `[!abc]`).
fn glob_match(pattern: &str, text: &str) -> bool {
    glob_match_slice(pattern.as_bytes(), text.as_bytes())
}

fn glob_match_slice(pat: &[u8], txt: &[u8]) -> bool {
    if pat.is_empty() {
        return txt.is_empty();
    }
    match pat[0] {
        b'*' => {
            if pat.get(1) == Some(&b'*') {
                let rest = &pat[2..];
                for i in 0..=txt.len() {
                    if glob_match_slice(rest, &txt[i..]) {
                        return true;
                    }
                }
                false
            } else {
                let rest = &pat[1..];
                for i in 0..=txt.len() {
                    if i > 0 && txt[i - 1] == b'/' {
                        break;
                    }
                    if glob_match_slice(rest, &txt[i..]) {
                        return true;
                    }
                }
                false
            }
        }
        b'?' => {
            if let Some(&ch) = txt.first()
                && ch != b'/'
            {
                glob_match_slice(&pat[1..], &txt[1..])
            } else {
                false
            }
        }
        b'[' => match parse_char_class(pat) {
            Some((negated, class_bytes, next_pat)) => {
                let Some(&ch) = txt.first() else {
                    return false;
                };
                if ch == b'/' {
                    return false;
                }
                let hit = char_in_class(ch, class_bytes);
                if hit != negated {
                    glob_match_slice(next_pat, &txt[1..])
                } else {
                    false
                }
            }
            None => txt.first() == Some(&b'[') && glob_match_slice(&pat[1..], &txt[1..]),
        },
        b'{' => match split_brace_group(pat) {
            Some((alts, rest)) => alts.into_iter().any(|alt| {
                let mut combined = Vec::with_capacity(alt.len() + rest.len());
                combined.extend_from_slice(&alt);
                combined.extend_from_slice(rest);
                glob_match_slice(&combined, txt)
            }),
            None => txt.first() == Some(&b'{') && glob_match_slice(&pat[1..], &txt[1..]),
        },
        literal => txt.first() == Some(&literal) && glob_match_slice(&pat[1..], &txt[1..]),
    }
}

fn parse_char_class(pat: &[u8]) -> Option<(bool, &[u8], &[u8])> {
    let inner = &pat[1..];
    let (negated, body) = if let Some(rest) = inner.strip_prefix(b"!") {
        (true, rest)
    } else {
        (false, inner)
    };
    let close = body.iter().position(|&b| b == b']')?;
    Some((negated, &body[..close], &body[close + 1..]))
}

fn char_in_class(ch: u8, class: &[u8]) -> bool {
    let mut i = 0;
    while i < class.len() {
        if i + 2 < class.len() && class[i + 1] == b'-' {
            if (class[i]..=class[i + 2]).contains(&ch) {
                return true;
            }
            i += 3;
        } else {
            if class[i] == ch {
                return true;
            }
            i += 1;
        }
    }
    false
}

fn split_brace_group(pat: &[u8]) -> Option<(Vec<Vec<u8>>, &[u8])> {
    let mut depth = 0_usize;
    let mut start = 1_usize;
    let mut alts = Vec::new();
    for (i, &b) in pat.iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b',' if depth == 1 => {
                alts.push(pat[start..i].to_vec());
                start = i + 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    alts.push(pat[start..i].to_vec());
                    let rest = &pat[i + 1..];
                    if alts.len() == 1
                        && let Some(range) = expand_numeric_range(&alts[0])
                    {
                        return Some((range, rest));
                    }
                    return Some((alts, rest));
                }
            }
            _ => {}
        }
    }
    None
}

fn expand_numeric_range(expr: &[u8]) -> Option<Vec<Vec<u8>>> {
    let s = std::str::from_utf8(expr).ok()?;
    let (a_s, b_s) = s.split_once("..")?;
    let a: i32 = a_s.parse().ok()?;
    let b: i32 = b_s.parse().ok()?;
    if (b - a).abs() > 256 {
        return None;
    }
    let range: Box<dyn Iterator<Item = i32>> = if a <= b {
        Box::new(a..=b)
    } else {
        Box::new((b..=a).rev())
    };
    Some(range.map(|n| n.to_string().into_bytes()).collect())
}

#[cfg(test)]
#[path = "editorconfig/tests.rs"]
mod tests;
