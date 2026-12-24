// @author kongweiguang

//! Shared native and headless runtime construction for the stateful Kode workbench.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kpui::host::RuntimeHost;
use kpui::prelude::{AppRuntime, HeadlessHost, ThemeTokens, WindowConfig};
use kpui::types::ScopeId;

use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

pub(crate) const WINDOW_TITLE: &str = "kode  Project / File  Quick Open";
pub(crate) const DEFAULT_VIEWPORT: kpui::types::Size<kpui::prelude::Px> =
    kpui::types::Size::new(kpui::prelude::Px(1440.0), kpui::prelude::Px(900.0));

/// Holds the concrete runtime and controller handle so tests and automation inspect the same state.
pub(crate) struct WorkbenchSession<H: RuntimeHost> {
    pub(crate) runtime: AppRuntime<WorkbenchApp, H>,
    pub(crate) scope: ScopeId,
    pub(crate) controller: Rc<RefCell<KodeWorkbench>>,
}

/// Builds the stateful controller, shared app facade, root scope, and first planned frame.
fn create_workbench_runtime<H: RuntimeHost>(
    settings: &WorkbenchSettings,
    host: H,
    root: impl AsRef<Path>,
) -> Result<WorkbenchSession<H>, String> {
    let controller = Rc::new(RefCell::new(KodeWorkbench::new(root)?));
    let app = WorkbenchApp::new(Rc::clone(&controller), settings);
    let mut runtime = AppRuntime::new(app, host)
        .map_err(|error| format!("workbench app registration failed: {error}"))?;
    runtime.set_palette(ThemeTokens::dark().to_palette());
    let scope = runtime
        .create_scope()
        .map_err(|error| format!("workbench root scope failed: {error}"))?;
    runtime
        .rebuild_frame()
        .map_err(|error| format!("workbench first frame failed: {error}"))?;
    Ok(WorkbenchSession {
        runtime,
        scope,
        controller,
    })
}

/// Builds a real workbench frame and verifies committed text plus visible scene geometry.
pub(crate) fn fixture_smoke_summary(
    settings: &WorkbenchSettings,
    descriptor: &WindowConfig,
    root: impl AsRef<Path>,
) -> Result<String, String> {
    let host = HeadlessHost::new(descriptor.initial_size());
    let session = create_workbench_runtime(settings, host, root)
        .map_err(|error| format!("headless workbench frame build failed: {error}"))?;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .ok_or_else(|| "workbench root scope was not committed".to_owned())?;
    let text_nodes = slots
        .iter()
        .filter(|slot| {
            session
                .runtime
                .kernel()
                .committed_text(session.scope, slot)
                .is_some()
        })
        .count();
    let frame = session.runtime.frame_plan();
    if text_nodes == 0 || frame.quads().is_empty() || frame.damage().is_empty() {
        return Err("headless workbench frame did not emit real text and chrome quads".to_owned());
    }
    if frame.viewport().width.0 <= 0 || frame.viewport().height.0 <= 0 {
        return Err("headless workbench frame has an invalid viewport".to_owned());
    }
    let semantic = session
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .inspect_summary()
        .to_json();
    Ok(format!(
        "{{\"mode\":\"fixture-smoke\",\"window\":\"{}\",\"text_nodes\":{},\"quads\":{},\"viewport_px\":[{},{}],\"zero_panic\":true,\"semantic\":{}}}",
        descriptor.title(),
        text_nodes,
        frame.quads().len(),
        frame.viewport().width.0,
        frame.viewport().height.0,
        semantic,
    ))
}

/// Runs the shared workbench application inside the platform-native KPUI host event loop.
pub(crate) fn run_native_workbench(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
    root: impl AsRef<Path>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let host = kpui::host::windows::WindowsRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?;
    #[cfg(target_os = "macos")]
    let host = kpui::host::macos::MacosRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?;
    #[cfg(target_os = "linux")]
    let host = kpui::host::linux::LinuxRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?;
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (settings, descriptor, root);
        return Err("native Kode desktop launch is unsupported on this target".to_owned());
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        let mut session = create_workbench_runtime(settings, host, root)
            .map_err(|error| format!("native workbench composition failed: {error}"))?;
        session
            .runtime
            .run_until_close()
            .map_err(|error| format!("native workbench event loop failed: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a headless product frame with real workbench text and visible geometry.
    #[test]
    fn fixture_smoke_emits_workbench_text_and_quads() {
        let settings = WorkbenchSettings::new();
        let descriptor = WindowConfig::new(WINDOW_TITLE, DEFAULT_VIEWPORT);
        let summary = fixture_smoke_summary(&settings, &descriptor, env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|error| panic!("fixture smoke failed: {error}"));
        assert!(summary.contains("\"text_nodes\":"));
        assert!(summary.contains("\"quads\":"));
        assert!(summary.contains("\"zero_panic\":true"));
    }
}
