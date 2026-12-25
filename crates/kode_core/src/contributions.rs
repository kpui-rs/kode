// @author kongweiguang
#![deny(unsafe_code)]

//! Unified Contribution Points for Panels, Statusbar items, and Languages
//! built directly on top of `ContributionRegistry<T>` so built-ins and plugins
//! share one versioned, validated, trust-gated registry.

use std::sync::Arc;

use crate::services::{
    Contribution, ContributionError, ContributionKind, ContributionRegistry, ContributionSnapshot,
    ContributionTrust, OwnerId,
};

/// Default stripe/dock slot where a contributed panel appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DockSlot {
    LeftTop,
    LeftBottom,
    RightTop,
    RightBottom,
    Bottom,
}

/// Declarative registration record for one built-in or plugin workbench panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelContribution {
    pub id: String,
    pub title_key: String,
    pub icon_id: String,
    pub default_slot: DockSlot,
    pub order: i32,
    pub closable: bool,
}

/// Horizontal alignment zone for a statusbar pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StatusbarAlignment {
    Left,
    Right,
}

/// Declarative registration record for one built-in or plugin statusbar item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusbarContribution {
    pub id: String,
    pub text_key: String,
    pub tooltip_key: String,
    pub alignment: StatusbarAlignment,
    pub priority: i32,
    pub command_id: Option<String>,
    pub hideable: bool,
}

/// Declarative metadata coupling file recognition, syntax queries, and LSP server config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageContribution {
    pub id: String,
    pub display_name: String,
    pub extensions: Vec<String>,
    pub file_names: Vec<String>,
    pub line_comments: Vec<String>,
    pub block_comment: Option<(String, String)>,
    pub tab_size: u8,
    pub lsp_server: Option<String>,
    pub lsp_args: Vec<String>,
    pub lsp_auto_start: bool,
    pub lsp_config_section: Option<String>,
    pub syntax_query_path: Option<String>,
}

/// Shared versioned hub exposing built-in and extension contributions uniformly.
#[derive(Debug, Default)]
pub struct WorkbenchContributions {
    panels: ContributionRegistry<PanelContribution>,
    statusbar: ContributionRegistry<StatusbarContribution>,
    languages: ContributionRegistry<LanguageContribution>,
}

impl WorkbenchContributions {
    /// Creates a registry pre-populated with Kode's canonical built-in panels,
    /// statusbar items, and core languages.
    #[must_use]
    pub fn with_builtins() -> Self {
        let hub = Self::default();
        let owner = OwnerId::new(1);
        let _ = hub.publish_panels(0, builtin_panel_contributions(owner));
        let _ = hub.publish_statusbar(0, builtin_statusbar_contributions(owner));
        let _ = hub.publish_languages(0, builtin_language_contributions(owner));
        hub
    }

    /// Returns the immutable panel contribution snapshot.
    #[must_use]
    pub fn panel_snapshot(&self) -> Arc<ContributionSnapshot<PanelContribution>> {
        self.panels.snapshot()
    }

    /// Returns the immutable statusbar contribution snapshot.
    #[must_use]
    pub fn statusbar_snapshot(&self) -> Arc<ContributionSnapshot<StatusbarContribution>> {
        self.statusbar.snapshot()
    }

    /// Returns the immutable language contribution snapshot.
    #[must_use]
    pub fn language_snapshot(&self) -> Arc<ContributionSnapshot<LanguageContribution>> {
        self.languages.snapshot()
    }

    /// Atomically publishes a validated panel contribution generation.
    pub fn publish_panels(
        &self,
        expected_generation: u64,
        candidate: Vec<Contribution<PanelContribution>>,
    ) -> Result<u64, ContributionError> {
        self.panels
            .publish_candidate(expected_generation, candidate, |items| {
                for item in items {
                    if item.payload().id.trim().is_empty()
                        || item.payload().title_key.trim().is_empty()
                    {
                        return Err(format!("panel `{}` has empty id or title_key", item.key()));
                    }
                }
                Ok(())
            })
    }

    /// Atomically publishes a validated statusbar contribution generation.
    pub fn publish_statusbar(
        &self,
        expected_generation: u64,
        candidate: Vec<Contribution<StatusbarContribution>>,
    ) -> Result<u64, ContributionError> {
        self.statusbar
            .publish_candidate(expected_generation, candidate, |items| {
                for item in items {
                    if item.payload().id.trim().is_empty()
                        || item.payload().text_key.trim().is_empty()
                    {
                        return Err(format!(
                            "statusbar item `{}` has empty id or text_key",
                            item.key()
                        ));
                    }
                }
                Ok(())
            })
    }

