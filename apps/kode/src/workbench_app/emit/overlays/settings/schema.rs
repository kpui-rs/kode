// @author kongweiguang
#![deny(unsafe_code)]

//! One page identity shared by navigation, history, breadcrumbs, and localized search.

use kode_core::i18n::LocaleId;

/// The ten real pages exposed by the eight Settings categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SettingsPageId {
    AppearanceGeneral,
    KeymapOverview,
    EditorGeneral,
    EditorFontTabs,
    EditorFormatting,
    Plugins,
    VersionControlGit,
    LanguagesLsp,
    ToolsTerminal,
    ToolsPluginsAbout,
}

impl SettingsPageId {
    pub(crate) const ALL: [Self; 10] = [
        Self::AppearanceGeneral,
        Self::KeymapOverview,
        Self::EditorGeneral,
        Self::EditorFontTabs,
        Self::EditorFormatting,
        Self::Plugins,
        Self::VersionControlGit,
        Self::LanguagesLsp,
        Self::ToolsTerminal,
        Self::ToolsPluginsAbout,
    ];

    /// Rejects unknown route values rather than navigating to an unrelated page.
    pub(crate) fn from_raw(raw: u8) -> Option<Self> {
        Self::ALL.get(usize::from(raw)).copied()
    }

    /// Preserves the legacy category route order for existing callers.
    pub(crate) const fn from_legacy(index: usize) -> Self {
        match index {
            1 | 4 => Self::EditorGeneral,
            2 => Self::ToolsTerminal,
            3 => Self::KeymapOverview,
            5 => Self::VersionControlGit,
            6 => Self::LanguagesLsp,
            7 => Self::ToolsPluginsAbout,
            8 => Self::Plugins,
            _ => Self::AppearanceGeneral,
        }
    }

    /// Returns the parent category used by both tree grouping and breadcrumbs.
    pub(crate) const fn category(self) -> usize {
        match self {
            Self::AppearanceGeneral => 0,
            Self::KeymapOverview => 1,
            Self::EditorGeneral | Self::EditorFontTabs | Self::EditorFormatting => 2,
            Self::Plugins => 3,
            Self::VersionControlGit => 4,
            Self::LanguagesLsp => 5,
            Self::ToolsTerminal => 6,
            Self::ToolsPluginsAbout => 7,
        }
    }

