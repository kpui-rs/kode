// @author kongweiguang
#![deny(unsafe_code)]

//! Built-in declarative `SettingSpec` table driving validation and Settings UI generation.

use super::schema::{SettingDefault, SettingKind, SettingSpec, SettingTierPolicy};
use super::schema_16::{
    BUILTIN_KODE_THEMES, DEFAULT_EDITOR_FONT_SIZE_PX, DEFAULT_KEYMAP_PRESET, DEFAULT_THEME_ID,
    FONT_SIZE_MAX_PX, FONT_SIZE_MIN_PX, MONO_FONT_PRESETS, SettingsCategory16,
};

const LOCALE_OPTIONS: &[&str] = &["en-US", "zh-CN"];
const DENSITY_OPTIONS: &[&str] = &["compact", "default", "comfortable"];
const TAB_SIZE_OPTIONS: &[&str] = &["2", "4", "8"];
const SHELL_OPTIONS: &[&str] = &["pwsh", "powershell", "cmd", "sh"];
const CONFIRM_CLOSE_OPTIONS: &[&str] = &["running", "never", "busy", "always"];
const KEYMAP_OPTIONS: &[&str] = &["intellij-idea", "vscode", "eclipse"];
const RENDER_BACKEND_OPTIONS: &[&str] = &["auto", "gpu", "cpu"];

