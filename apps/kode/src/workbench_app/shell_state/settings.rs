// @author kongweiguang
#![deny(unsafe_code)]

//! Live nine-category Settings state backed by comment-preserving JSONC editing.

#[cfg(test)]
use std::path::Path;

use kode_core::workbench::{is_restricted_setting, update_jsonc_setting};

/// Default comment-preserving settings document mutated through `update_jsonc_setting`.
const DEFAULT_JSONC: &str = "{\n  // Kode user preferences (comments are preserved on save)\n  \"editor.fontSize\": 13,\n  \"editor.tabSize\": 4,\n  \"editor.wordWrap\": false,\n  \"editor.lineNumbers\": true,\n  \"terminal.confirmClose\": \"running\",\n  \"search.respectIgnoreFiles\": true,\n  \"git.autoRefresh\": true,\n  \"lsp.enabled\": true,\n  \"plugins.autoActivate\": false\n}\n";

/// Terminal shell options surfaced in Settings -> Terminal (restricted key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalShellChoice {
    Pwsh,
    Cmd,
    Sh,
}

impl TerminalShellChoice {
    /// Returns the JSON string literal persisted for `terminal.shell`.
    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Pwsh => "pwsh",
            Self::Cmd => "cmd.exe",
            Self::Sh => "/bin/sh",
        }
    }

    /// Returns the concise UI label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Pwsh => "pwsh",
            Self::Cmd => "cmd",
            Self::Sh => "sh",
        }
    }
}

/// Terminal close confirmation policy surfaced in Settings -> Terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConfirmCloseChoice {
    #[default]
    Running,
    Always,
    Never,
}

impl ConfirmCloseChoice {
    /// Returns the persisted JSON literal value.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Always => "always",
            Self::Never => "never",
        }
    }

    /// Returns the concise CJK pill label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Running => "运行时",
            Self::Always => "始终",
            Self::Never => "从不",
        }
    }
}

/// Mutable state for the nine-category `900×600` Settings overlay.
#[derive(Clone, Debug)]
pub(crate) struct SettingsState {
    pub(crate) search_query: String,
    pub(crate) search_focused: bool,
    pub(crate) font_size: u8,
    pub(crate) tab_size: u8,
    pub(crate) word_wrap: bool,
    pub(crate) line_numbers: bool,
    pub(crate) minimap: bool,
    pub(crate) auto_save: bool,
    pub(crate) terminal_shell: TerminalShellChoice,
    pub(crate) confirm_close: ConfirmCloseChoice,
    pub(crate) respect_ignore_rules: bool,
    pub(crate) git_auto_refresh: bool,
    pub(crate) lsp_enabled: bool,
    pub(crate) plugins_auto_activate: bool,
    pub(crate) workspace_trusted: bool,
    pub(crate) lsp_status_label: String,
    pub(crate) jsonc_source: String,
    pub(crate) last_updated_key: Option<String>,
    pub(crate) last_error: Option<String>,
}

impl Default for SettingsState {
    /// Seeds practical defaults synchronized with the workbench's initial untrusted posture.
    fn default() -> Self {
        Self {
            search_query: String::new(),
            search_focused: false,
            font_size: 13,
            tab_size: 4,
            word_wrap: false,
            line_numbers: true,
            minimap: false,
            auto_save: false,
            terminal_shell: if cfg!(windows) {
                TerminalShellChoice::Pwsh
            } else {
                TerminalShellChoice::Sh
            },
            confirm_close: ConfirmCloseChoice::Running,
            respect_ignore_rules: true,
            git_auto_refresh: true,
            lsp_enabled: true,
            plugins_auto_activate: false,
            workspace_trusted: false,
            lsp_status_label: "未启动（内置会话）".to_string(),
            jsonc_source: DEFAULT_JSONC.to_string(),
            last_updated_key: None,
            last_error: None,
        }
    }
}

impl SettingsState {
    /// Returns whether `key` is locked because it is restricted and the workspace is untrusted.
    pub(crate) fn is_locked(&self, key: &str) -> bool {
        !self.workspace_trusted && is_restricted_setting(key)
    }

