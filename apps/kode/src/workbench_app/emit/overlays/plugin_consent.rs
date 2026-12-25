// @author kongweiguang
#![deny(unsafe_code)]

//! Capability consent modal (`460px`), crash-budget circuit breaker, and `SpecChunk v1` rate gate
//! for the optional `PluginHost` backend (`ModuleFlags::plugins`).

use std::collections::BTreeSet;

use kode_core::services::GrantCapability;
use kpui::ext::{CapabilityPolicy, PluginSession, SpecValidationError, ValidatedSpecChunk};
use kpui::prelude::{BoundAction, SlotWriter};
use kpui::types::Revision;

use super::modal_dialog::{ModalDialogState, emit_modal_dialog};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::services::output::{OutputChannel, OutputHub, OutputLevel};

/// Maximum crash restarts permitted before tripping the extension circuit breaker.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by PluginHost supervisor restart policy."))]
pub(crate) const DEFAULT_PLUGIN_CRASH_BUDGET: u32 = 3;
/// Strict per-frame snapshot consumption ceiling preventing 10k FPS plugin starvation.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by PluginHost frame tick limiter."))]
pub(crate) const MAX_PLUGIN_FRAMES_PER_TICK: u32 = 1;

/// Runtime lifecycle badge for one installed plugin inside `Settings -> Plugins`.
#[cfg_attr(not(test), allow(dead_code, reason = "Updated by PluginHost supervisor lifecycle."))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PluginPanelStatus {
    #[default]
    Disabled,
    AwaitingConsent,
    Running,
    CrashedBackoff,
    CircuitBroken,
}

impl PluginPanelStatus {
    /// Returns the Fluent localization key for this plugin lifecycle badge.
    #[must_use]
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Disabled => "common-plugin-status-disabled",
            Self::AwaitingConsent => "common-plugin-status-awaiting",
            Self::Running => "common-plugin-status-running",
            Self::CrashedBackoff => "common-plugin-status-backoff",
            Self::CircuitBroken => "common-plugin-status-circuit-broken",
        }
    }

    /// Returns the localized display label for this plugin lifecycle badge.
    #[must_use]
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(self.label_key())
    }
}

/// Host-owned state mediating `PluginHost` consent, `SpecChunk v1` gating, and crash budget.
#[derive(Clone, Debug)]
pub(crate) struct PluginGuiState {
    pub(crate) plugin_id: String,
    #[allow(dead_code, reason = "Displayed inside Settings -> Plugins row subtitle.")]
    pub(crate) version: String,
    pub(crate) status: PluginPanelStatus,
    pub(crate) requested_capabilities: Vec<GrantCapability>,
    pub(crate) granted_capabilities: BTreeSet<GrantCapability>,
    pub(crate) consent_dialog_open: bool,
    pub(crate) crash_count: u32,
    pub(crate) crash_budget: u32,
    pub(crate) frame_generation: u32,
    pub(crate) committed_revision: u64,
    pub(crate) last_validated_nodes: usize,
    frames_consumed_this_tick: u32,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Driven by PluginHost supervisor and consent actions."))]
impl PluginGuiState {
    /// Creates the default reference plugin descriptor awaiting explicit consent on first enable.
    #[must_use]
    pub(crate) fn reference_default() -> Self {
        Self::new(
            "kode.reference",
            "0.1.0",
            vec![GrantCapability::UiPanel, GrantCapability::WorkspaceFsRead],
        )
    }

    /// Creates a disabled plugin descriptor requiring explicit user capability consent.
    #[must_use]
    pub(crate) fn new(
        plugin_id: impl Into<String>,
        version: impl Into<String>,
        requested_capabilities: Vec<GrantCapability>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            version: version.into(),
            status: PluginPanelStatus::Disabled,
            requested_capabilities,
            granted_capabilities: BTreeSet::new(),
            consent_dialog_open: false,
            crash_count: 0,
            crash_budget: DEFAULT_PLUGIN_CRASH_BUDGET,
            frame_generation: 1,
            committed_revision: 0,
            last_validated_nodes: 0,
            frames_consumed_this_tick: 0,
        }
    }

    /// Resets per-frame snapshot consumption counter at the start of a host render tick.
    pub(crate) fn begin_frame_tick(&mut self) {
        self.frames_consumed_this_tick = 0;
    }

    /// Requests enabling the plugin, opening the consent modal when any permission is unapproved.
    pub(crate) fn request_enable(&mut self, output: &mut OutputHub, now_ms: u64) -> bool {
        let missing = self
            .requested_capabilities
            .iter()
            .any(|cap| !self.granted_capabilities.contains(cap));
        if missing {
            self.status = PluginPanelStatus::AwaitingConsent;
            self.consent_dialog_open = true;
            output.push(
                OutputChannel::PluginHost,
                OutputLevel::Info,
                now_ms,
                &format!("{} awaiting capability consent", self.plugin_id),
            );
            return false;
        }
        self.status = PluginPanelStatus::Running;
        true
    }

