// @author kongweiguang
#![deny(unsafe_code)]

//! Embedded bilingual Fluent catalogs, locale normalization, and atomic runtime state.
//!
//! Avoids unbounded string leaking by storing parsed catalogs in `Arc<ParsedCatalog>`
//! slots swapped behind `RwLock` with monotonic `AtomicU64` revision tracking.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use super::eval::{ArgValue, EvalContext, LocaleId, current_platform, format_message};
use super::ast::{FtlParseError, ParsedCatalog};
use super::parser::parse_ftl;

/// Ordered list of domain `.ftl` files bundled for every built-in locale.
pub const DOMAINS: [&str; 12] = [
    "common",
    "commands",
    "explorer",
    "editor",
    "git",
    "lsp",
    "terminal",
    "search",
    "settings",
    "statusbar",
    "dialogs",
    "welcome",
];

/// Maximum accepted byte size for an external override `.ftl` resource.
pub const MAX_EXTERNAL_FTL_BYTES: usize = 256 * 1024;

/// Maximum accepted message count for an external override `.ftl` resource.
pub const MAX_EXTERNAL_FTL_ENTRIES: usize = 4_096;

/// Persisted display-language preference allowing OS auto-detection or an explicit locale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocaleChoice {
    /// Detect from the operating system locale tag, defaulting to `en-US`.
    #[default]
    Auto,
    /// Pin an explicit built-in locale.
    Fixed(LocaleId),
}

/// Returns the embedded `.ftl` source text for `(locale, domain)`.
#[must_use]
pub const fn domain_source(locale: LocaleId, domain: &str) -> Option<&'static str> {
    match locale {
        LocaleId::EnUs => match domain.as_bytes() {
            b"common" => Some(include_str!("../../locales/en-US/common.ftl")),
            b"commands" => Some(include_str!("../../locales/en-US/commands.ftl")),
            b"explorer" => Some(include_str!("../../locales/en-US/explorer.ftl")),
            b"editor" => Some(include_str!("../../locales/en-US/editor.ftl")),
            b"git" => Some(include_str!("../../locales/en-US/git.ftl")),
            b"lsp" => Some(include_str!("../../locales/en-US/lsp.ftl")),
            b"terminal" => Some(include_str!("../../locales/en-US/terminal.ftl")),
            b"search" => Some(include_str!("../../locales/en-US/search.ftl")),
            b"settings" => Some(include_str!("../../locales/en-US/settings.ftl")),
            b"statusbar" => Some(include_str!("../../locales/en-US/statusbar.ftl")),
            b"dialogs" => Some(include_str!("../../locales/en-US/dialogs.ftl")),
            b"welcome" => Some(include_str!("../../locales/en-US/welcome.ftl")),
            _ => None,
        },
        LocaleId::ZhCn => match domain.as_bytes() {
            b"common" => Some(include_str!("../../locales/zh-CN/common.ftl")),
            b"commands" => Some(include_str!("../../locales/zh-CN/commands.ftl")),
            b"explorer" => Some(include_str!("../../locales/zh-CN/explorer.ftl")),
            b"editor" => Some(include_str!("../../locales/zh-CN/editor.ftl")),
            b"git" => Some(include_str!("../../locales/zh-CN/git.ftl")),
            b"lsp" => Some(include_str!("../../locales/zh-CN/lsp.ftl")),
            b"terminal" => Some(include_str!("../../locales/zh-CN/terminal.ftl")),
            b"search" => Some(include_str!("../../locales/zh-CN/search.ftl")),
            b"settings" => Some(include_str!("../../locales/zh-CN/settings.ftl")),
            b"statusbar" => Some(include_str!("../../locales/zh-CN/statusbar.ftl")),
            b"dialogs" => Some(include_str!("../../locales/zh-CN/dialogs.ftl")),
            b"welcome" => Some(include_str!("../../locales/zh-CN/welcome.ftl")),
            _ => None,
        },
    }
}

/// Normalizes a BCP-47 or POSIX locale tag into a supported `LocaleId`.
#[must_use]
pub fn normalize_locale_tag(tag: &str) -> Option<LocaleId> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace('_', "-").to_ascii_lowercase();
    let base = normalized.split('-').next().unwrap_or("");
    match base {
        "zh" => Some(LocaleId::ZhCn),
        "en" => Some(LocaleId::EnUs),
        _ => None,
    }
}

/// Resolves a `LocaleChoice` using an optional OS locale tag, defaulting to `en-US`.
#[must_use]
pub fn resolve_locale_choice(choice: LocaleChoice, os_tag: Option<&str>) -> LocaleId {
    match choice {
        LocaleChoice::Fixed(locale) => locale,
        LocaleChoice::Auto => os_tag.and_then(normalize_locale_tag).unwrap_or(LocaleId::EnUs),
    }
}

