// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative workbench services over frozen KH-01 host contracts.

pub mod config;
pub mod dock;
pub mod jsonc;
pub mod keymap;
mod pack;
pub mod palette;
mod pipeline;
pub mod registry;
pub mod runtime;
pub mod session;
pub mod theme;
pub mod trust;

pub use config::{
    ConfigDiagnostic, ConfigSource, ConfigTier, DiagnosticSeverity, ExecutableDescriptor,
    ExecutableKind, ReloadError, ReloadStage, ResolvedSetting, WorkbenchConfigSnapshot,
};
pub use dock::{DockError, DockPane, DockPreset, MAX_DOCK_PANELS, is_known_panel};
pub use jsonc::{
    JsonValue, JsonValueKind, JsoncError, JsoncErrorKind, JsoncParser, MAX_JSONC_BYTES,
    MAX_JSONC_DEPTH,
};
pub use keymap::{KeySequence, KeyStroke, KeymapBinding, KeymapError, TargetOsProfile};
pub use palette::{CommandPalette, CommandPaletteItem, CommandPaletteView};
pub use registry::{
    DockPresetRegistry, ExecutableRegistry, KeymapRegistry, ProcessAuthorizationError,
    TaskRegistry, ThemeRegistry,
};
pub use runtime::{
    MAX_CONFIG_PACKS, MAX_RELOAD_BYTES, MAX_RELOAD_CONTRIBUTIONS, MAX_RELOAD_DIAGNOSTICS,
    ReloadReport, WorkbenchConfigStore, WorkbenchRuntime, is_process_spawning_kind,
};
pub use session::{
    MAX_RECOVERY_ENTRIES, MAX_SESSION_SPLITS, MAX_SESSION_TABS, RecoveryEntry, RecoveryManager,
    RecoveryPrompt, RecoveryReason, SessionError, SessionSnapshot, SessionSplit, SessionStore,
};
pub use theme::{DEFAULT_DESIGN_TOKENS, DesignTokens, Theme, ThemeError, TokenColorRule};
pub use trust::WorkspaceTrustManager;
