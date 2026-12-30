// @author kongweiguang
#![deny(unsafe_code)]

//! Domain identities, capabilities, contributions, and lifecycle records for plugins.

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

use crate::contributions::{DockSlot, StatusbarAlignment};
use crate::services::GrantCapability;

/// Current supported manifest schema version.
pub const PLUGIN_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted manifest file size in bytes (512 KiB).
pub const MAX_PLUGIN_MANIFEST_BYTES: usize = 512 * 1024;

/// Validated, safe plugin identifier restricted to `[a-z0-9._-]`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(String);

impl PluginId {
    /// Parses and validates a plugin identifier, rejecting path traversal and control characters.
    pub fn parse(raw: &str) -> Result<Self, PluginManifestError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err(PluginManifestError::InvalidId(raw.to_owned()));
        }
        if trimmed.contains("..") || trimmed.starts_with('.') || trimmed.ends_with('.') {
            return Err(PluginManifestError::InvalidId(raw.to_owned()));
        }
        if !trimmed
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(PluginManifestError::InvalidId(raw.to_owned()));
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// Returns the validated identifier string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Origin from which a plugin descriptor was registered or discovered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSource {
    /// Core module bundled with the workbench binary.
    Builtin,
    /// User-scoped directory under `<user_data_dir>/plugins/<dir>`.
    UserDir(PathBuf),
    /// Workspace-scoped directory under `<workspace>/.kode/plugins/<dir>`.
    WorkspaceDir(PathBuf),
}

impl PluginSource {
    /// Returns whether this plugin ships with the workbench itself.
    #[must_use]
    pub const fn is_builtin(&self) -> bool {
        matches!(self, Self::Builtin)
    }

    /// Returns whether this plugin was loaded from a user plugin folder.
    #[must_use]
    pub const fn is_user(&self) -> bool {
        matches!(self, Self::UserDir(_))
    }

    /// Returns whether this plugin was loaded from a workspace plugin folder.
    #[must_use]
    pub const fn is_workspace(&self) -> bool {
        matches!(self, Self::WorkspaceDir(_))
    }

    /// Returns the precedence rank (`Builtin < UserDir < WorkspaceDir`).
    #[must_use]
    pub const fn precedence(&self) -> u8 {
        match self {
            Self::Builtin => 0,
            Self::UserDir(_) => 1,
            Self::WorkspaceDir(_) => 2,
        }
    }
}

/// Current activation state of a discovered plugin descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginLifecycleStatus { Builtin, Enabled, Disabled, AwaitingConsent, Error(String) }

impl PluginLifecycleStatus {
    /// Returns whether the plugin's contributions are eligible for live activation.
    #[must_use]
    pub const fn is_active(&self) -> bool { matches!(self, Self::Builtin | Self::Enabled) }
}

/// Lifecycle transition emitted by `PluginRegistry` for diagnostics and audit trails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginLifecycleEvent { Loaded, Enabled, Disabled, Reloaded, Error }

/// Least-privilege capability family declared in a plugin manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginCapability {
    UiContribution, CommandsRegister, ThemesRegister, SettingsSection, LanguageProvider,
    FormatterRegister, LspRegister, ReadWorkspace, WriteWorkspace, ProcessExec, NetworkFetch,
}

/// Timestamped lifecycle record retained in the registry's bounded ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLifecycleRecord {
    pub plugin_id: String,
    pub event: PluginLifecycleEvent,
    pub detail: String,
}

impl PluginCapability {
    /// Canonical list of every supported plugin capability.
    pub const ALL: [Self; 11] = [
        Self::UiContribution,
        Self::CommandsRegister,
        Self::ThemesRegister,
        Self::SettingsSection,
        Self::LanguageProvider,
        Self::FormatterRegister,
        Self::LspRegister,
        Self::ReadWorkspace,
        Self::WriteWorkspace,
        Self::ProcessExec,
        Self::NetworkFetch,
    ];

    /// Parses canonical capability identifiers (rejecting unknown strings by default).
    #[must_use]
    pub fn from_manifest_str(raw: &str) -> Option<Self> {
        match raw.trim() {
            "ui.contribution" | "ui.panel" | "ui.statusbar" | "ui.context_menu" => {
                Some(Self::UiContribution)
            }
            "commands.register" => Some(Self::CommandsRegister),
            "themes.register" | "ui.theme" => Some(Self::ThemesRegister),
            "settings.section" => Some(Self::SettingsSection),
            "language.provider" | "languages.register" => Some(Self::LanguageProvider),
            "formatter.register" | "formatters.register" => Some(Self::FormatterRegister),
            "lsp.register" => Some(Self::LspRegister),
            "workspace.fs.read" | "read.workspace" => Some(Self::ReadWorkspace),
            "workspace.fs.write" | "write.workspace" => Some(Self::WriteWorkspace),
            "process.spawn" | "process.exec" | "shell.exec" => Some(Self::ProcessExec),
            "network.http" | "network.fetch" | "net.http" => Some(Self::NetworkFetch),
            _ => None,
        }
    }

