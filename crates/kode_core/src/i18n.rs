// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-Rust Fluent (`.ftl`) internationalization foundation for Kode.
//!
//! Provides bilingual `en-US` (source/fallback) and `zh-CN` domain catalogs embedded
//! with zero external crate dependencies, atomic runtime locale switching without
//! memory leaks, plural and platform selectors, and debug missing-key highlighting.

mod ast;
mod catalog;
mod eval;
mod parser;

#[cfg(test)]
mod tests;

pub use ast::{FtlParseError, MessagePattern, ParsedCatalog, PatternPart, SelectVariant};
pub use catalog::{
    DOMAINS, I18nState, LocaleChoice, MAX_EXTERNAL_FTL_BYTES, MAX_EXTERNAL_FTL_ENTRIES,
    domain_source, global_state, load_embedded_locale, normalize_locale_tag, resolve_locale_choice,
    validate_external_ftl,
};
pub use eval::{
    ArgValue, EvalContext, LocaleId, MAX_MESSAGE_REF_DEPTH, current_platform, format_message,
    format_message_checked, plural_category,
};
pub use parser::parse_ftl;

/// Returns the active process-wide UI locale.
#[must_use]
pub fn current_locale() -> LocaleId {
    global_state().locale()
}

/// Switches the active process-wide UI locale, incrementing `revision()` on change.
pub fn set_locale(locale: LocaleId) {
    global_state().set_locale(locale);
}

/// Switches the active UI locale from a BCP-47/POSIX tag; returns `false` if unsupported.
#[must_use]
pub fn set_locale_tag(tag: &str) -> bool {
    let Some(locale) = normalize_locale_tag(tag) else {
        return false;
    };
    set_locale(locale);
    true
}

/// Returns the monotonic revision incremented on every locale, debug, or override update.
#[must_use]
pub fn revision() -> u64 {
    global_state().revision()
}

/// Enables or disables `[[MISSING:key]]` highlighting for unresolved keys.
pub fn set_debug_missing(enabled: bool) {
    global_state().set_debug_missing(enabled);
}

/// Returns whether missing keys are highlighted with `[[MISSING:key]]`.
#[must_use]
pub fn is_debug_missing() -> bool {
    global_state().is_debug_missing()
}

/// Formats a parameterless message key in the active locale.
#[must_use]
pub fn t(key: &str) -> String {
    global_state().format_current(key, &[])
}

/// Formats a message key with named arguments in the active locale.
#[must_use]
pub fn t_args(key: &str, args: &[(&str, ArgValue<'_>)]) -> String {
    global_state().format_current(key, args)
}

/// Formats a pluralized message key taking a `$count` argument.
#[must_use]
pub fn t_count(key: &str, count: i64) -> String {
    global_state().format_current(key, &[("count", ArgValue::Int(count))])
}

/// Formats a message key with an explicit `$platform` selector override.
#[must_use]
pub fn t_with_platform(key: &str, platform: &str, args: &[(&str, ArgValue<'_>)]) -> String {
    global_state().format(key, platform, args)
}
