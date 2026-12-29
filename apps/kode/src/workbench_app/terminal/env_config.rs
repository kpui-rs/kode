// @author kongweiguang
#![deny(unsafe_code)]

//! Custom `terminal.env` JSONC parsing, validation, and spawn environment merging.

use std::collections::BTreeMap;

use kode_core::workbench::{JsonValue, JsoncParser};

/// Maximum number of custom environment variables accepted from `terminal.env`.
const MAX_ENV_ENTRIES: usize = 256;
/// Maximum byte length accepted for a single custom environment variable key or value.
const MAX_ENV_VALUE_BYTES: usize = 16 * 1024;

/// Parses and validates a `"terminal.env"` string-to-string object from JSONC settings text.
///
/// Malformed JSONC, non-object values, non-string entries, empty keys, keys containing `=` or
/// NUL bytes, and values containing NUL bytes are ignored without failing terminal startup.
#[must_use]
pub(crate) fn parse_terminal_env_jsonc(source: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(root) = JsoncParser.parse(source) else {
        return out;
    };
    let Some(env_obj) = root.get("terminal.env").and_then(JsonValue::as_object) else {
        return out;
    };
    for (key, value) in env_obj {
        if out.len() >= MAX_ENV_ENTRIES {
            break;
        }
        let Some(val_str) = value.as_str() else {
            continue;
        };
        if !is_valid_env_entry(key, val_str) {
            continue;
        }
        out.insert(key.to_owned(), val_str.to_owned());
    }
    out
}

/// Validates that an environment key/value pair is safe to pass to OS process creation.
#[must_use]
pub(crate) fn is_valid_env_entry(key: &str, value: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_ENV_VALUE_BYTES
        && value.len() <= MAX_ENV_VALUE_BYTES
        && !key.contains('=')
        && !key.contains('\0')
        && !value.contains('\0')
}