    /// Returns the canonical wire string used in manifests and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UiContribution => "ui.contribution",
            Self::CommandsRegister => "commands.register",
            Self::ThemesRegister => "themes.register",
            Self::SettingsSection => "settings.section",
            Self::LanguageProvider => "language.provider",
            Self::FormatterRegister => "formatter.register",
            Self::LspRegister => "lsp.register",
            Self::ReadWorkspace => "workspace.fs.read",
            Self::WriteWorkspace => "workspace.fs.write",
            Self::ProcessExec => "process.exec",
            Self::NetworkFetch => "network.fetch",
        }
    }

    /// Returns `true` for purely declarative UI/metadata capabilities safe to auto-activate.
    #[must_use]
    pub const fn is_declarative_safe(self) -> bool {
        matches!(
            self,
            Self::UiContribution
                | Self::CommandsRegister
                | Self::ThemesRegister
                | Self::SettingsSection
                | Self::LanguageProvider
        )
    }

    /// Maps this capability onto the host's frozen `GrantCapability` check enum when applicable.
    #[must_use]
    pub const fn to_grant_capability(self) -> Option<GrantCapability> {
        match self {
            Self::UiContribution => Some(GrantCapability::UiPanel),
            Self::CommandsRegister => Some(GrantCapability::CommandsRegister),
            Self::ThemesRegister | Self::SettingsSection | Self::FormatterRegister => None,
            Self::LanguageProvider => Some(GrantCapability::LanguageProvider),
            Self::LspRegister => Some(GrantCapability::LspRegister),
            Self::ReadWorkspace => Some(GrantCapability::WorkspaceFsRead),
            Self::WriteWorkspace => Some(GrantCapability::WorkspaceFsWrite),
            Self::ProcessExec => Some(GrantCapability::ProcessSpawn),
            Self::NetworkFetch => Some(GrantCapability::NetworkHttp),
        }
    }
}

/// Deny-by-default capability policy mapping plugin requests onto explicit host grants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginCapabilityPolicy {
    granted: BTreeSet<PluginCapability>,
}

impl PluginCapabilityPolicy {
    /// Creates a strict policy allowing nothing until explicitly granted.
    #[must_use]
    pub fn deny_all() -> Self {
        Self::default()
    }

    /// Creates a policy permitting only safe declarative UI/metadata capabilities.
    #[must_use]
    pub fn declarative_defaults() -> Self {
        let mut policy = Self::default();
        for cap in PluginCapability::ALL {
            if cap.is_declarative_safe() {
                policy.grant(cap);
            }
        }
        policy
    }

    /// Explicitly grants one capability.
    pub fn grant(&mut self, cap: PluginCapability) {
        self.granted.insert(cap);
    }

    /// Returns whether `cap` is authorized by this policy.
    #[must_use]
    pub fn allows(&self, cap: PluginCapability) -> bool {
        self.granted.contains(&cap)
    }

    /// Returns the first requested capability denied by this policy, if any.
    #[must_use]
    pub fn first_denied(&self, requested: &[PluginCapability]) -> Option<PluginCapability> {
        requested.iter().copied().find(|cap| !self.allows(*cap))
    }

    /// Checks whether every requested capability maps cleanly onto an allowed `GrantCapability`.
    pub fn check_all(&self, requested: &[PluginCapability]) -> Result<(), PluginManifestError> {
        if let Some(denied) = self.first_denied(requested) {
            return Err(PluginManifestError::UnauthorizedCapability(
                denied.as_str().to_owned(),
            ));
        }
        Ok(())
    }

    /// Returns the mapped `GrantCapability` set for host RPC enforcement.
    #[must_use]
    pub fn to_grant_capabilities(&self) -> Vec<GrantCapability> {
        self.granted.iter().filter_map(|cap| cap.to_grant_capability()).collect()
    }
}

/// Target surface where a contributed context menu item appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContextMenuTarget { Editor, Explorer, Tab, Terminal }

impl ContextMenuTarget {
    /// Parses a menu target string from a manifest.
    #[must_use]
    pub fn from_manifest_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "editor" => Some(Self::Editor),
            "explorer" => Some(Self::Explorer),
            "tab" => Some(Self::Tab),
            "terminal" => Some(Self::Terminal),
            _ => None,
        }
    }
}

/// Input control type for one plugin-contributed setting field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSettingFieldKind { Bool, String, Int, Choice(Vec<String>) }

/// Single setting field declared inside a plugin's `SettingsSection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSettingField {
    pub key: String,
    pub title: String,
    pub description: String,
    pub kind: PluginSettingFieldKind,
    pub default_value: String,
}

