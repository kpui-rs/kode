// @author kongweiguang
#![deny(unsafe_code)]

//! Comment-preserving JSONC property removal and per-key reset persistence for Settings.

use kode_core::workbench::JsoncParser;

use super::{SettingsState, SettingsWriteLock, hydrate_from_json, write_atomic};

/// Removes one top-level JSONC property line/range while preserving all comments and siblings.
///
/// Handles single- and double-quoted string escapes, line (`//`) and block (`/* */`) comments,
/// nested object/array values, and trailing commas on either the removed or previous property.
#[must_use]
pub(crate) fn remove_jsonc_key_preserving_comments(source: &str, target_key: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut depth = 0_usize;

    while i < len {
        i = skip_ws_and_comments(bytes, i);
        if i >= len {
            break;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' if depth == 1 => {
                let key_start = i;
                let (key_text, after_key) = parse_json_string(source, i)?;
                let after_ws = skip_ws_and_comments(bytes, after_key);
                if after_ws < len && bytes[after_ws] == b':' {
                    let val_start = skip_ws_and_comments(bytes, after_ws + 1);
                    let val_end = skip_json_value(bytes, val_start)?;
                    if key_text == target_key {
                        return Some(splice_removed_entry(source, key_start, val_end));
                    }
                    i = val_end;
                } else {
                    i = after_key;
                }
            }
            b'"' => {
                let (_, after_str) = parse_json_string(source, i)?;
                i = after_str;
            }
            _ => i += 1,
        }
    }
    None
}

/// Removes `[key_start..val_end]` cleanly, fixing commas and dropping an empty owning line.
fn splice_removed_entry(source: &str, key_start: usize, val_end: usize) -> String {
    let bytes = source.as_bytes();
    let mut rm_start = key_start;
    let mut rm_end = val_end;

    // Include trailing horizontal whitespace and optional comma directly after the value.
    let mut probe = val_end;
    while probe < bytes.len() && matches!(bytes[probe], b' ' | b'\t') {
        probe += 1;
    }
    let had_trailing_comma = probe < bytes.len() && bytes[probe] == b',';
    if had_trailing_comma {
        rm_end = probe + 1;
    }

    // Expand to full line only when nothing else meaningful sits on the same line.
    let line_start = source[..rm_start].rfind('\n').map_or(0, |idx| idx + 1);
    let prefix_ws_only = bytes[line_start..rm_start]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t'));
    let line_end_no_nl = source[rm_end..]
        .find('\n')
        .map_or(source.len(), |off| rm_end + off);
    let suffix_ws_only = bytes[rm_end..line_end_no_nl]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r'));
    if prefix_ws_only && suffix_ws_only {
        rm_start = line_start;
        rm_end = if line_end_no_nl < source.len() {
            line_end_no_nl + 1
        } else {
            line_end_no_nl
        };
    }

    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..rm_start]);
    out.push_str(&source[rm_end..]);

    // If the removed entry was the last one without a trailing comma, strip the preceding comma
    // only when that leaves strict JSONC valid (trailing commas are allowed, but tidying keeps
    // files clean for external tools).
    if !had_trailing_comma && let Some(comma_idx) = find_trailing_comma_before(&out, rm_start) {
        out.remove(comma_idx);
    }
    out
}

/// Finds a preceding comma outside comments right before the removed position.
fn find_trailing_comma_before(source: &str, before: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut i = before.min(bytes.len());
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b',' => return Some(i),
            _ => return None,
        }
    }
    None
}

fn skip_ws_and_comments(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    while i < len {
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            _ => break,
        }
    }
    i
}

fn parse_json_string(source: &str, start: usize) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some((source[start + 1..i].to_owned(), i + 1));
        }
        i += 1;
    }
    None
}