    /// Approves requested capabilities and transitions the plugin into `Running`.
    pub(crate) fn approve_consent(&mut self, output: &mut OutputHub, now_ms: u64) {
        self.granted_capabilities
            .extend(self.requested_capabilities.iter().copied());
        self.consent_dialog_open = false;
        self.status = PluginPanelStatus::Running;
        self.crash_count = 0;
        output.push(
            OutputChannel::PluginHost,
            OutputLevel::Info,
            now_ms,
            &format!("{} consent approved ({} caps)", self.plugin_id, self.granted_capabilities.len()),
        );
    }

    /// Denies requested capabilities, keeping the plugin disabled and recording an audit entry.
    pub(crate) fn deny_consent(&mut self, output: &mut OutputHub, now_ms: u64) {
        self.consent_dialog_open = false;
        self.status = PluginPanelStatus::Disabled;
        output.push(
            OutputChannel::PluginHost,
            OutputLevel::Warn,
            now_ms,
            &format!("{} consent denied by user", self.plugin_id),
        );
    }

    /// Enforces capability checks before executing any side-effecting RPC, auditing denials.
    pub(crate) fn check_rpc_capability(
        &self,
        cap: GrantCapability,
        output: &mut OutputHub,
        now_ms: u64,
    ) -> Result<(), String> {
        if self.granted_capabilities.contains(&cap) {
            return Ok(());
        }
        let msg = format!("denied unconsented capability {cap:?} for {}", self.plugin_id);
        output.push(OutputChannel::PluginHost, OutputLevel::Warn, now_ms, &msg);
        Err(msg)
    }

    /// Validates an incoming `SpecChunk v1` frame via `kpui::ext::validate_spec_chunk`.
    ///
    /// Strictly drops malformed frames, enforces the `1 snapshot/frame` ceiling, and writes
    /// every validation failure to `OutputChannel::PluginHost`.
    pub(crate) fn ingest_spec_chunk(
        &mut self,
        bytes: &[u8],
        policy: &CapabilityPolicy,
        output: &mut OutputHub,
        now_ms: u64,
    ) -> Result<Option<ValidatedSpecChunk>, SpecValidationError> {
        if self.frames_consumed_this_tick >= MAX_PLUGIN_FRAMES_PER_TICK {
            return Ok(None);
        }
        let session = PluginSession::new(self.frame_generation, Revision(self.committed_revision));
        match kpui::ext::validate_spec_chunk(bytes, &session, policy) {
            Ok(validated) => {
                self.frames_consumed_this_tick += 1;
                self.committed_revision = validated.header().new_revision.get();
                self.last_validated_nodes = validated.nodes().len();
                Ok(Some(validated))
            }
            Err(err) => {
                output.push(
                    OutputChannel::PluginHost,
                    OutputLevel::Warn,
                    now_ms,
                    &format!("{} rejected SpecChunk v1: {err:?}", self.plugin_id), // I18N-ALLOW: internal plugin protocol diagnostic
                );
                Err(err)
            }
        }
    }

    /// Records one abnormal subprocess exit and trips `CircuitBroken` once budget is exhausted.
    pub(crate) fn record_crash(&mut self, output: &mut OutputHub, now_ms: u64) -> PluginPanelStatus {
        self.crash_count = self.crash_count.saturating_add(1);
        if self.crash_count >= self.crash_budget {
            self.status = PluginPanelStatus::CircuitBroken;
            output.push(
                OutputChannel::PluginHost,
                OutputLevel::Error,
                now_ms,
                &format!(
                    "{} tripped crash budget ({}/{})",
                    self.plugin_id, self.crash_count, self.crash_budget
                ),
            );
        } else {
            self.status = PluginPanelStatus::CrashedBackoff;
            output.push(
                OutputChannel::PluginHost,
                OutputLevel::Warn,
                now_ms,
                &format!(
                    "{} crashed ({}/{}), restarting with backoff",
                    self.plugin_id, self.crash_count, self.crash_budget
                ),
            );
        }
        self.status
    }
}

/// Emits the `460px` Capability Consent dialog listing every permission requested by `state`.
pub(crate) fn emit_consent_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &PluginGuiState,
    on_approve: BoundAction,
    on_deny: BoundAction,
) {
    if !state.consent_dialog_open {
        return;
    }
    let caps = state
        .requested_capabilities
        .iter()
        .map(|cap| format!("{cap:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let dialog = ModalDialogState {
        open: true,
        title: crate::workbench_app::i18n::tr_args(
            "common-plugin-consent-title",
            &[("id", kode_core::i18n::ArgValue::Str(&state.plugin_id))],
        ),
        description: crate::workbench_app::i18n::tr_args(
            "common-plugin-consent-body",
            &[("caps", kode_core::i18n::ArgValue::Str(&caps))],
        ),
        fields: Vec::new(),
        confirm_label: crate::workbench_app::i18n::tr("common-allow"),
        cancel_label: crate::workbench_app::i18n::tr("common-deny"),
        danger_confirm: false,
        focused_slot: 0,
        return_focus_id: None,
    };
    emit_modal_dialog(writer, context, &dialog, on_approve, on_deny);
}