/// Declarative contribution record covering all 8 workbench extension points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginContribution {
    Command {
        id: String,
        title: String,
        category: String,
        icon: Option<String>,
        when_expr: Option<String>,
        keywords: Vec<String>,
    },
    Panel {
        id: String,
        title: String,
        icon_id: String,
        default_slot: DockSlot,
        order: i32,
        closable: bool,
    },
    StatusBarItem {
        id: String,
        text: String,
        tooltip: String,
        alignment: StatusbarAlignment,
        priority: i32,
        command_id: Option<String>,
        hideable: bool,
    },
    ContextMenuItem {
        id: String,
        menu: ContextMenuTarget,
        command_id: String,
        title: String,
        group: String,
        order: i32,
        when_expr: Option<String>,
    },
    Language {
        id: String,
        display_name: String,
        extensions: Vec<String>,
        file_names: Vec<String>,
        line_comments: Vec<String>,
        block_comment: Option<(String, String)>,
        tab_size: u8,
        syntax_query_path: Option<String>,
    },
    LspServer {
        server_name: String,
        display_label: String,
        languages: Vec<String>,
        executables: Vec<String>,
        args: Vec<String>,
        install_hint: String,
        config_section: Option<String>,
    },
    Formatter {
        formatter_id: String,
        display_label: String,
        languages: Vec<String>,
        executable: String,
        args: Vec<String>,
        stdin_mode: String,
    },
    Theme {
        id: String,
        label: String,
        path: String,
    },
    SettingsSection {
        id: String,
        title: String,
        fields: Vec<PluginSettingField>,
    },
}

/// Validated declarative plugin manifest (`schema_version = 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    pub schema_version: u32,
    pub id: PluginId,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub capabilities: Vec<PluginCapability>,
    pub contributions: Vec<PluginContribution>,
}

/// Runtime descriptor pairing a manifest with its source, status, and validation notes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDescriptor {
    pub manifest: PluginManifest,
    pub source: PluginSource,
    pub manifest_path: Option<PathBuf>,
    pub root_dir: Option<PathBuf>,
    pub enabled: bool,
    pub status: PluginLifecycleStatus,
    pub diagnostics: Vec<String>,
}

/// Summary returned after an atomic `PluginRegistry::reload`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginReloadReport {
    pub generation: u64,
    pub total_plugins: usize,
    pub active_plugins: usize,
    pub diagnostics: Vec<String>,
    pub committed: bool,
}

/// Validation and parsing errors produced when loading plugin manifests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginManifestError {
    Io(String),
    SizeLimitExceeded { bytes: usize, limit: usize },
    UnsupportedSchemaVersion(u32),
    ParseError(String),
    MissingField(&'static str),
    InvalidId(String),
    InvalidPath(String),
    DuplicateContribution(String),
    DuplicatePluginId(String),
    UnknownCapability(String),
    UnauthorizedCapability(String),
}

impl fmt::Display for PluginManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "manifest I/O error: {msg}"),
            Self::SizeLimitExceeded { bytes, limit } => {
                write!(f, "manifest size {bytes} exceeds limit {limit}")
            }
            Self::UnsupportedSchemaVersion(ver) => {
                write!(f, "unsupported manifest schema_version {ver}")
            }
            Self::ParseError(msg) => write!(f, "manifest parse error: {msg}"),
            Self::MissingField(field) => write!(f, "missing required field `{field}`"),
            Self::InvalidId(id) => write!(f, "invalid identifier `{id}`"),
            Self::InvalidPath(path) => write!(f, "unsafe relative path `{path}`"),
            Self::DuplicateContribution(id) => write!(f, "duplicate contribution id `{id}`"),
            Self::DuplicatePluginId(id) => write!(f, "duplicate plugin id `{id}`"),
            Self::UnknownCapability(cap) => write!(f, "unknown capability `{cap}`"),
            Self::UnauthorizedCapability(cap) => write!(f, "unauthorized capability `{cap}`"),
        }
    }
}

impl std::error::Error for PluginManifestError {}

/// Ensures a contribution identifier cannot inject separators, whitespace, or control chars.
pub fn validate_safe_contribution_id(raw: &str) -> Result<(), PluginManifestError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 160 {
        return Err(PluginManifestError::InvalidId(raw.to_owned()));
    }
    if trimmed.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err(PluginManifestError::InvalidId(raw.to_owned()));
    }
    Ok(())
}

/// Ensures a manifest-referenced resource path stays strictly relative inside the plugin root.
pub fn validate_safe_relative_path(raw: &str) -> Result<(), PluginManifestError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.chars().any(char::is_control)
    {
        return Err(PluginManifestError::InvalidPath(raw.to_owned()));
    }
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() || segment == ".." {
            return Err(PluginManifestError::InvalidPath(raw.to_owned()));
        }
    }
    Ok(())
}
