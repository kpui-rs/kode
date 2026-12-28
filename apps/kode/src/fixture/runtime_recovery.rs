// @author kongweiguang
#![deny(unsafe_code)]

//! Best-effort runtime diagnostics independent of the deferred effect queue.

use std::cell::{Cell, RefCell};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kpui::prelude::AppRuntime;

use super::host::{BackendBridge, HitTestHostExt, WorkbenchHost};
use crate::ops_recovery::{self, LogLevel};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;
use crate::workbench_app::WorkbenchApp;
use kpui::types::{LocalNodeKey, NodeKey, ScopeId};

const OVERLAY_KEYS: &[&str] = &[
    "kode/popup/scrim", "kode/popup/menu", "kode/settings/scrim", "kode/settings/card",
    "kode/quick_open/scrim", "kode/quick_open/card", "kode/floating_picker/scrim",
    "kode/floating_picker/card", "kode/lsp/ws_symbols/scrim", "kode/lsp/ws_symbols/dialog",
];

type PendingOverlay = (LocalNodeKey, Option<PopupKind>);

/// Carries exact overlay failures to the next UI event without modifying the effect queue.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecoveryBridge {
    popup: Rc<Cell<Option<PopupKind>>>,
    pending: Rc<RefCell<Vec<PendingOverlay>>>,
}

impl RecoveryBridge {
    /// Records the popup identity belonging to the frame currently being emitted.
    pub(crate) fn capture_popup(&self, popup: Option<PopupKind>) {
        self.popup.set(popup);
    }

    /// Queues a bounded identity snapshot and preserves the popup kind that failed.
    fn request(&self, key: LocalNodeKey) {
        if let Ok(mut pending) = self.pending.try_borrow_mut() {
            let item = (key, self.popup.get());
            if pending.len() < 16 && !pending.contains(&item) {
                pending.push(item);
            }
        }
    }

    /// Closes only a still-matching overlay and retains all unrelated workbench state.
    pub(crate) fn apply(&self, state: &mut WorkbenchState) -> bool {
        let Ok(mut pending) = self.pending.try_borrow_mut() else { return false; };
        let mut changed = false;
        for (key, popup) in pending.drain(..) {
            if key.is_row_keyed { continue; }
            let matches = |name| key.key == NodeKey::from_str(name);
            if matches("kode/popup/scrim") || matches("kode/popup/menu") {
                if popup.is_some_and(|kind| matches!(kind, PopupKind::Menu | PopupKind::Project | PopupKind::Branch))
                    && state.shell.open_popup == popup {
                    state.shell.close_popup();
                    changed = true;
                }
            } else if matches("kode/settings/scrim") || matches("kode/settings/card") {
                changed |= std::mem::take(&mut state.shell.settings_open);
            } else if matches("kode/quick_open/scrim") || matches("kode/quick_open/card") {
                if state.shell.w6.quick_open.open {
                    state.shell.w6.quick_open.close();
                    changed = true;
                }
            } else if matches("kode/floating_picker/scrim") || matches("kode/floating_picker/card") {
                changed |= std::mem::take(&mut state.shell.w6.floating_picker.open);
            } else if matches("kode/lsp/ws_symbols/scrim") || matches("kode/lsp/ws_symbols/dialog") {
                changed |= std::mem::take(&mut state.lsp_bridge.intel_mut().workspace_symbols.open);
            }
        }
        if changed {
            let diff = state.controller.try_borrow().is_ok_and(|c| c.is_diff_toolbar_active());
            state.shell.reconcile_active_input_with_diff(diff);
        }
        changed
    }
}

/// Registers only exact dynamic overlay identities in the mounted workbench scope.
pub(super) fn register_overlays<A: kpui::Application, H: HitTestHostExt>(
    runtime: &mut AppRuntime<A, WorkbenchHost<H>>, scope: ScopeId,
) {
    for name in OVERLAY_KEYS {
        runtime.register_recoverable_overlay(scope, LocalNodeKey::semantic(NodeKey::from_str(name)));
    }
}

const MAX_LOG_BYTES: u64 = 256 * 1024;
const MAX_MESSAGE_CHARS: usize = 2048;