/// Validates and parses an untrusted external `.ftl` override with size and entry bounds.
pub fn validate_external_ftl(source: &str) -> Result<ParsedCatalog, FtlParseError> {
    if source.len() > MAX_EXTERNAL_FTL_BYTES {
        return Err(FtlParseError {
            line: 1,
            message: format!(
                "external ftl exceeds maximum byte size ({} > {})",
                source.len(),
                MAX_EXTERNAL_FTL_BYTES
            ),
        });
    }
    let catalog = parse_ftl(source)?;
    if catalog.len() > MAX_EXTERNAL_FTL_ENTRIES {
        return Err(FtlParseError {
            line: 1,
            message: format!(
                "external ftl exceeds maximum entry count ({} > {})",
                catalog.len(),
                MAX_EXTERNAL_FTL_ENTRIES
            ),
        });
    }
    Ok(catalog)
}

/// Parses and merges all embedded domain `.ftl` files for a single built-in locale.
pub fn load_embedded_locale(locale: LocaleId) -> Result<ParsedCatalog, (&'static str, FtlParseError)> {
    let mut merged = ParsedCatalog::new();
    for domain in DOMAINS {
        let Some(source) = domain_source(locale, domain) else {
            continue;
        };
        let parsed = parse_ftl(source).map_err(|err| (domain, err))?;
        merged.merge_from(&parsed);
    }
    Ok(merged)
}

/// Thread-safe i18n runtime supporting instant locale swaps and bounded overrides.
#[derive(Debug)]
pub struct I18nState {
    active: AtomicU8,
    debug_missing: AtomicBool,
    revision: AtomicU64,
    bundles: RwLock<[Arc<ParsedCatalog>; 2]>,
}

impl Default for I18nState {
    fn default() -> Self {
        Self::from_embedded()
    }
}

impl I18nState {
    /// Constructs a state initialized from the embedded `en-US` and `zh-CN` `.ftl` catalogs.
    #[must_use]
    pub fn from_embedded() -> Self {
        let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_default();
        let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_default();
        Self::new(LocaleId::EnUs, en, zh)
    }

    /// Constructs a state from explicit primary catalogs (useful for isolated unit tests).
    #[must_use]
    pub fn new(initial: LocaleId, en_us: ParsedCatalog, zh_cn: ParsedCatalog) -> Self {
        Self {
            active: AtomicU8::new(initial.index()),
            debug_missing: AtomicBool::new(false),
            revision: AtomicU64::new(1),
            bundles: RwLock::new([Arc::new(en_us), Arc::new(zh_cn)]),
        }
    }

    /// Returns the currently active locale.
    #[must_use]
    pub fn locale(&self) -> LocaleId {
        LocaleId::from_index(self.active.load(Ordering::Acquire))
    }

    /// Switches the active locale, bumping `revision()` only when the locale changes.
    pub fn set_locale(&self, locale: LocaleId) {
        let prev = self.active.swap(locale.index(), Ordering::AcqRel);
        if prev != locale.index() {
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Returns the monotonic revision incremented on locale, debug, or override changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Enables or disables `[[MISSING:key]]` highlighting for unresolved keys.
    pub fn set_debug_missing(&self, enabled: bool) {
        let prev = self.debug_missing.swap(enabled, Ordering::AcqRel);
        if prev != enabled {
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Returns whether missing keys are highlighted with `[[MISSING:key]]`.
    #[must_use]
    pub fn is_debug_missing(&self) -> bool {
        self.debug_missing.load(Ordering::Acquire)
    }

    /// Applies a validated override catalog on top of `locale` without leaking memory.
    pub fn apply_override(&self, locale: LocaleId, overrides: &ParsedCatalog) {
        let mut guard = match self.bundles.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let slot = usize::from(locale.index());
        let mut next = (*guard[slot]).clone();
        next.merge_from(overrides);
        guard[slot] = Arc::new(next);
        self.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// Formats `key` using the active locale, falling back to `en-US` when absent.
    #[must_use]
    pub fn format(&self, key: &str, platform: &str, args: &[(&str, ArgValue<'_>)]) -> String {
        let locale = self.locale();
        let debug_missing = self.is_debug_missing();
        let (primary, fallback) = {
            let guard = match self.bundles.read() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            (
                Arc::clone(&guard[usize::from(locale.index())]),
                Arc::clone(&guard[usize::from(LocaleId::EnUs.index())]),
            )
        };
        let ctx = EvalContext {
            locale,
            args,
            platform,
            primary: &primary,
            fallback: &fallback,
            debug_missing,
        };
        format_message(&ctx, key)
    }

    /// Convenience helper formatting with the host build target platform.
    #[must_use]
    pub fn format_current(&self, key: &str, args: &[(&str, ArgValue<'_>)]) -> String {
        self.format(key, current_platform(), args)
    }
}

/// Returns the process-wide embedded `I18nState` singleton.
#[must_use]
pub fn global_state() -> &'static I18nState {
    static STATE: OnceLock<I18nState> = OnceLock::new();
    STATE.get_or_init(I18nState::from_embedded)
}