    /// Updates one JSONC key in-place while preserving comments and enforcing Workspace Trust.
    pub(crate) fn apply_jsonc_update(
        &mut self,
        key: &str,
        json_literal: &str,
    ) -> Result<(), String> {
        if self.is_locked(key) {
            let msg = format!("工作区未受信任，已锁定受限设置：{key}");
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let updated = update_jsonc_setting(&self.jsonc_source, key, json_literal)
            .map_err(|error| format!("JSONC update failed for '{key}': {error:?}"))?;
        self.jsonc_source = updated;
        self.last_updated_key = Some(key.to_string());
        self.last_error = None;
        Ok(())
    }

    /// Atomically persists the comment-preserving JSONC buffer to disk via sibling temp + rename.
    #[cfg(test)]
    pub(crate) fn persist_to_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("settings directory creation failed: {error}"))?;
        }
        let tmp = path.with_extension("jsonc.tmp");
        std::fs::write(&tmp, self.jsonc_source.as_bytes())
            .map_err(|error| format!("settings temp write failed: {error}"))?;
        std::fs::rename(&tmp, path)
            .map_err(|error| format!("settings atomic publish failed: {error}"))
    }
}

/// Static search keywords for each of the nine Settings categories.
pub(crate) const CATEGORY_KEYWORDS: [&str; 9] = [
    "外观 主题 深色 浅色 theme dark light appearance",
    "编辑器 字体 字号 缩进 制表符 换行 行号 缩略图 自动保存 editor font tab wrap minimap autosave",
    "终端 壳 shell pwsh cmd sh 关闭 确认 terminal confirm",
    "快捷键 键位 keymap shortcut ctrl",
    "搜索 忽略 gitignore 规则 search ignore",
    "git 刷新 分支 提交 自动刷新",
    "lsp 语言服务器 诊断 信任 language server diagnostics trust",
    "插件 可信扩展 trusted extensions 配额 quota 自动激活 autoactivate",
    "关于 版本 许可 apache gpl about version",
];

/// Returns whether category `index` matches the current live Settings search query.
pub(crate) fn category_matches_query(index: usize, label: &str, query: &str) -> bool {
    let trimmed = query.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return true;
    }
    if label.to_ascii_lowercase().contains(&trimmed) {
        return true;
    }
    CATEGORY_KEYWORDS
        .get(index)
        .is_some_and(|words| words.to_ascii_lowercase().contains(&trimmed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_update_preserves_comments_and_blocks_restricted_keys_when_untrusted() {
        let mut settings = SettingsState::default();
        assert!(settings.is_locked("terminal.shell"));
        assert!(settings.is_locked("plugins.autoActivate"));
        assert!(!settings.is_locked("editor.fontSize"));

        // Restricted key must fail closed while untrusted.
        assert!(
            settings
                .apply_jsonc_update("terminal.shell", "\"pwsh\"")
                .is_err()
        );

        // Unrestricted key edits in place and preserves comments.
        settings
            .apply_jsonc_update("editor.fontSize", "16")
            .unwrap_or_else(|e| panic!("fontSize update failed: {e}"));
        assert!(settings.jsonc_source.contains("// Kode user preferences"));
        assert!(settings.jsonc_source.contains("\"editor.fontSize\": 16"));

        // Granting workspace trust unlocks restricted keys and persists atomically to disk.
        settings.workspace_trusted = true;
        assert!(!settings.is_locked("terminal.shell"));
        settings
            .apply_jsonc_update("terminal.shell", "\"pwsh\"")
            .unwrap_or_else(|e| panic!("shell update failed after trust: {e}"));
        assert!(
            settings
                .jsonc_source
                .contains("\"terminal.shell\": \"pwsh\"")
        );
        let path = std::env::temp_dir().join(format!(
            "kode-settings-persist-{}.jsonc",
            std::process::id()
        ));
        settings
            .persist_to_file(&path)
            .unwrap_or_else(|e| panic!("settings persist failed: {e}"));
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(saved.contains("// Kode user preferences"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn category_search_filters_live() {
        assert!(category_matches_query(0, "外观", ""));
        assert!(category_matches_query(0, "外观", "dark"));
        assert!(!category_matches_query(0, "外观", "lsp"));
        assert!(category_matches_query(6, "LSP", "信任"));
        assert!(category_matches_query(7, "插件", "trusted"));
    }
}
