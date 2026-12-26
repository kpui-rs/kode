// @author kongweiguang

//! Domain identities, global settings validation, and cross-module anti-corruption layer for the Kode workbench.
//!
//! Design constraint: the workbench holds only persistent domain identities (`WorkspaceId`, `PanelId`) and validated settings snapshots (`WorkbenchSettings`);
//! shared theme token decoding belongs in `kpui_kit`, and dock-tree runtime transitions decouple via `PanelId` and public `kpui` contracts.

use core::fmt;

pub mod commands;
pub mod contributions;
pub mod file_index;
pub mod i18n;
pub mod keymap;
pub mod recent_workspaces;
pub mod search;
pub mod search_groups;
pub mod services;
pub mod session;
pub mod workbench;
pub mod workspace;

pub use commands::{
    ActionCategory, ActionRegistry, ActionSpec, WhenContext, WhenExpr, WhenParseError,
    builtin_actions, when_may_overlap,
};
pub use keymap::{
    BONUS_BASENAME_EXACT, BONUS_OPEN_TAB, BONUS_RECENCY_MAX, BONUS_WORD_BOUNDARY, BindingSource,
    CHORD_TIMEOUT_MS, FuzzyCandidate, FuzzyScoreInput, ImportReport, ImportWarning, KeyBinding,
    KeyModifiers, KeyStroke, KeymapConflict, KeymapEngine, KeymapPresetId, PENALTY_PER_DEPTH,
    ResolveOutcome, UserBindingDelta, UserKeymapConfig, bindings_to_deltas, eclipse_preset,
    format_chord, fuzzy_match_score, import_jetbrains_json, import_jetbrains_xml,
    import_vscode_keybindings_json, intellij_idea_preset, parse_chord, preset_bindings,
    rank_fuzzy_candidates, vscode_preset,
};

pub use contributions::{
    DockSlot, LanguageContribution, PanelContribution, StatusbarAlignment, StatusbarContribution,
    WorkbenchContributions,
};
pub use file_index::{FileIndexMatch, MAX_INDEX_FILES, WorkspaceFileIndex};
pub use recent_workspaces::{
    MAX_RECENT_WORKSPACES, RECENT_WORKSPACES_VERSION, RecentWorkspaceEntry, RecentWorkspaces,
    RecentWorkspacesError,
};
pub use search_groups::{
    GlobFilter, SearchFileGroup, SearchGroupSummary, filter_hits_by_glob, group_search_hits,
    summarize_search_groups,
};
pub use session::{
    DockLayoutSnapshot, HotExitDraft, MAX_HOT_EXIT_DRAFTS, MAX_OPEN_WORKSPACES, MAX_RECENT_PATHS,
    MAX_SNAPSHOT_TABS, MultiWorkspaceRegistry, SESSION_SCHEMA_VERSION, SessionCodecError,
    SessionTabSnapshot, SplitLayoutSnapshot, WorkspaceSessionSnapshot, decode_snapshot,
    encode_snapshot, load_hot_exit_drafts, load_snapshot, normalize_workspace_path,
    remove_hot_exit_draft, save_snapshot_atomic, write_hot_exit_draft_atomic,
};
pub use workbench::{WorkbenchConfigStore, WorkbenchRuntime};

