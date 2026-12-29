// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-BASE-2 runtime bridge; UI call sites migrate onto Fluent keys in follow-up WPs"
)]

//! Thin runtime bridge connecting `apps/kode` to `kode_core::i18n`.
//!
//! Centralizes locale detection, atomic revision reads, and shorthand lookup
//! helpers so UI emitters never depend directly on `.ftl` storage details.

use kode_core::i18n::{
    self, ArgValue, LocaleChoice, LocaleId, normalize_locale_tag, resolve_locale_choice,
};

/// Returns the formatted string for `key` in the active workbench locale.
pub(crate) fn tr(key: &str) -> String {
    i18n::t(key)
}

/// Returns the formatted string for `key` with named arguments.
pub(crate) fn tr_args(key: &str, args: &[(&str, ArgValue<'_>)]) -> String {
    i18n::t_args(key, args)
}

/// Returns the formatted string for a pluralized message keyed by `$count`.
pub(crate) fn tr_count(key: &str, count: i64) -> String {
    i18n::t_count(key, count)
}

/// Returns the currently active UI locale.
pub(crate) fn app_locale() -> LocaleId {
    i18n::current_locale()
}

/// Serializes unit tests that mutate or assert on global locale revision stability.
#[cfg(test)]
pub(crate) fn test_locale_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Formats `key` in an explicit `locale` without mutating the process-global locale state.
#[cfg(test)]
pub(crate) fn tr_args_in(locale: LocaleId, key: &str, args: &[(&str, ArgValue<'_>)]) -> String {
    let primary = i18n::load_embedded_locale(locale).unwrap_or_default();
    let fallback = i18n::load_embedded_locale(LocaleId::EnUs).unwrap_or_default();
    i18n::format_message(
        &i18n::EvalContext {
            locale,
            args,
            platform: i18n::current_platform(),
            primary: &primary,
            fallback: &fallback,
            debug_missing: false,
        },
        key,
    )
}

/// Formats a parameterless `key` in an explicit `locale` without touching global state.
#[cfg(test)]
pub(crate) fn tr_in(locale: LocaleId, key: &str) -> String {
    tr_args_in(locale, key, &[])
}

/// Formats a pluralized `key` in an explicit `locale` without touching global state.
#[cfg(test)]
pub(crate) fn tr_count_in(locale: LocaleId, key: &str, count: i64) -> String {
    tr_args_in(locale, key, &[("count", ArgValue::Int(count))])
}

/// Switches the active UI locale atomically, bumping `app_locale_revision()` on change.
pub(crate) fn set_app_locale(locale: LocaleId) {
    i18n::set_locale(locale);
}

/// Returns the monotonic revision incremented on locale, debug, or override updates.
pub(crate) fn app_locale_revision() -> u64 {
    i18n::revision()
}

/// Detects the preferred locale from standard environment variables, defaulting to `en-US`.
pub(crate) fn detect_os_locale() -> LocaleId {
    let raw = std::env::var("KODE_LOCALE")
        .ok()
        .or_else(|| std::env::var("LC_ALL").ok())
        .or_else(|| std::env::var("LANG").ok());
    resolve_locale_choice(LocaleChoice::Auto, raw.as_deref())
}

/// Parses a persisted locale setting (`"auto"`, `"en-US"`, `"zh-CN"`, etc.) and applies it.
pub(crate) fn apply_locale_setting(value: &str) -> LocaleId {
    let choice = if value.trim().eq_ignore_ascii_case("auto") {
        LocaleChoice::Auto
    } else if let Some(locale) = normalize_locale_tag(value) {
        LocaleChoice::Fixed(locale)
    } else {
        LocaleChoice::Auto
    };
    let resolved = match choice {
        LocaleChoice::Auto => detect_os_locale(),
        LocaleChoice::Fixed(locale) => locale,
    };
    set_app_locale(resolved);
    resolved
}

/// Returns the localized display label for a tab while preserving stable internal `path` identity.
pub(crate) fn display_tab_label(path: &str, label: &str) -> String {
    if path == "Welcome" {
        tr("editor-welcome-title")
    } else {
        label.to_owned()
    }
}

/// Returns the localized branch pill label, translating the synthetic `"No repository"` sentinel.
pub(crate) fn display_branch_label(branch: &str) -> String {
    if branch == "No repository" {
        tr("git-no-repo")
    } else {
        branch.to_owned()
    }
}

/// Returns the localized display name for generic language labels such as `"Plain Text"`.
pub(crate) fn display_language_name(name: &str) -> String {
    if name.eq_ignore_ascii_case("Plain Text") {
        tr("statusbar-lang-plain-text")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_formats_keys_and_resolves_locale_settings() {
        assert_eq!(apply_locale_setting("zh-CN"), LocaleId::ZhCn);
        assert_eq!(app_locale(), LocaleId::ZhCn);
        assert_eq!(tr("common-save"), "保存");
        assert_eq!(tr_count("explorer-file-count", 2), "2 个文件");
        assert_eq!(
            tr_args("editor-tab-close", &[("name", ArgValue::Str("mod.rs"))]),
            "关闭 mod.rs"
        );
        assert!(app_locale_revision() >= 1);

        assert_eq!(apply_locale_setting("en-US"), LocaleId::EnUs);
        assert_eq!(tr("common-save"), "Save");
        assert_eq!(tr_count("explorer-file-count", 1), "1 file");
    }
}