    /// Uses one Fluent key for every page projection.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::AppearanceGeneral => "settings-page-appearance",
            Self::KeymapOverview => "settings-page-keymap",
            Self::EditorGeneral => "settings-page-editor-general",
            Self::EditorFontTabs => "settings-page-font-tabs",
            Self::EditorFormatting => "settings-page-formatting",
            Self::Plugins => "settings-page-plugins",
            Self::VersionControlGit => "settings-page-git",
            Self::LanguagesLsp => "settings-page-lsp",
            Self::ToolsTerminal => "settings-page-terminal",
            Self::ToolsPluginsAbout => "settings-cat-about",
        }
    }

    /// Finds page names and setting descriptions in both embedded catalogs.
    pub(crate) fn matches(self, query: &str) -> bool {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        let keys = [
            self.label_key(),
            CATEGORY_KEYS[self.category()],
            self.search_key(),
        ];
        if self.canonical_keys().iter().any(|k| k.to_lowercase().contains(&needle)) {
            return true;
        }
        [LocaleId::EnUs, LocaleId::ZhCn].into_iter().any(|locale| {
            let settings = kode_core::i18n::domain_source(locale, "settings");
            let common = kode_core::i18n::domain_source(locale, "common");
            let row_keys = self.setting_keys();
            settings.is_some_and(|source| {
                contains_translation(source, &keys, &needle)
                    || contains_translation(source, row_keys, &needle)
            }) || common.is_some_and(|source| {
                contains_translation(source, &keys, &needle)
                    || contains_translation(source, row_keys, &needle)
            })
        })
    }

    /// Indexes actual visible titles and descriptions in addition to localized synonyms.
    #[allow(
        clippy::too_many_lines,
        reason = "Explicit per-page search vocabulary stays co-located for bilingual matching"
    )]
    pub(crate) const fn setting_keys(self) -> &'static [&'static str] {
        match self {
            Self::AppearanceGeneral => &[
                "common-settings-appearance-card",
                "common-settings-theme-label",
                "settings-appearance-mode-title",
                "settings-appearance-mode-desc",
                "settings-theme-title",
                "settings-theme-desc",
                "settings-theme-dark",
                "settings-theme-light",
                "settings-theme-midnight",
                "settings-theme-slate",
                "settings-theme-paper",
                "settings-theme-mist",
                "settings-theme-hc-dark",
                "settings-theme-hc-light",
                "common-settings-backend-title",
                "common-settings-backend-desc",
                "settings-ui-language-title",
                "settings-ui-language-desc",
                "settings-ui-language-chinese",
                "settings-ui-language-english",
                "settings-ui-zoom-title",
                "settings-ui-zoom-desc",
                "settings-ui-font-size-title",
                "settings-ui-font-size-desc",
                "settings-statusbar-title",
                "settings-statusbar-desc",
                "common-settings-icon-theme-title",
                "common-settings-icon-theme-desc",
                "common-settings-backdrop-title",
                "common-settings-backdrop-desc",
            ],
            Self::KeymapOverview => &[
                "settings-keymap-preset-title",
                "settings-keymap-preset-desc",
                "common-keymap-preset-default",
                "common-keymap-conflicts-zero",
                "common-keymap-record-title",
                "common-settings-sc-everywhere",
                "common-settings-sc-actions",
                "common-settings-sc-files",
                "common-settings-sc-settings",
                "common-settings-sc-close-tab",
                "common-settings-sc-docks",
                "cmd-git-log",
            ],
            Self::EditorGeneral => &[
                "common-settings-wrap-title",
                "common-settings-wrap-desc",
                "common-settings-autosave-title",
                "common-settings-autosave-desc",
                "common-settings-linenum-title",
                "common-settings-linenum-desc",
                "settings-whitespace-title",
                "settings-whitespace-desc",
                "settings-cursor-style-title",
                "settings-cursor-style-desc",
                "settings-trim-trailing-ws-title",
                "settings-trim-trailing-ws-desc",
                "settings-insert-final-newline-title",
                "settings-insert-final-newline-desc",
            ],
            Self::EditorFontTabs => &[
                "common-settings-fontsize-title",
                "common-settings-fontsize-desc",
                "common-settings-tabsize-title",
                "common-settings-tabsize-desc",
                "settings-font-family-title",
                "settings-font-family-desc",
                "settings-page-font-tabs",
                "common-settings-custom",
            ],
            Self::EditorFormatting => &[
                "settings-formatting-card",
                "settings-formatting-desc",
                "settings-formatting-hook-note",
            ],
            Self::Plugins => &[
                "settings-plugins-manager-title",
                "settings-plugins-filter-all",
                "settings-plugins-filter-installed",
                "settings-plugins-filter-builtin",
                "settings-plugins-filter-user",
                "settings-plugins-reload",
                "settings-plugins-open-folder",
                "settings-plugins-builtin-card",
                "settings-plugins-cap-syntax",
                "settings-plugins-cap-git",
                "settings-plugins-cap-markdown",
                "settings-plugins-cap-terminal",
                "settings-plugins-ext-note",
            ],
            Self::VersionControlGit => &[
                "common-settings-git-refresh-title",
                "common-settings-git-refresh-desc",
                "common-settings-search-ignore-title",
                "common-settings-search-ignore-desc",
            ],
            Self::LanguagesLsp => &[
                "common-settings-lsp-enable-title",
                "common-settings-lsp-enable-desc",
                "common-settings-lsp-curr-status",
                "settings-lsp-autostart-info",
            ],
            Self::ToolsTerminal => &[
                "common-settings-term-shell-title",
                "common-settings-term-shell-desc",
                "common-settings-term-close-title",
                "common-settings-term-close-desc",
            ],
            Self::ToolsPluginsAbout => &[
                "common-settings-about-card",
                "common-settings-about-ver",
                "common-settings-about-lic",
                "common-settings-about-ui",
                "common-settings-about-cfg",
                "common-settings-about-last-write",
            ],
        }
    }

    /// Returns canonical dot-delimited JSONC setting keys owned by this page for key search.
    pub(crate) const fn canonical_keys(self) -> &'static [&'static str] {
        match self {
            Self::AppearanceGeneral => &[
                "workbench.followSystemTheme",
                "workbench.theme",
                "workbench.colorTheme",
                "workbench.themeId",
                "render.backend",
                "workbench.uiScale",
                "workbench.uiFontSize",
                "workbench.locale",
                "workbench.statusBar.hidden",
            ],
            Self::KeymapOverview => &["keyboard.preset", "keyboard.keymap"],
            Self::EditorGeneral => &[
                "editor.wordWrap",
                "files.autoSave",
                "editor.lineNumbers",
                "editor.renderWhitespace",
                "editor.cursorStyle",
                "editor.trimTrailingWhitespaceOnSave",
                "editor.insertFinalNewline",
            ],
            Self::EditorFontTabs => &["editor.fontSize", "editor.tabSize", "editor.fontFamily"],
            Self::EditorFormatting => &["editor.formatOnSave"],
            Self::Plugins => &["plugins.disabled", "plugins.enabled", "plugins.autoActivate"],
            Self::VersionControlGit => &[
                "git.autoRefresh",
                "search.respectIgnoreFiles",
                "git.allowRepositoryHooks",
            ],
            Self::LanguagesLsp => &["lsp.enabled", "lsp.disabledLanguages"],
            Self::ToolsTerminal => &["terminal.shell", "terminal.confirmClose"],
            Self::ToolsPluginsAbout => &["plugins.autoActivate"],
        }
    }

    /// Keeps the searchable setting vocabulary with the translated page catalog.
    const fn search_key(self) -> &'static str {
        match self {
            Self::AppearanceGeneral => "settings-search-appearance",
            Self::KeymapOverview => "settings-search-keymap",
            Self::EditorGeneral => "settings-search-editor-general",
            Self::EditorFontTabs => "settings-search-font-tabs",
            Self::EditorFormatting => "settings-search-formatting",
            Self::Plugins => "settings-search-plugins",
            Self::VersionControlGit => "settings-search-git",
            Self::LanguagesLsp => "settings-search-lsp",
            Self::ToolsTerminal => "settings-search-terminal",
            Self::ToolsPluginsAbout => "settings-search-plugins-about",
        }
    }
}