pub use search::{
    CancelToken, GlobalSearchEngine, SearchBatch, SearchGeneration, SearchHit, SearchQuery,
    SearchSource, SearchSubscription,
};
pub use services::{
    AnalysisStamp, AuditAction, AuditOutcome, CancellationToken, CloseBlocker,
    CloseBlockerCategory, CloseNegotiationReport, CommandCallback, CommandContext,
    CommandDefinition, CommandExecutionError, CommandId, CommandMetadata, CommandOwnerLease,
    CommandRegistry, CommandRegistryError, ContextKey, ContextKeyService, ContextPredicate,
    ContextValue, ContextValueType, Contribution, ContributionError, ContributionKind,
    ContributionRegistry, ContributionSnapshot, ContributionTrust, DecorationBatch,
    DecorationError, DecorationProvider, DecorationSpan, Diagnostic, DiagnosticError,
    DiagnosticPublisher, DiagnosticSet, DiagnosticStamp, DocumentEntry, DocumentId,
    DocumentRegistry, DocumentRegistryError, DocumentSnapshot, EditError, EditOutcome,
    EditRequestLedger, EditTransaction, ExtensionAuditEvent, ExtensionGrantIdentity,
    ExtensionGrantSet, ExtensionId, ExtensionQuotas, ExtensionSession, ExtensionSessionError,
    ExtensionSessionState, GrantBoundary, GrantCapability, GrantError, GrantState,
    InputDisposition, InputEvent, InputInterceptor, LanguageError, LanguageProvider,
    LanguageResult, OpenDocument, OwnerId, ProcessError, ProcessHandle, ProcessPolicy, ProcessSpec,
    ProcessSupervisor, RequestId, ResourceId, ResourceKey, RestartBudget, SPEC_ACTION_RECORD_BYTES,
    SPEC_FLAG_FULL_SNAPSHOT, SPEC_FLAG_RESERVED_V2_DELTA, SPEC_HEADER_BYTES, SPEC_MAX_ACTIONS,
    SPEC_MAX_DEPTH, SPEC_MAX_FRAME_BYTES, SPEC_MAX_NODES, SPEC_MAX_STRING_BYTES,
    SPEC_NODE_RECORD_BYTES, SaveAbortReason, SaveStatus, SaveStatusRecord, SpecActionRecordV1,
    SpecChunkError, SpecChunkHeader, SpecNodeRecordV1, SpecValidationPolicy, TaskDescriptor,
    TaskError, TaskProvider, TextEdit, Utf8Slice, Utf8SliceError, ValidatedSpecChunk, ViewEntry,
    ViewId, WorkspaceTrust, WorkspaceUri, WorkspaceUriError, generate_recovery_entropy, trash_path,
    validate_spec_chunk,
};
pub use workspace::{
    FsChangeDebouncer, FsChangeEvent, GitFileStatus, GitignoreMatcher, QuickOpenIndex,
    QuickOpenMatch, WorkspaceEntry, WorkspaceFs, WorkspaceTree,
};

/// Persistent workspace session identity (distinct from transient runtime `ScopeId`; safe for restart restoration and recent lists).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceId(u64);

impl WorkspaceId {
    /// Constructs a `WorkspaceId` from a 64-bit persistent domain number (`0` is reserved as the undefined sentinel).
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns `true` if this is a non-zero defined workspace ID (distinct from runtime liveness checks).
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// Persistent logical identity for a workbench panel (used for layout serialization and lossless cross-split transfers without persisting transient `ScopeId`).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PanelId(u64);

impl PanelId {
    /// Constructs a `PanelId` from a 64-bit persistent panel number (`0` is reserved as the unassigned sentinel).
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns `true` if this is a non-zero defined panel identifier.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// Validation error enum for workbench settings (`#[non_exhaustive]` keeps future validation rules forward-compatible).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsError {
    /// Logical pixel font size is `NaN`, infinite, or non-positive (`<= 0.0`), which would corrupt line height and dirty-rect bounds.
    InvalidFontSize {
        /// Rejected raw font size value.
        value: f32,
    },
    /// Tab width in spaces is `0`, which would cause divide-by-zero degeneration in column alignment modulo and indentation logic.
    ZeroTabSpaces,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidFontSize { value } => {
                write!(
                    f,
                    "invalid workbench font_size_px ({value}): expected a finite value > 0.0"
                )
            }
            Self::ZeroTabSpaces => {
                f.write_str("invalid workbench tab_spaces (0): expected at least 1 space per tab")
            }
        }
    }
}

impl core::error::Error for SettingsError {}

/// Global workbench settings snapshot (Seam Builder pattern: private fields + by-value `with_*` builders + explicit `validate` boundary guard).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkbenchSettings {
    font_size_px: f32,
    tab_spaces: u8,
    soft_tabs: bool,
}

