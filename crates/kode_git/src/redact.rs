// @author kongweiguang
#![deny(unsafe_code)]

//! Secret redaction for Git command arguments, console audit logs, and stderr excerpts.

use std::ffi::OsString;

const SECRET_KEYS: &[&str] = &[
    "token=",
    "access_token=",
    "auth=",
    "authorization:",
    "password=",
    "passwd=",
    "--password=",
    "secret=",
    "api_key=",
    "apikey=",
    "bearer ",
];

const SECRET_PREFIXES: &[&str] = &[
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "sk-",
    "AKIA",
];

/// Redacts sensitive values inside a raw command or stderr string.
#[must_use]
pub fn redact_text(input: &str) -> String {
    let mut output = redact_url_userinfo(input);
    for key in SECRET_KEYS {
        output = redact_key_value(&output, key);
    }
    for prefix in SECRET_PREFIXES {
        output = redact_token_prefix(&output, prefix);
    }
    output
}

/// Formats and redacts a Git argv slice for display in `GitConsoleLog`.
#[must_use]
pub fn redact_argv(argv: &[OsString]) -> String {
    let joined = argv
        .iter()
        .map(|arg| arg.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    redact_text(&joined)
}

/// Redacts `user:pass@` credentials embedded in URLs while preserving host and path.
fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = scheme_pos + 3;
        out.push_str(&rest[..after_scheme]);
        rest = &rest[after_scheme..];
        let seg_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>'))
            .unwrap_or(rest.len());
        let segment = &rest[..seg_end];
        if let Some(at_pos) = segment.rfind('@') {
            let userinfo = &segment[..at_pos];
            if userinfo.contains(':') {
                out.push_str("***:***@");
            } else {
                out.push_str("***@");
            }
            out.push_str(&segment[at_pos + 1..]);
        } else {
            out.push_str(segment);
        }
        rest = &rest[seg_end..];
    }
    out.push_str(rest);
    out
}

/// Case-insensitively replaces the value following `key` up to the next delimiter.
fn redact_key_value(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0_usize;
    while let Some(rel) = lower[cursor..].find(key) {
        let start = cursor + rel;
        let val_start = start + key.len();
        out.push_str(&input[cursor..val_start]);
        let rest = &input[val_start..];
        let val_start_ws = rest.len() - rest.trim_start_matches(' ').len();
        out.push_str(&rest[..val_start_ws]);
        let after_ws = &rest[val_start_ws..];
        let val_end = if key == "authorization:" {
            after_ws.find(['\r', '\n']).unwrap_or(after_ws.len())
        } else {
            after_ws
                .find(|c: char| c.is_whitespace() || matches!(c, '&' | ';' | '"' | '\'' | ')' | ','))
                .unwrap_or(after_ws.len())
        };
        if val_end > 0 {
            out.push_str("***");
        }
        cursor = val_start + val_start_ws + val_end;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Masks tokens beginning with known provider prefixes (`ghp_`, `glpat-`, etc.).
fn redact_token_prefix(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let end = after
            .find(|c: char| {
                !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            })
            .unwrap_or(after.len());
        out.push_str(prefix);
        out.push_str("***");
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}
