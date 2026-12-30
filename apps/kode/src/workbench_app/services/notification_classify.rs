// @author kongweiguang
#![deny(unsafe_code)]

//! Legacy single-string notice severity classifier.
//!
//! Zero-count summary clauses (such as `failed 0` or `conflicts 0`) and path suffixes
//! on known success prefixes are stripped before keyword checks so routine completions
//! never appear with a red error icon.

use super::notifications::ToastSeverity;

/// Strips zero-count diagnostic tokens (e.g. `failed 0`, `conflicts 0`) on digit boundaries.
fn strip_zero_count_tokens(lower: &str) -> String {
    const ZERO_PATTERNS: &[&str] = &[
        "conflicts 0",
        "conflict 0",
        "failed 0",
        "errors 0",
        "error 0",
        "skipped 0",
        "0 conflicts",
        "0 conflict",
        "0 failed",
        "0 errors",
        "0 error",
        "0 skipped",
    ];
    let mut cleaned = lower.to_owned();
    for pat in ZERO_PATTERNS {
        let mut out = String::with_capacity(cleaned.len());
        let mut rest = cleaned.as_str();
        while let Some(pos) = rest.find(pat) {
            let after = &rest[pos + pat.len()..];
            let next_is_digit = after.as_bytes().first().is_some_and(u8::is_ascii_digit);
            let prev_is_digit = rest.as_bytes()[..pos].last().is_some_and(u8::is_ascii_digit);
            if !next_is_digit && !prev_is_digit {
                out.push_str(&rest[..pos]);
            } else {
                out.push_str(&rest[..pos + pat.len()]);
            }
            rest = after;
        }
        out.push_str(rest);
        cleaned = out;
    }
    cleaned
}

/// Returns the operation prefix for path-echoing notices so filenames like `error.rs`
/// do not trigger error severity when the operation succeeded.
fn notice_classification_head(lower: &str) -> &str {
    const PATH_ECHO_PREFIXES: &[&str] = &[
        "duplicated to:",
        "copied:",
        "cut:",
        "moved to trash:",
        "replaced 1 match:",
        "switched workspace:",
        "已创建副本：",
        "已复制：",
        "已剪切：",
        "已移至回收站：",
        "已替换 1 处匹配：",
        "已切换工作区：",
    ];
    for prefix in PATH_ECHO_PREFIXES {
        if lower.starts_with(prefix) {
            return prefix;
        }
    }
    lower
}

/// Classifies legacy single-string notices so real failures stay sticky while routine updates expire.
pub(crate) fn classify_legacy_notice(text: &str) -> ToastSeverity {
    let lower = text.to_ascii_lowercase();
    let head = notice_classification_head(&lower);
    let cleaned = strip_zero_count_tokens(head);
    if cleaned.contains("failed")
        || cleaned.contains("error")
        || cleaned.contains("aborted")
        || cleaned.contains("cannot")
        || cleaned.contains("unable")
        || cleaned.contains("conflict")
        || cleaned.contains("could not")
        || cleaned.contains("冲突")
        || cleaned.contains("失败")
    {
        ToastSeverity::Error
    } else if cleaned.contains("warning")
        || cleaned.contains("warn")
        || cleaned.contains("skipped")
        || cleaned.contains("blocked")
        || cleaned.contains("阻止")
    {
        ToastSeverity::Warning
    } else if cleaned.contains("success")
        || cleaned.contains("saved")
        || cleaned.contains("committed")
        || cleaned.contains("duplicated")
        || cleaned.contains("replaced ")
        || cleaned.contains("rebased ")
        || cleaned.contains("merged")
        || cleaned.contains("cherry-picked")
        || cleaned.contains("reverted")
        || cleaned.contains("created branch ")
        || cleaned.contains("created and switched to branch ")
        || cleaned.contains("created tag ")
        || cleaned.contains("stashed changes")
        || cleaned.contains("applied and dropped")
        || cleaned.contains("applied stash@{")
        || cleaned.contains("dropped stash@{")
        || cleaned.contains("已创建副本")
        || cleaned.contains("已创建分支")
        || cleaned.contains("已创建并切换到分支")
        || (cleaned.contains("已在 ") && cleaned.contains("创建标签"))
        || cleaned.contains("已替换")
        || cleaned.contains("已遴选")
        || cleaned.contains("已回退")
        || cleaned.contains("已应用")
        || cleaned.contains("已储藏")
        || cleaned.contains("已贮藏")
        || cleaned.contains("已删除储藏")
    {
        ToastSeverity::Success
    } else {
        ToastSeverity::Info
    }
}