    /// Atomically publishes a validated language generation, rejecting executable
    /// untrusted LSP descriptors when no trust gate allows them.
    pub fn publish_languages(
        &self,
        expected_generation: u64,
        candidate: Vec<Contribution<LanguageContribution>>,
    ) -> Result<u64, ContributionError> {
        self.languages
            .publish_candidate(expected_generation, candidate, |items| {
                for item in items {
                    let lang = item.payload();
                    if lang.id.trim().is_empty() || !(1..=16).contains(&lang.tab_size) {
                        return Err(format!("language `{}` has invalid id or tab_size", item.key()));
                    }
                    if item.is_executable() && !item.workspace_is_trusted() {
                        return Err(format!(
                            "language `{}` executable LSP server requires workspace trust",
                            item.key()
                        ));
                    }
                }
                Ok(())
            })
    }

    /// Returns panels targeting `slot` sorted deterministically by `(order, id)`.
    #[must_use]
    pub fn sorted_panels(&self, slot: DockSlot) -> Vec<PanelContribution> {
        let mut out: Vec<PanelContribution> = self
            .panels
            .snapshot()
            .contributions()
            .iter()
            .filter(|c| c.payload().default_slot == slot)
            .map(|c| c.payload().clone())
            .collect();
        out.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Returns statusbar items for `alignment` sorted by `(priority, id)`.
    #[must_use]
    pub fn sorted_statusbar_items(
        &self,
        alignment: StatusbarAlignment,
    ) -> Vec<StatusbarContribution> {
        let mut out: Vec<StatusbarContribution> = self
            .statusbar
            .snapshot()
            .contributions()
            .iter()
            .filter(|c| c.payload().alignment == alignment)
            .map(|c| c.payload().clone())
            .collect();
        out.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Resolves a file path by exact filename first, then case-insensitive extension.
    #[must_use]
    pub fn language_for_path(&self, path: &str) -> Option<LanguageContribution> {
        let base = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path);
        let lower_base = base.to_ascii_lowercase();
        let ext = base
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase());
        let snap = self.languages.snapshot();
        for c in snap.contributions() {
            if c.payload()
                .file_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&lower_base))
            {
                return Some(c.payload().clone());
            }
        }
        let ext = ext?;
        snap.contributions()
            .iter()
            .find(|c| {
                c.payload()
                    .extensions
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(&ext))
            })
            .map(|c| c.payload().clone())
    }
}

fn builtin_panel_contributions(owner: OwnerId) -> Vec<Contribution<PanelContribution>> {
    [
        ("project", "panel.project", "folder", DockSlot::LeftTop, 10, false),
        ("commit", "panel.commit", "git-commit", DockSlot::LeftTop, 20, true),
        ("search", "panel.search", "search", DockSlot::LeftTop, 30, true),
        ("git", "panel.git", "git-branch", DockSlot::LeftBottom, 10, true),
        ("terminal", "panel.terminal", "terminal", DockSlot::LeftBottom, 20, true),
        ("problems", "panel.problems", "warning", DockSlot::LeftBottom, 30, true),
        ("outline", "panel.outline", "symbol", DockSlot::RightTop, 10, true),
        ("notifications", "panel.notifications", "bell", DockSlot::RightTop, 20, true),
    ]
    .into_iter()
    .map(|(id, title_key, icon_id, default_slot, order, closable)| {
        Contribution::new(
            format!("panel.{id}"),
            owner,
            ContributionKind::DockPreset,
            false,
            ContributionTrust::Trusted,
            PanelContribution {
                id: id.to_owned(),
                title_key: title_key.to_owned(),
                icon_id: icon_id.to_owned(),
                default_slot,
                order,
                closable,
            },
        )
    })
    .collect()
}

fn builtin_statusbar_contributions(owner: OwnerId) -> Vec<Contribution<StatusbarContribution>> {
    [
        ("diagnostics", "statusbar.diagnostics", "statusbar.diagnostics.tip", StatusbarAlignment::Left, 10, Some("workbench.panel.problems"), false),
        ("breadcrumbs", "statusbar.breadcrumbs", "statusbar.breadcrumbs.tip", StatusbarAlignment::Left, 20, None, true),
        ("font-size", "statusbar.font-size", "statusbar.font-size.tip", StatusbarAlignment::Right, 10, Some("editor.fontSize.cycle"), true),
        ("language", "statusbar.language", "statusbar.language.tip", StatusbarAlignment::Right, 20, Some("editor.language.pick"), true),
        ("encoding", "statusbar.encoding", "statusbar.encoding.tip", StatusbarAlignment::Right, 30, Some("editor.encoding.pick"), true),
        ("eol", "statusbar.eol", "statusbar.eol.tip", StatusbarAlignment::Right, 40, Some("editor.eol.pick"), true),
        ("indent", "statusbar.indent", "statusbar.indent.tip", StatusbarAlignment::Right, 50, Some("editor.indent.pick"), true),
        ("cursor", "statusbar.cursor", "statusbar.cursor.tip", StatusbarAlignment::Right, 60, Some("editor.gotoLine"), false),
    ]
    .into_iter()
    .map(|(id, text_key, tooltip_key, alignment, priority, cmd, hideable)| {
        Contribution::new(
            format!("statusbar.{id}"),
            owner,
            ContributionKind::DockPreset,
            false,
            ContributionTrust::Trusted,
            StatusbarContribution {
                id: id.to_owned(),
                text_key: text_key.to_owned(),
                tooltip_key: tooltip_key.to_owned(),
                alignment,
                priority,
                command_id: cmd.map(str::to_owned),
                hideable,
            },
        )
    })
    .collect()
}