impl Default for WorkbenchSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkbenchSettings {
    /// Creates settings with safe defaults (`14.0px` font size and `4`-space soft tabs).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            font_size_px: 14.0,
            tab_spaces: 4,
            soft_tabs: true,
        }
    }

    /// Updates the base font size for editor and terminal by value (logical `px`; call `validate` before applying to reject invalid floats).
    #[must_use]
    pub const fn with_font_size_px(mut self, size: f32) -> Self {
        self.font_size_px = size;
        self
    }

    /// Updates the number of spaces per tab stop by value (call `validate` before applying to reject `0`).
    #[must_use]
    pub const fn with_tab_spaces(mut self, spaces: u8) -> Self {
        self.tab_spaces = spaces;
        self
    }

    /// Configures by value whether pressing `Tab` inserts spaces instead of a hard `\t` character.
    #[must_use]
    pub const fn with_soft_tabs(mut self, soft_tabs: bool) -> Self {
        self.soft_tabs = soft_tabs;
        self
    }

    /// Returns the current font size in logical pixels.
    #[must_use]
    pub const fn font_size_px(&self) -> f32 {
        self.font_size_px
    }

    /// Returns the space width equivalent to one tab stop.
    #[must_use]
    pub const fn tab_spaces(&self) -> u8 {
        self.tab_spaces
    }

    /// Returns `true` if soft tabs (space indentation) are enabled.
    #[must_use]
    pub const fn is_soft_tabs(&self) -> bool {
        self.soft_tabs
    }

    /// Validates invariants before settings enter layout or editor state machines, rejecting `NaN`, infinite, `<= 0.0` font sizes, and `0` tab width.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.font_size_px.is_finite() || self.font_size_px <= 0.0 {
            return Err(SettingsError::InvalidFontSize {
                value: self.font_size_px,
            });
        }
        if self.tab_spaces == 0 {
            return Err(SettingsError::ZeroTabSpaces);
        }
        Ok(())
    }
}

/// Strips a single leading UTF-8 BOM (`U+FEFF`) from decoded text configuration inputs.
///
/// Only the initial byte-order mark is stripped so interior code points and non-BOM
/// inputs remain unchanged.
#[must_use]
pub fn decode_text_input(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

#[cfg(test)]
mod bom_audit_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_workbench_settings_pass_validation() {
        let settings = WorkbenchSettings::default();
        assert_eq!(settings.validate(), Ok(()));
        assert!((settings.font_size_px() - 14.0).abs() < f32::EPSILON);
        assert_eq!(settings.tab_spaces(), 4);
        assert!(settings.is_soft_tabs());
    }

    #[test]
    fn settings_reject_nan_infinite_and_non_positive_font_sizes() {
        let nan_err = WorkbenchSettings::new()
            .with_font_size_px(f32::NAN)
            .validate();
        assert!(matches!(
            nan_err,
            Err(SettingsError::InvalidFontSize { value }) if value.is_nan()
        ));

        for invalid in [0.0_f32, -8.0, f32::INFINITY, f32::NEG_INFINITY] {
            let res = WorkbenchSettings::new()
                .with_font_size_px(invalid)
                .validate();
            assert_eq!(res, Err(SettingsError::InvalidFontSize { value: invalid }));
        }
    }

    #[test]
    fn settings_reject_zero_tab_spaces() {
        let err = WorkbenchSettings::new()
            .with_tab_spaces(0)
            .with_soft_tabs(false)
            .validate();
        assert_eq!(err, Err(SettingsError::ZeroTabSpaces));
        if let Err(reason) = err {
            assert!(reason.to_string().contains("tab_spaces"));
        }
    }

    #[test]
    fn workspace_and_panel_identities_distinguish_zero_sentinel() {
        assert!(!WorkspaceId::default().is_defined());
        assert!(!PanelId::new(0).is_defined());

        let ws = WorkspaceId::new(42);
        let panel = PanelId::new(7);
        assert!(ws.is_defined());
        assert!(panel.is_defined());
        assert_eq!(ws.raw(), 42);
        assert_eq!(panel.raw(), 7);
    }
}