/// Reads matching Fluent entries without changing the process-wide active language.
fn contains_translation(source: &str, keys: &[&str], needle: &str) -> bool {
    source
        .lines()
        .filter_map(|line| line.split_once('='))
        .any(|(name, value)| keys.contains(&name.trim()) && value.to_lowercase().contains(needle))
}

/// Matches one row's active localized text or canonical setting key against the live query.
///
/// Keeps row highlights in sync with sidebar filtering while numeric-field editing suppresses
/// the search query (callers pass the effective query).
pub(crate) fn setting_row_matches(
    query: &str,
    title: &str,
    description: &str,
    setting_key: &str,
) -> bool {
    let needle = query.trim().to_lowercase();
    !needle.is_empty()
        && (title.to_lowercase().contains(&needle)
            || description.to_lowercase().contains(&needle)
            || setting_key.to_lowercase().contains(&needle))
}

pub(crate) const CATEGORY_KEYS: [&str; 8] = [
    "settings-cat-appearance",
    "settings-cat-keys",
    "settings-cat-editor",
    "settings-page-plugins",
    "settings-tree-git",
    "settings-page-lsp",
    "settings-cat-terminal",
    "settings-cat-about",
];

/// A cursor retains forward entries until the user chooses a different page.
#[derive(Clone, Debug)]
pub(crate) struct SettingsNavigation {
    pub(crate) history: Vec<SettingsPageId>,
    pub(crate) cursor: usize,
    pub(crate) expanded: [bool; 8],
}

impl Default for SettingsNavigation {
    fn default() -> Self {
        Self {
            history: vec![SettingsPageId::AppearanceGeneral],
            cursor: 0,
            expanded: [true; 8],
        }
    }
}

impl SettingsNavigation {
    /// Maximum history entries retained to bound memory during long Settings sessions.
    pub(crate) const MAX_HISTORY: usize = 64;

    /// Returns the currently selected page without exposing invalid history offsets.
    pub(crate) fn current(&self) -> SettingsPageId {
        self.history
            .get(self.cursor)
            .copied()
            .unwrap_or(SettingsPageId::AppearanceGeneral)
    }

    /// Avoids duplicate history, drops abandoned forward entries, and bounds total stack depth.
    pub(crate) fn select(&mut self, page: SettingsPageId) {
        if self.current() == page {
            return;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(page);
        if self.history.len() > Self::MAX_HISTORY {
            let overflow = self.history.len() - Self::MAX_HISTORY;
            self.history.drain(0..overflow);
        }
        self.cursor = self.history.len() - 1;
        self.expanded[page.category()] = true;
    }

    /// Moves only to existing entries and leaves the current page intact at either end.
    pub(crate) fn step(&mut self, forward: bool) {
        if forward && self.cursor + 1 < self.history.len() {
            self.cursor += 1;
        }
        if !forward && self.cursor > 0 {
            self.cursor -= 1;
        }
        self.expanded[self.current().category()] = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{CATEGORY_KEYS, SettingsNavigation, SettingsPageId as Page};

    #[test]
    fn history_truncates_forward_and_search_covers_both_languages() {
        let mut nav = SettingsNavigation::default();
        assert_eq!(CATEGORY_KEYS.len(), 8);
        nav.select(Page::EditorGeneral);
        nav.select(Page::ToolsTerminal);
        nav.step(false);
        assert_eq!(nav.current(), Page::EditorGeneral);
        nav.step(true);
        assert_eq!(nav.current(), Page::ToolsTerminal);
        nav.step(false);
        nav.select(Page::LanguagesLsp);
        nav.step(true);
        assert_eq!(nav.current(), Page::LanguagesLsp);
        assert!(Page::EditorGeneral.matches("自动保存"));
        assert!(Page::VersionControlGit.matches("refresh"));
        assert!(Page::ToolsTerminal.matches("终端"));
        assert!(!Page::KeymapOverview.matches("terminal"));
    }
}