/// Canonical built-in schema covering all core workbench settings categories.
pub const BUILTIN_SETTING_SPECS: &[SettingSpec] = &[
    SettingSpec {
        key: "workbench.locale",
        category: SettingsCategory16::General,
        title_key: "settings.general.locale",
        desc_key: "settings.general.locale.desc",
        keywords: "language locale i18n en-us zh-cn",
        kind: SettingKind::Choice {
            options: LOCALE_OPTIONS,
        },
        default: SettingDefault::Str("en-US"),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "files.autoSave",
        category: SettingsCategory16::General,
        title_key: "settings.general.auto-save",
        desc_key: "settings.general.auto-save.desc",
        keywords: "autosave save focus blur",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "workbench.colorTheme",
        category: SettingsCategory16::Appearance,
        title_key: "settings.appearance.theme",
        desc_key: "settings.appearance.theme.desc",
        keywords: "theme dark light contrast color",
        kind: SettingKind::Choice {
            options: &BUILTIN_KODE_THEMES,
        },
        default: SettingDefault::Str(DEFAULT_THEME_ID),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "workbench.density",
        category: SettingsCategory16::Appearance,
        title_key: "settings.appearance.density",
        desc_key: "settings.appearance.density.desc",
        keywords: "density spacing compact comfortable",
        kind: SettingKind::Choice {
            options: DENSITY_OPTIONS,
        },
        default: SettingDefault::Str("default"),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "editor.fontSize",
        category: SettingsCategory16::Editor,
        title_key: "settings.editor.font-size",
        desc_key: "settings.editor.font-size.desc",
        keywords: "font size text px zoom",
        kind: SettingKind::IntRange {
            min: FONT_SIZE_MIN_PX as i64,
            max: FONT_SIZE_MAX_PX as i64,
        },
        default: SettingDefault::Int(DEFAULT_EDITOR_FONT_SIZE_PX as i64),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "editor.fontFamily",
        category: SettingsCategory16::Editor,
        title_key: "settings.editor.font-family",
        desc_key: "settings.editor.font-family.desc",
        keywords: "font family mono jetbrains cascadia consolas",
        kind: SettingKind::Choice {
            options: &MONO_FONT_PRESETS,
        },
        default: SettingDefault::Str("JetBrains Mono"),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "editor.tabSize",
        category: SettingsCategory16::Editor,
        title_key: "settings.editor.tab-size",
        desc_key: "settings.editor.tab-size.desc",
        keywords: "tab indent spaces width",
        kind: SettingKind::Choice {
            options: TAB_SIZE_OPTIONS,
        },
        default: SettingDefault::Int(4),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "editor.wordWrap",
        category: SettingsCategory16::Editor,
        title_key: "settings.editor.word-wrap",
        desc_key: "settings.editor.word-wrap.desc",
        keywords: "wrap soft lines",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "editor.lineNumbers",
        category: SettingsCategory16::Editor,
        title_key: "settings.editor.line-numbers",
        desc_key: "settings.editor.line-numbers.desc",
        keywords: "line numbers gutter",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "search.respectIgnoreFiles",
        category: SettingsCategory16::Files,
        title_key: "settings.files.respect-ignore",
        desc_key: "settings.files.respect-ignore.desc",
        keywords: "gitignore ignore search hidden",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "markdown.previewSyncScroll",
        category: SettingsCategory16::Markdown,
        title_key: "settings.markdown.sync-scroll",
        desc_key: "settings.markdown.sync-scroll.desc",
        keywords: "markdown preview scroll sync",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "format.onSave",
        category: SettingsCategory16::Format,
        title_key: "settings.format.on-save",
        desc_key: "settings.format.on-save.desc",
        keywords: "format save rustfmt prettier",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "lsp.enabled",
        category: SettingsCategory16::LanguageServices,
        title_key: "settings.lsp.enabled",
        desc_key: "settings.lsp.enabled.desc",
        keywords: "lsp language server diagnostics completion",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "git.autoRefresh",
        category: SettingsCategory16::Git,
        title_key: "settings.git.auto-refresh",
        desc_key: "settings.git.auto-refresh.desc",
        keywords: "git refresh status diff",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "terminal.shell",
        category: SettingsCategory16::Terminal,
        title_key: "settings.terminal.shell",
        desc_key: "settings.terminal.shell.desc",
        keywords: "terminal shell pwsh cmd sh",
        kind: SettingKind::Choice {
            options: SHELL_OPTIONS,
        },
        default: SettingDefault::Str("pwsh"),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "terminal.confirmClose",
        category: SettingsCategory16::Terminal,
        title_key: "settings.terminal.confirm-close",
        desc_key: "settings.terminal.confirm-close.desc",
        keywords: "terminal close confirm exit",
        kind: SettingKind::Choice {
            options: CONFIRM_CLOSE_OPTIONS,
        },
        default: SettingDefault::Str("busy"),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "plugins.autoActivate",
        category: SettingsCategory16::Plugins,
        title_key: "settings.plugins.auto-activate",
        desc_key: "settings.plugins.auto-activate.desc",
        keywords: "plugins extensions activate startup",
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "keyboard.preset",
        category: SettingsCategory16::Keys,
        title_key: "settings.keys.preset",
        desc_key: "settings.keys.preset.desc",
        keywords: "keymap preset shortcuts idea vscode eclipse",
        kind: SettingKind::Choice {
            options: KEYMAP_OPTIONS,
        },
        default: SettingDefault::Str(DEFAULT_KEYMAP_PRESET),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "ai.endpoint",
        category: SettingsCategory16::Ai,
        title_key: "settings.ai.endpoint",
        desc_key: "settings.ai.endpoint.desc",
        keywords: "ai endpoint url provider",
        kind: SettingKind::String,
        default: SettingDefault::Str(""),
        tier_policy: SettingTierPolicy::WorkspaceAllowed,
    },
    SettingSpec {
        key: "ai.apiKey",
        category: SettingsCategory16::Ai,
        title_key: "settings.ai.api-key",
        desc_key: "settings.ai.api-key.desc",
        keywords: "ai secret token key credential",
        kind: SettingKind::Secret,
        default: SettingDefault::None,
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "files.defaultFolder",
        category: SettingsCategory16::Files,
        title_key: "settings.files.default-folder",
        desc_key: "settings.files.default-folder.desc",
        keywords: "folder path directory workspace",
        kind: SettingKind::Path,
        default: SettingDefault::Str(""),
        tier_policy: SettingTierPolicy::UserOnly,
    },
    SettingSpec {
        key: "render.backend",
        category: SettingsCategory16::Appearance,
        title_key: "settings.appearance.render-backend",
        desc_key: "settings.appearance.render-backend.desc",
        keywords: "render backend gpu d3d11 cpu software fallback",
        kind: SettingKind::Choice {
            options: RENDER_BACKEND_OPTIONS,
        },
        default: SettingDefault::Str("auto"),
        tier_policy: SettingTierPolicy::UserOnly,
    },
];