fn skip_json_value(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let i = skip_ws_and_comments(bytes, start);
    if i >= len {
        return None;
    }
    match bytes[i] {
        b'"' => {
            let mut j = i + 1;
            let mut escaped = false;
            while j < len {
                if escaped {
                    escaped = false;
                } else if bytes[j] == b'\\' {
                    escaped = true;
                } else if bytes[j] == b'"' {
                    return Some(j + 1);
                }
                j += 1;
            }
            None
        }
        b'{' | b'[' => {
            let mut depth = 1_usize;
            let mut j = i + 1;
            while j < len && depth > 0 {
                j = skip_ws_and_comments(bytes, j);
                if j >= len {
                    return None;
                }
                match bytes[j] {
                    b'"' => j = skip_json_value(bytes, j)?,
                    b'{' | b'[' => {
                        depth += 1;
                        j += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        j += 1;
                    }
                    _ => j += 1,
                }
            }
            (depth == 0).then_some(j)
        }
        _ => {
            let mut j = i;
            while j < len
                && !matches!(bytes[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n' | b'/')
            {
                j += 1;
            }
            (j > i).then_some(j)
        }
    }
}

impl SettingsState {
    /// Removes an explicit override key from JSONC while keeping all comments, re-hydrates
    /// factory defaults for that key, and persists atomically when backed by disk storage.
    pub(crate) fn reset_jsonc_key(&mut self, key: &str) -> Result<bool, String> {
        if self.is_locked(key) {
            let msg = crate::workbench_app::i18n::tr_args(
                "common-settings-locked-err",
                &[("key", kode_core::i18n::ArgValue::Str(key))],
            );
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        if self.load_failed {
            let detail = self.last_error.as_deref().unwrap_or("settings parse failed");
            let msg = crate::workbench_app::i18n::tr_args(
                "common-settings-parse-err",
                &[("detail", kode_core::i18n::ArgValue::Str(detail))],
            );
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let _write_lock = match self.file_path.as_deref() {
            Some(path) => Some(SettingsWriteLock::acquire(path)?),
            None => None,
        };
        let (base, _) = self.resolve_write_base()?;
        let Some(updated) = remove_jsonc_key_preserving_comments(&base, key) else {
            return Ok(false);
        };
        let parsed = JsoncParser.parse(&updated).map_err(|error| {
            let msg = error.to_string();
            crate::workbench_app::i18n::tr_args(
                "settings-err-jsonc-parse",
                &[("err", kode_core::i18n::ArgValue::Str(&msg))],
            )
        })?;
        if let Some(path) = self.file_path.as_deref() {
            write_atomic(path, updated.as_bytes())?;
            self.observed_disk_bytes = Some(updated.as_bytes().to_vec());
        }
        let file_path = self.file_path.clone();
        let workspace_trusted = self.workspace_trusted;
        let search_query = self.search_query.clone();
        let search_focused = self.search_focused;
        let lsp_status_label = self.lsp_status_label.clone();
        let observed = self.observed_disk_bytes.clone();
        let mut rebuilt = Self {
            jsonc_source: updated,
            file_path,
            workspace_trusted,
            search_query,
            search_focused,
            lsp_status_label,
            observed_disk_bytes: observed,
            last_updated_key: None,
            last_error: None,
            ..Self::default()
        };
        hydrate_from_json(&mut rebuilt, &parsed);
        *self = rebuilt;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_jsonc_key_preserves_comments_and_other_properties() {
        let src = "{\n  // Keep this header comment\n  \"editor.fontSize\": 18,\n  // Keep inline neighbor\n  \"editor.tabSize\": 2,\n  \"editor.wordWrap\": true\n}\n";
        let after_middle = remove_jsonc_key_preserving_comments(src, "editor.fontSize")
            .unwrap_or_else(|| panic!("expected key removal"));
        assert!(after_middle.contains("// Keep this header comment"));
        assert!(after_middle.contains("// Keep inline neighbor"));
        assert!(!after_middle.contains("editor.fontSize"));
        assert!(JsoncParser.parse(&after_middle).is_ok());

        let after_last = remove_jsonc_key_preserving_comments(&after_middle, "editor.wordWrap")
            .unwrap_or_else(|| panic!("expected trailing key removal"));
        assert!(!after_last.contains("editor.wordWrap"));
        assert!(after_last.contains("editor.tabSize"));
        assert!(JsoncParser.parse(&after_last).is_ok());
    }

    #[test]
    fn reset_jsonc_key_restores_default_value_without_dropping_comments() {
        let mut settings = SettingsState::default();
        settings
            .apply_jsonc_update("editor.fontSize", "20")
            .unwrap_or_else(|e| panic!("{e}"));
        settings.font_size = 20;
        let removed = settings
            .reset_jsonc_key("editor.fontSize")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(removed);
        assert_eq!(settings.font_size, SettingsState::default().font_size);
        assert!(settings.jsonc_source.contains("comments are preserved"));
        assert!(!settings.jsonc_source.contains("editor.fontSize"));
    }
}