/// Resolves the profile-specific diagnostic path without performing startup I/O.
fn log_path() -> Option<PathBuf> {
    Some(kode_core::workbench::resolve_user_data_dir()?.join("logs").join("runtime.log"))
}

/// Appends one bounded, single-line diagnostic and retains one previous oversized log.
fn append_log(path: &Path, message: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let bounded: String = message.chars().take(MAX_MESSAGE_CHARS)
        .flat_map(char::escape_default).collect();
    if fs::metadata(path).is_ok_and(|metadata| {
        metadata.len().saturating_add(bounded.len() as u64).saturating_add(1) > MAX_LOG_BYTES
    }) {
        let backup = path.with_extension("log.1");
        let _ = fs::remove_file(&backup);
        if fs::rename(path, backup).is_err() {
            return;
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{bounded}");
    }
}

/// Publishes the same bounded diagnostic to disk, the Logs panel, and a non-modal notice.
fn record_diagnostic(path: Option<&Path>, bridge: &BackendBridge, message: &str) {
    let bounded: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    if let Some(path) = path {
        append_log(path, &bounded);
    }
    ops_recovery::record_log(LogLevel::Error, "runtime", &bounded);
    bridge.set_notice(crate::workbench_app::i18n::tr("common-runtime-error-notice"));
}

/// Installs direct recovery reporting before the first frame can fail.
pub(super) fn attach<H: HitTestHostExt>(
    runtime: &mut AppRuntime<WorkbenchApp, WorkbenchHost<H>>,
    bridge: BackendBridge,
) {
    let path = log_path();
    install(runtime, bridge, path);
}

/// Installs callbacks with an explicit path so test runtimes never write to the user profile.
fn install<A: kpui::Application, H: HitTestHostExt>(
    runtime: &mut AppRuntime<A, WorkbenchHost<H>>,
    bridge: BackendBridge,
    path: Option<PathBuf>,
) {
    let recovery = bridge.recovery();
    let wake = runtime.host().wake_handle();
    let error_wake = wake.clone();
    runtime.set_on_recoverable_error(Some(Box::new(move |_phase, _scope, key| {
        recovery.request(key);
        wake.notify();
    })));
    runtime.set_runtime_error_callback(Some(Box::new(move |record| {
        let message = format!(
            "phase={:?} disposition={:?} scope={:?} node={:?} error={}",
            record.phase(), record.disposition(), record.scope_id(), record.node_key(), record.message()
        );
        record_diagnostic(path.as_deref(), &bridge, &message);
        error_wake.notify();
    })));
}

/// Records startup failures even when no runtime or window could be constructed.
pub(crate) fn record_fatal(error: &str) {
    if let Some(path) = log_path() {
        append_log(&path, &format!("phase=Startup disposition=GracefulTerminate error={error}"));
    }
    ops_recovery::record_log(LogLevel::Error, "runtime", error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpui::Application;

    #[test]
    fn log_rotates_before_an_append_would_cross_the_limit() {
        let root = std::env::temp_dir().join(format!(
            "kode-runtime-log-{}-{:?}", std::process::id(), std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|error| panic!("create directory: {error}"));
        let path = root.join("runtime.log");
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize - 2])
            .unwrap_or_else(|error| panic!("write log: {error}"));
        append_log(&path, "new entry");
        assert_eq!(fs::metadata(root.join("runtime.log.1")).map(|m| m.len()).ok(), Some(MAX_LOG_BYTES - 2));
        assert_eq!(fs::read_to_string(path).ok().as_deref(), Some("new entry\n"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_rotation_does_not_grow_the_current_log() {
        let root = std::env::temp_dir().join(format!(
            "kode-runtime-log-blocked-{}-{:?}", std::process::id(), std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("runtime.log.1")).unwrap_or_else(|error| panic!("create backup directory: {error}"));
        let path = root.join("runtime.log");
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize - 2]).unwrap_or_else(|error| panic!("write log: {error}"));
        append_log(&path, "new entry");
        assert_eq!(fs::metadata(path).map(|metadata| metadata.len()).ok(), Some(MAX_LOG_BYTES - 2));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_closes_only_the_attributed_overlay() {
        let controller = Rc::new(RefCell::new(
            crate::workbench_app::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
                .unwrap_or_else(|error| panic!("controller init failed: {error}")),
        ));
        let mut state = WorkbenchState::new(controller, kpui::types::WindowId::INVALID);
        state.shell.open_popup = Some(PopupKind::Menu);
        state.shell.settings_open = true;
        state.shell.w6.quick_open.open = true;
        let bridge = RecoveryBridge::default();
        bridge.capture_popup(Some(PopupKind::Menu));
        bridge.request(LocalNodeKey::semantic(NodeKey::from_str("kode/popup/menu")));
        assert!(bridge.apply(&mut state));
        assert!(state.shell.open_popup.is_none());
        assert!(state.shell.settings_open);
        assert!(state.shell.w6.quick_open.open);

        state.shell.open_popup = Some(PopupKind::Branch);
        bridge.request(LocalNodeKey::semantic(NodeKey::from_str("kode/popup/menu")));
        assert!(!bridge.apply(&mut state));
        assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    }

    /// Injects an attributed overlay failure while delegating event recovery to the real app.
    struct OverlayFailureApp {
        inner: WorkbenchApp,
        injected: bool,
    }

    impl Application for OverlayFailureApp {
        type State = kpui::prelude::ValueState<WorkbenchState>;
        type Message = crate::workbench_app::messages::WorkbenchMsg;
        type Routes = crate::workbench_app::messages::WorkbenchRoutes;

        fn initial_state(&self) -> Self::State {
            let mut state = self.inner.initial_state();
            state.0.shell.open_popup = Some(PopupKind::Branch);
            state.0.shell.w6.quick_open.open = true;
            state
        }

        fn register(&mut self, setup: &mut kpui::prelude::AppSetup<'_, Self::State, Self::Message>)
            -> Result<Self::Routes, kpui::kernel::RegisterError> {
            self.inner.register(setup)
        }

        fn emit(&self, state: &Self::State, _: &Self::Routes, _: ScopeId, writer: &mut kpui::prelude::SlotWriter) {
            writer.text(NodeKey::from_str("test/base"), "base");
            if state.0.shell.settings_open {
                let key = NodeKey::from_str("kode/settings/scrim");
                writer.text(key, "first");
                writer.text(key, "duplicate");
            }
        }

        fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
            WorkbenchApp::reducer()
        }

        fn on_platform_event_with_ctx(&mut self, state: &mut Self::State,
            event: &kpui::platform::PlatformEvent, ctx: &kpui::prelude::EventCtx<'_>) -> kpui::Invalidation {
            if !self.injected && matches!(event, kpui::platform::PlatformEvent::IdleTimeout) {
                self.injected = true;
                state.0.shell.settings_open = true;
                return true.into();
            }
            self.inner.on_platform_event_with_ctx(state, event, ctx)
        }
    }

    #[derive(Debug, Default)]
    struct OverlayEventHost { sent: bool }
    impl kpui::host::RuntimeHost for OverlayEventHost {
        fn viewport(&self) -> kpui::types::Size<kpui::types::Px> {
            kpui::types::Size::new(kpui::types::Px(800.0), kpui::types::Px(600.0))
        }
        fn scale_factor(&self) -> kpui::types::ScaleFactor { kpui::types::ScaleFactor::STANDARD_1X }
        fn present(&mut self, _: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> { Ok(()) }
        fn capabilities(&self) -> kpui::host::HostCapabilities { kpui::host::HostCapabilities::default() }
        fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
            if !std::mem::replace(&mut self.sent, true) {
                Ok(Some(kpui::platform::PlatformEvent::IdleTimeout))
            } else {
                Ok(Some(kpui::platform::PlatformEvent::WindowDestroyed { window: kpui::types::WindowId::INVALID }))
            }
        }
    }
    impl HitTestHostExt for OverlayEventHost {}

    /// Confirms a real attributed emit failure closes its overlay and leaves other state intact.
    #[test]
    fn attributed_emit_failure_recovers_the_exact_overlay_in_the_event_loop() {
        let controller = Rc::new(RefCell::new(crate::workbench_app::KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|error| panic!("controller: {error}"))));
        let host = WorkbenchHost::new(OverlayEventHost::default(), kpui::types::WindowId::INVALID);
        let bridge = host.backend_bridge();
        let app = OverlayFailureApp {
            inner: WorkbenchApp::new(controller, &kode_core::WorkbenchSettings::new()).with_backend_bridge(bridge.clone()),
            injected: false,
        };
        let mut runtime = AppRuntime::new(app, host).unwrap_or_else(|error| panic!("runtime: {error}"));
        install(&mut runtime, bridge, None);
        let scope = runtime.create_scope().unwrap_or_else(|error| panic!("scope: {error}"));
        register_overlays(&mut runtime, scope);
        runtime.run_until_close().unwrap_or_else(|error| panic!("loop: {error}"));
        assert!(runtime.recent_runtime_errors().any(|record| record.node_key()
            == Some(LocalNodeKey::semantic(NodeKey::from_str("kode/settings/scrim")))));
        let state = runtime.state().unwrap_or_else(|error| panic!("state: {error}"));
        assert!(!state.0.shell.settings_open);
        assert_eq!(state.0.shell.open_popup, Some(PopupKind::Branch));
        assert!(state.0.shell.w6.quick_open.open);
    }

    #[derive(Debug)]
    struct FailingPresentHost {
        fail: Rc<Cell<bool>>,
        forwarded: Rc<Cell<u32>>,
    }

    impl kpui::host::RuntimeHost for FailingPresentHost {
        fn viewport(&self) -> kpui::types::Size<kpui::types::Px> {
            kpui::types::Size::new(kpui::types::Px(800.0), kpui::types::Px(600.0))
        }
        fn scale_factor(&self) -> kpui::types::ScaleFactor {
            kpui::types::ScaleFactor::STANDARD_1X
        }
        fn present(&mut self, _: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> {
            if self.fail.replace(false) {
                return Err(kpui::host::HostError::Platform(
                    kpui::platform::PlatformError::BackendFailure("injected presentation failure"),
                ));
            }
            Ok(())
        }
        fn on_runtime_error(&mut self, _: &kpui::runtime::RuntimeErrorRecord) {
            self.forwarded.set(self.forwarded.get() + 1);
        }
        fn capabilities(&self) -> kpui::host::HostCapabilities {
            kpui::host::HostCapabilities::default()
        }
        fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
            Ok(Some(kpui::platform::PlatformEvent::WindowDestroyed { window: kpui::types::WindowId::INVALID }))
        }
    }
    impl HitTestHostExt for FailingPresentHost {}

    #[test]
    fn runtime_callback_reports_present_failure_without_ending_the_loop() {
        let _guard = ops_recovery::test_global_ops_guard();
        let _ = ops_recovery::take_logs();
        let fail = Rc::new(Cell::new(false));
        let forwarded = Rc::new(Cell::new(0));
        let host = FailingPresentHost { fail: Rc::clone(&fail), forwarded: Rc::clone(&forwarded) };
        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(), host, env!("CARGO_MANIFEST_DIR"), kpui::types::WindowId::INVALID,
        ).unwrap_or_else(|error| panic!("runtime init failed: {error}"));
        let bridge = session.runtime.host().backend_bridge();
        install(&mut session.runtime, bridge.clone(), None);
        fail.set(true);
        session.runtime.run_until_close().unwrap_or_else(|error| panic!("loop failed: {error}"));
        assert!(ops_recovery::take_logs().iter().any(|entry|
            entry.subsystem == "runtime" && entry.message.contains("injected presentation failure")));
        assert!(bridge.active_notice().is_some());
        let state = session.runtime.state().unwrap_or_else(|error| panic!("state: {error}"));
        let expected = crate::workbench_app::i18n::tr("common-runtime-error-notice");
        assert!(state.0.shell.notifications.visible_toasts().0.iter().any(|toast| toast.body == expected));
        assert!(forwarded.get() > 0);
    }

    #[test]
    fn diagnostic_reaches_log_ring_and_notice() {
        let _guard = ops_recovery::test_global_ops_guard();
        let _ = ops_recovery::take_logs();
        let bridge = BackendBridge::default();
        record_diagnostic(None, &bridge, "phase=Present error=failed");
        let entries = ops_recovery::take_logs();
        assert!(entries.iter().any(|entry| entry.level == LogLevel::Error
            && entry.subsystem == "runtime" && entry.message.contains("phase=Present")));
        assert!(bridge.active_notice().is_some());
    }
}
