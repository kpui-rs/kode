// @author kongweiguang
#![deny(unsafe_code)]

//! Clickable statusbar LSP status pill state and concise UI label formatting.

/// Semantic status category rendered in the workbench statusbar LSP pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LspPillKind {
    /// Workspace is untrusted or binary lacks explicit user consent.
    Untrusted,
    /// Server is configured/discovered but not currently running.
    Idle,
    /// Server is running and actively indexing workspace symbols.
    Indexing,
    /// Server is running cleanly with zero errors and warnings.
    Ready,
    /// Server is running and active document/project has diagnostics.
    Issues,
    /// Server failed to launch, crashed, or reported a fatal error.
    Fault,
}

/// Snapshot inputs used to compute the statusbar LSP pill model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LspPillInput<'a> {
    /// Whether workspace trust and binary consent permit running an external server.
    pub trusted: bool,
    /// Whether an external server process is currently running.
    pub running: bool,
    /// Whether the server is currently indexing workspace crates or symbols.
    pub indexing: bool,
    /// Optional fatal error message when the server failed to start or crashed.
    pub fault: Option<&'a str>,
    /// Optional active server display name (for example `"rust-analyzer"`).
    pub server_name: Option<&'a str>,
    /// Current error diagnostic count.
    pub errors: usize,
    /// Current warning diagnostic count.
    pub warnings: usize,
}

/// Compact clickable statusbar pill model for live LSP status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspStatusPill {
    /// Semantic visual category driving pill foreground/hover styling.
    pub kind: LspPillKind,
    /// Concise statusbar label shown inline.
    pub label: String,
    /// Tooltip text shown on pointer hover or accessibility readback.
    pub tooltip: String,
    /// Error count associated with this snapshot.
    pub error_count: usize,
    /// Warning count associated with this snapshot.
    pub warning_count: usize,
}

impl LspStatusPill {
    /// Builds the statusbar pill deterministically from runtime LSP state.
    #[must_use]
    pub fn from_input(input: LspPillInput<'_>) -> Self {
        let server = input.server_name.unwrap_or("LSP");
        if !input.trusted {
            return Self {
                kind: LspPillKind::Untrusted,
                label: "未信任".to_owned(),
                tooltip: format!("{server}: 需要信任工作区并确认可执行文件路径"),
                error_count: 0,
                warning_count: 0,
            };
        }
        if let Some(reason) = input.fault {
            return Self {
                kind: LspPillKind::Fault,
                label: "故障".to_owned(),
                tooltip: format!("{server}: {reason}"),
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        if !input.running {
            return Self {
                kind: LspPillKind::Idle,
                label: "未启动".to_owned(),
                tooltip: format!("{server}: 点击启动语言服务"),
                error_count: 0,
                warning_count: 0,
            };
        }
        if input.indexing {
            return Self {
                kind: LspPillKind::Indexing,
                label: "索引中".to_owned(),
                tooltip: format!("{server}: 正在索引工作区"),
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        if input.errors > 0 || input.warnings > 0 {
            let label = format!("错误 {} · 警告 {}", input.errors, input.warnings);
            return Self {
                kind: LspPillKind::Issues,
                label: label.clone(),
                tooltip: format!("{server}: {label}"),
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        Self {
            kind: LspPillKind::Ready,
            label: "就绪".to_owned(),
            tooltip: format!("{server}: 已就绪"),
            error_count: 0,
            warning_count: 0,
        }
    }
}
