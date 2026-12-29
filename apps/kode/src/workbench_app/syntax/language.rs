// @author kongweiguang
#![deny(unsafe_code)]

//! Language detection, per-tab manual overrides, and Tree-sitter readiness reporting.

use std::sync::atomic::{AtomicU8, Ordering};

use kode_editor::{Language, LanguageResolution};

const TS_STATUS_LANGS: usize = 15;
static TS_STATUS: [AtomicU8; TS_STATUS_LANGS] = [
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
];

/// Returns the statusbar language name covering all 35 built-in languages with Plain Text fallback.
pub(crate) fn language_label(path: &str) -> &'static str {
    language_label_for(path, None)
}

/// Resolves the language for syntax highlighting from file path alone.
fn resolve_editor_language(path: &str) -> Option<Language> {
    Language::from_path(path)
}

/// Resolves the active language honoring a manual per-tab override before path detection.
pub(crate) fn resolve_language(
    path: &str,
    language_override: Option<LanguageResolution>,
) -> Option<Language> {
    language_override.map_or_else(|| Language::from_path(path), LanguageResolution::language)
}

/// Returns the statusbar language name using path lookup with optional first-line shebang fallback.
pub(crate) fn language_label_for(path: &str, first_line: Option<&str>) -> &'static str {
    resolve_editor_language(path)
        .or_else(|| first_line.and_then(Language::from_shebang))
        .map_or("Plain Text", Language::display_name)
}

/// Returns the statusbar language name honoring a manual per-tab override.
pub(crate) fn language_label_with_override(
    path: &str,
    language_override: Option<LanguageResolution>,
) -> &'static str {
    match language_override {
        Some(LanguageResolution::PlainText) => "Plain Text",
        Some(LanguageResolution::Highlighted(lang)) => lang.display_name(),
        None => language_label(path),
    }
}

/// Publishes the worker-observed grammar readiness into lock-free status slots.
pub(crate) fn publish_ts_ready(language: Language, ready: bool) {
    if let Some(index) = ts_status_index(language) {
        TS_STATUS[index].store(u8::from(ready), Ordering::Release);
    }
}

fn ts_status_index(language: Language) -> Option<usize> {
    match language {
        Language::Rust => Some(0),
        Language::Toml => Some(1),
        Language::Json => Some(2),
        Language::Markdown => Some(3),
        Language::TypeScript => Some(4),
        Language::Python => Some(5),
        Language::C => Some(6),
        Language::Shell => Some(7),
        Language::Yaml => Some(8),
        Language::Html => Some(9),
        Language::Java => Some(10),
        Language::JavaScript => Some(11),
        Language::Jsx => Some(12),
        Language::Tsx => Some(13),
        Language::Cpp => Some(14),
        _ => None,
    }
}

/// Returns the active syntax engine label exposed to UIA on the statusbar language pill.
pub(crate) fn syntax_engine_status(language_name: &str) -> &'static str {
    let ready = Language::ALL
        .into_iter()
        .find(|lang| lang.display_name().eq_ignore_ascii_case(language_name))
        .and_then(ts_status_index)
        .is_some_and(|index| TS_STATUS[index].load(Ordering::Acquire) == 1);
    if ready {
        "Tree-sitter"
    } else {
        "Built-in fallback"
    }
}

/// Returns true only for the two Markdown extensions that expose the v7 preview eye.
pub(crate) fn is_markdown_path(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}