fn builtin_language_contributions(owner: OwnerId) -> Vec<Contribution<LanguageContribution>> {
    [
        ("rust", "Rust", &["rs"][..], &[][..], "//", Some(("/*", "*/")), 4, Some("rust-analyzer"), Some("rust-analyzer")),
        ("toml", "TOML", &["toml"][..], &["Cargo.lock"][..], "#", None, 2, Some("taplo"), Some("taplo")),
        ("markdown", "Markdown", &["md", "markdown"][..], &[][..], "", Some(("<!--", "-->")), 2, None, None),
        ("json", "JSON", &["json", "jsonc"][..], &[][..], "//", Some(("/*", "*/")), 2, None, None),
        ("yaml", "YAML", &["yaml", "yml"][..], &[][..], "#", None, 2, None, None),
        ("hlsl", "HLSL", &["hlsl", "hlsli", "fx"][..], &[][..], "//", Some(("/*", "*/")), 4, None, None),
        ("wgsl", "WGSL", &["wgsl"][..], &[][..], "//", Some(("/*", "*/")), 4, None, None),
        ("typescript", "TypeScript", &["ts", "tsx"][..], &[][..], "//", Some(("/*", "*/")), 2, Some("typescript-language-server"), Some("tsserver")),
        ("python", "Python", &["py", "pyi"][..], &[][..], "#", None, 4, Some("basedpyright"), Some("basedpyright")),
    ]
    .into_iter()
    .map(|(id, name, exts, files, line_c, block_c, tab, lsp, section)| {
        Contribution::new(
            format!("lang.{id}"),
            owner,
            ContributionKind::LanguageDefinition,
            false,
            ContributionTrust::Trusted,
            LanguageContribution {
                id: id.to_owned(),
                display_name: name.to_owned(),
                extensions: exts.iter().map(|s| (*s).to_owned()).collect(),
                file_names: files.iter().map(|s| (*s).to_owned()).collect(),
                line_comments: if line_c.is_empty() {
                    Vec::new()
                } else {
                    vec![line_c.to_owned()]
                },
                block_comment: block_c.map(|(a, b)| (a.to_owned(), b.to_owned())),
                tab_size: tab,
                lsp_server: lsp.map(str::to_owned),
                lsp_args: Vec::new(),
                lsp_auto_start: lsp.is_some(),
                lsp_config_section: section.map(str::to_owned),
                syntax_query_path: None,
            },
        )
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_contributions_register_and_resolve_paths_deterministically() {
        let hub = WorkbenchContributions::with_builtins();
        let left_top = hub.sorted_panels(DockSlot::LeftTop);
        assert_eq!(left_top.len(), 3);
        assert_eq!(left_top[0].id, "project");
        assert_eq!(left_top[2].id, "search");

        let right_sb = hub.sorted_statusbar_items(StatusbarAlignment::Right);
        assert!(right_sb.iter().any(|i| i.id == "eol" && i.hideable));
        assert!(right_sb.iter().any(|i| i.id == "cursor" && !i.hideable));

        assert_eq!(
            hub.language_for_path("src/main.rs").map(|l| l.id),
            Some("rust".to_owned())
        );
        assert_eq!(
            hub.language_for_path("shaders/quad.HLSL").map(|l| l.id),
            Some("hlsl".to_owned())
        );
        assert_eq!(
            hub.language_for_path("a/b/Cargo.lock").map(|l| l.id),
            Some("toml".to_owned())
        );
        assert!(hub.language_for_path("Makefile").is_none());
    }

    #[test]
    fn untrusted_executable_language_contribution_is_rejected_atomically() {
        let hub = WorkbenchContributions::with_builtins();
        let before = hub.language_snapshot().generation();
        let bad = Contribution::new(
            "lang.custom",
            OwnerId::new(2),
            ContributionKind::LanguageDefinition,
            true,
            ContributionTrust::Untrusted,
            LanguageContribution {
                id: "custom".to_owned(),
                display_name: "Custom".to_owned(),
                extensions: vec!["cst".to_owned()],
                file_names: Vec::new(),
                line_comments: Vec::new(),
                block_comment: None,
                tab_size: 4,
                lsp_server: Some("./project-lsp".to_owned()),
                lsp_args: Vec::new(),
                lsp_auto_start: true,
                lsp_config_section: None,
                syntax_query_path: None,
            },
        );
        assert!(matches!(
            hub.publish_languages(before, vec![bad]),
            Err(ContributionError::InvalidCandidate(_))
        ));
        assert_eq!(hub.language_snapshot().generation(), before);
    }
}
