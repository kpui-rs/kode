// @author kongweiguang
#![deny(unsafe_code)]

//! One page identity shared by navigation, history, breadcrumbs, and localized search.

use kode_core::i18n::LocaleId;

/// The eight real pages exposed by the six Settings categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SettingsPageId {
    AppearanceGeneral,
    KeymapOverview,
    EditorGeneral,
    EditorFontTabs,
    VersionControlGit,
    LanguagesLsp,
    ToolsTerminal,
    ToolsPluginsAbout,
}

impl SettingsPageId {
    pub(crate) const ALL: [Self; 8] = [
        Self::AppearanceGeneral,
        Self::KeymapOverview,
        Self::EditorGeneral,
        Self::EditorFontTabs,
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
            7 | 8 => Self::ToolsPluginsAbout,
            _ => Self::AppearanceGeneral,
        }
    }

    /// Returns the parent category used by both tree grouping and breadcrumbs.
    pub(crate) const fn category(self) -> usize {
        match self {
            Self::AppearanceGeneral => 0,
            Self::KeymapOverview => 1,
            Self::EditorGeneral | Self::EditorFontTabs => 2,
            Self::VersionControlGit => 3,
            Self::LanguagesLsp => 4,
            Self::ToolsTerminal | Self::ToolsPluginsAbout => 5,
        }
    }

    /// Uses one Fluent key for every page projection.
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::AppearanceGeneral => "settings-page-appearance",
            Self::KeymapOverview => "settings-page-keymap",
            Self::EditorGeneral => "settings-page-editor-general",
            Self::EditorFontTabs => "settings-page-font-tabs",
            Self::VersionControlGit => "settings-page-git",
            Self::LanguagesLsp => "settings-page-lsp",
            Self::ToolsTerminal => "settings-page-terminal",
            Self::ToolsPluginsAbout => "settings-page-plugins-about",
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
        [LocaleId::EnUs, LocaleId::ZhCn].into_iter().any(|locale| {
            let settings = kode_core::i18n::domain_source(locale, "settings");
            let common = kode_core::i18n::domain_source(locale, "common");
            settings.is_some_and(|source| contains_translation(source, &keys, &needle))
                || common.is_some_and(|source| {
                    contains_translation(source, self.setting_keys(), &needle)
                })
        })
    }

    /// Indexes actual visible titles and descriptions in addition to localized synonyms.
    const fn setting_keys(self) -> &'static [&'static str] {
        match self {
            Self::AppearanceGeneral => &[
                "common-settings-backend-title",
                "common-settings-backend-desc",
            ],
            Self::KeymapOverview => &[
                "common-settings-sc-everywhere",
                "common-settings-sc-actions",
                "common-settings-sc-files",
                "common-settings-sc-settings",
                "common-settings-sc-close-tab",
                "common-settings-sc-docks",
            ],
            Self::EditorGeneral => &[
                "common-settings-wrap-title",
                "common-settings-wrap-desc",
                "common-settings-autosave-title",
                "common-settings-autosave-desc",
                "common-settings-linenum-title",
                "common-settings-linenum-desc",
                "common-settings-minimap-title",
                "common-settings-minimap-desc",
            ],
            Self::EditorFontTabs => &[
                "common-settings-fontsize-title",
                "common-settings-fontsize-desc",
                "common-settings-tabsize-title",
                "common-settings-tabsize-desc",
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
            ],
            Self::ToolsTerminal => &[
                "common-settings-term-shell-title",
                "common-settings-term-shell-desc",
                "common-settings-term-close-title",
                "common-settings-term-close-desc",
            ],
            Self::ToolsPluginsAbout => &[
                "common-settings-plugins-auto-title",
                "common-settings-plugins-auto-desc",
                "common-settings-about-lic",
            ],
        }
    }

    /// Keeps the searchable setting vocabulary with the translated page catalog.
    const fn search_key(self) -> &'static str {
        match self {
            Self::AppearanceGeneral => "settings-search-appearance",
            Self::KeymapOverview => "settings-search-keymap",
            Self::EditorGeneral => "settings-search-editor-general",
            Self::EditorFontTabs => "settings-search-font-tabs",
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

pub(crate) const CATEGORY_KEYS: [&str; 6] = [
    "settings-tree-appearance",
    "settings-tree-keymap",
    "settings-tree-editor",
    "settings-tree-git",
    "settings-tree-languages",
    "settings-tree-tools",
];

/// A cursor retains forward entries until the user chooses a different page.
#[derive(Clone, Debug)]
pub(crate) struct SettingsNavigation {
    pub(crate) history: Vec<SettingsPageId>,
    pub(crate) cursor: usize,
    pub(crate) expanded: [bool; 6],
}

impl Default for SettingsNavigation {
    fn default() -> Self {
        Self {
            history: vec![SettingsPageId::AppearanceGeneral],
            cursor: 0,
            expanded: [true; 6],
        }
    }
}

impl SettingsNavigation {
    /// Returns the currently selected page without exposing invalid history offsets.
    pub(crate) fn current(&self) -> SettingsPageId {
        self.history
            .get(self.cursor)
            .copied()
            .unwrap_or(SettingsPageId::AppearanceGeneral)
    }

    /// Avoids duplicate history and discards the abandoned forward branch.
    pub(crate) fn select(&mut self, page: SettingsPageId) {
        if self.current() == page {
            return;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(page);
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
        assert_eq!(CATEGORY_KEYS.len(), 6);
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
