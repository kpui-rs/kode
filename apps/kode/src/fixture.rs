// @author kongweiguang

//! Shared native and headless runtime construction for the stateful Kode workbench.

pub(crate) mod backend_bridge;
pub(crate) mod bench;
pub(crate) mod host;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kpui::prelude::{AppRuntime, HeadlessHost, WindowConfig, WindowId};
use kpui::types::ScopeId;

use self::host::HitTestHostExt;
#[cfg(not(test))]
use self::host::WorkbenchHost;
#[cfg(test)]
pub(crate) use self::host::WorkbenchHost;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

pub(crate) const WINDOW_TITLE: &str = "Kode";
pub(crate) const DEFAULT_VIEWPORT: kpui::types::Size<kpui::prelude::Px> =
    kpui::types::Size::new(
        kpui::prelude::Px(crate::workbench_app::chrome::tokens::DEFAULT_WINDOW_W),
        kpui::prelude::Px(crate::workbench_app::chrome::tokens::DEFAULT_WINDOW_H),
    );

/// Holds the concrete runtime and controller handle so tests and automation inspect the same state.
pub(crate) struct WorkbenchSession<H: HitTestHostExt> {
    pub(crate) runtime: AppRuntime<WorkbenchApp, WorkbenchHost<H>>,
    pub(crate) scope: ScopeId,
    pub(crate) controller: Rc<RefCell<KodeWorkbench>>,
}

impl<H: HitTestHostExt> WorkbenchSession<H> {
    /// Dispatches a typed action and synchronizes the active v7 runtime palette.
    pub(crate) fn dispatch_message(&mut self, message: WorkbenchMsg) -> Result<(), String> {
        self.runtime
            .dispatch_message(message)
            .map_err(|error| format!("workbench message dispatch failed: {error}"))?;
        self.sync_palette()
    }

    /// Activates one committed native slot and synchronizes the active v7 runtime palette.
    pub(crate) fn activate(&mut self, slot_index: usize) -> Result<(), String> {
        let scope = self.scope;
        self.runtime
            .activate(scope, slot_index)
            .map_err(|error| format!("workbench slot activation failed: {error}"))?;
        self.sync_palette()
    }

    /// Applies the current 8-preset theme to KPUI's palette and presents a fresh derived frame.
    pub(crate) fn sync_palette(&mut self) -> Result<(), String> {
        let preset = {
            let st = self
                .runtime
                .state()
                .map_err(|error| format!("workbench state read failed: {error}"))?;
            crate::theme::KodeThemeId::from_id(&st.0.shell.settings.v5.selected_theme_id)
                .unwrap_or_else(|| st.0.shell.theme.preset())
        };
        self.runtime
            .set_palette(crate::workbench_app::theme::palette_for_preset(preset));
        self.runtime
            .rebuild_frame()
            .map_err(|error| format!("workbench palette frame failed: {error}"))?;
        Ok(())
    }
}

/// Builds the stateful controller, shared app facade, root scope, and first planned frame.
pub(crate) fn create_workbench_runtime<H: HitTestHostExt>(
    settings: &WorkbenchSettings,
    host: H,
    root: impl AsRef<Path>,
    window_id: WindowId,
) -> Result<WorkbenchSession<H>, String> {
    let loaded_settings = crate::workbench_app::shell_state::SettingsState::load_startup();
    create_workbench_runtime_with_settings(settings, loaded_settings, host, root, window_id)
}

/// Builds a workbench runtime using an explicit `SettingsState` (used by startup and tests).
pub(crate) fn create_workbench_runtime_with_settings<H: HitTestHostExt>(
    settings: &WorkbenchSettings,
    loaded_settings: crate::workbench_app::shell_state::SettingsState,
    host: H,
    root: impl AsRef<Path>,
    window_id: WindowId,
) -> Result<WorkbenchSession<H>, String> {
    let _ = settings;
    let controller = Rc::new(RefCell::new(KodeWorkbench::new(root)?));
    create_workbench_runtime_with_controller(
        controller,
        loaded_settings,
        host,
        window_id,
    )
}

/// Builds a workbench runtime around an already-initialized controller so native hosts can
/// finish workspace scanning before creating an HWND that external UIA clients may query.
fn create_workbench_runtime_with_controller<H: HitTestHostExt>(
    controller: Rc<RefCell<KodeWorkbench>>,
    loaded_settings: crate::workbench_app::shell_state::SettingsState,
    host: H,
    window_id: WindowId,
) -> Result<WorkbenchSession<H>, String> {
    let effective_settings = WorkbenchSettings::new()
        .with_font_size_px(f32::from(loaded_settings.font_size))
        .with_tab_spaces(loaded_settings.tab_size);
    let host = WorkbenchHost::new(host, window_id)
        .with_backend_preference(loaded_settings.v5.render_backend_preference());
    let backend_bridge = host.backend_bridge();
    {
        let mut wb = controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        wb.set_wake_handle(host.wake_handle());
        wb.set_startup_settings(loaded_settings);
    }
    let viewport = host.viewport();
    let shared = host.viewport_share();
    let app = WorkbenchApp::new(Rc::clone(&controller), &effective_settings)
        .with_host_context(viewport, shared, window_id)
        .with_backend_bridge(backend_bridge);
    let mut runtime = AppRuntime::new(app, host)
        .map_err(|error| format!("workbench app registration failed: {error}"))?;
    runtime.register_asset_source(std::sync::Arc::new(crate::icons::KodeAssetSource));
    // Hydrate persisted SettingsState into ShellState before reading palette or building frame 0.
    runtime
        .dispatch_message(WorkbenchMsg::Noop)
        .map_err(|error| format!("workbench settings hydration failed: {error}"))?;
    let theme = runtime
        .state()
        .map_err(|error| format!("initial workbench state failed: {error}"))?
        .0
        .shell
        .theme;
    runtime.set_palette(theme.palette());
    let scope = runtime
        .create_scope()
        .map_err(|error| format!("workbench root scope failed: {error}"))?;
    let mut session = WorkbenchSession {
        runtime,
        scope,
        controller,
    };
    session
        .sync_palette()
        .map_err(|error| format!("workbench first frame failed: {error}"))?;
    Ok(session)
}

/// Builds a real workbench frame and verifies committed text plus visible scene geometry.
pub(crate) fn fixture_smoke_summary(
    settings: &WorkbenchSettings,
    descriptor: &WindowConfig,
    root: impl AsRef<Path>,
) -> Result<String, String> {
    let host = HeadlessHost::new(descriptor.initial_size());
    let mut session = create_workbench_runtime(settings, host, root, WindowId::INVALID)
        .map_err(|error| format!("headless workbench frame build failed: {error}"))?;
    let menu_slot = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .and_then(|slots| {
            slots.iter().position(|slot| {
                slot.key == kpui::prelude::NodeKey::from_str("kode/topbar/menu")
                    && slot.binding != kpui::prelude::Slot::NONE_INDEX
            })
        });
    if let Some(index) = menu_slot {
        session.activate(index)?;
    }
    session.dispatch_message(WorkbenchMsg::Noop)?;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .ok_or_else(|| "workbench root scope was not committed".to_string())?;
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
    if text_nodes == 0 || frame.quads().is_empty() {
        return Err(format!(
            "headless workbench frame did not emit real text and chrome quads (text={text_nodes}, quads={}, damage={})",
            frame.quads().len(),
            frame.damage().len()
        ));
    }
    if frame.viewport().width.0 <= 0 || frame.viewport().height.0 <= 0 {
        return Err("headless workbench frame has an invalid viewport".to_string());
    }
    let semantic = session
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_string())?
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
#[allow(dead_code, reason = "Convenience entry point defaulting to settings/auto backend")]
pub(crate) fn run_native_workbench(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
    root: impl AsRef<Path>,
) -> Result<(), String> {
    run_native_workbench_with_backend(settings, descriptor, root, None)
}

/// Runs the native workbench honoring an optional CLI `--renderer gpu|cpu|auto` override.
#[allow(
    dead_code,
    reason = "Convenience wrapper kept for existing callers without explicit LaunchIntent"
)]
#[cold]
#[inline(never)]
pub(crate) fn run_native_workbench_with_backend(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
    root: impl AsRef<Path>,
    cli_backend: Option<kpui::host::RenderBackendPreference>,
) -> Result<(), String> {
    let default_intent = crate::workbench_app::controller::cli_launch::LaunchIntent::default();
    run_native_workbench_with_launch(settings, descriptor, root, cli_backend, &default_intent)
}

/// Runs the native workbench with live CLI `LaunchIntent` (`path:line:col`, `--diff`, `--wait`)
/// and a profile-isolated single-instance loopback listener.
#[cold]
#[inline(never)]
pub(crate) fn run_native_workbench_with_launch(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
    root: impl AsRef<Path>,
    cli_backend: Option<kpui::host::RenderBackendPreference>,
    intent: &crate::workbench_app::controller::cli_launch::LaunchIntent,
) -> Result<(), String> {
    let launch_started = std::time::Instant::now();
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let (mut loaded_settings, prebuilt_controller) = {
        let _ = settings;
        let loaded = crate::workbench_app::shell_state::SettingsState::load_startup();
        // Pure in-memory skeleton (< 10ms) so the native HWND appears and answers UIA immediately.
        let controller = Rc::new(RefCell::new(KodeWorkbench::new_skeleton(root)?));
        (loaded, controller)
    };
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let startup_pref = if let Some(pref) = cli_backend {
        loaded_settings.v5.render_backend = match pref {
            kpui::host::RenderBackendPreference::Gpu => "gpu",
            kpui::host::RenderBackendPreference::Cpu => "cpu",
            _ => "auto",
        }
        .to_owned();
        loaded_settings.v5.cli_render_backend = true;
        pref
    } else {
        loaded_settings.v5.render_backend_preference()
    };
    #[cfg(target_os = "windows")]
    let host = kpui::host::windows::WindowsRuntimeHost::new_with_backend(descriptor, startup_pref)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?; // I18N-ALLOW: startup host diagnostic
    #[cfg(target_os = "macos")]
    let host = kpui::host::macos::MacosRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?; // I18N-ALLOW: startup host diagnostic
    #[cfg(target_os = "linux")]
    let host = kpui::host::linux::LinuxRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?; // I18N-ALLOW: startup host diagnostic
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (settings, descriptor, root, cli_backend);
        return Err("native Kode desktop launch is unsupported on this target".to_string());
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        let window_id = host.window();
        let mut session = create_workbench_runtime_with_controller(
            prebuilt_controller,
            loaded_settings,
            host,
            window_id,
        )
        .map_err(|error| format!("native workbench composition failed: {error}"))?;
        let first_frame_ms = launch_started.elapsed().as_secs_f64() * 1000.0;
        if first_frame_ms > 300.0 {
            #[allow(
                clippy::print_stderr,
                reason = "Explicit cold-start budget diagnostic warning emitted only above 300ms"
            )]
            {
                eprintln!("[kode-perf] startup first frame exceeded 300ms budget: {first_frame_ms:.2}ms");
            }
        }
        apply_launch_and_hydrate(&session, intent);
        if let Ok(mut c) = session.controller.try_borrow_mut()
            && let Some(srv) = crate::cli::SingleInstanceServer::start_for_current_env_with_wake(c.wake_handle())
        {
            c.attach_ipc_server(std::sync::Arc::new(srv));
        }
        let loop_res = session
            .runtime
            .run_until_close()
            .map_err(|error| format!("native workbench event loop failed: {error}"));
        if let (Ok(controller), Ok(st)) = (session.controller.try_borrow(), session.runtime.state()) {
            controller.save_default_session(&st.0.shell, &st.0.w10);
        }
        loop_res
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn apply_launch_and_hydrate<H: HitTestHostExt>(
    session: &WorkbenchSession<H>,
    intent: &crate::workbench_app::controller::cli_launch::LaunchIntent,
) {
    let opened = session
        .controller
        .try_borrow_mut()
        .map(|mut c| {
            let opened = c.apply_launch_intent(intent).unwrap_or(false);
            c.start_background_hydration();
            opened
        })
        .unwrap_or(false);
    if opened && let (Ok(c), Ok(st)) = (session.controller.try_borrow(), session.runtime.state()) {
        c.save_default_session(&st.0.shell, &st.0.w10);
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

    #[test]
    fn native_window_title_is_clean() {
        assert_eq!(WINDOW_TITLE, "Kode");
    }

    fn temp_fixture_dir(label: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-r2p1-{label}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        std::fs::write(dir.join("main.rs"), "fn main() {}\n")
            .unwrap_or_else(|e| panic!("write main.rs: {e}"));
        dir
    }

    #[test]
    fn malformed_settings_jsonc_is_preserved_byte_for_byte_and_blocks_set_theme() {
        use crate::workbench_app::shell_state::SettingsState;
        use crate::workbench_app::theme::UiTheme;

        let dir = temp_fixture_dir("settings-malformed");
        let path = dir.join("settings.jsonc");
        let raw_bad = b"{\n  // user broken config\n  \"editor.fontSize\": ,\n}\n";
        std::fs::write(&path, raw_bad).unwrap_or_else(|e| panic!("write bad settings: {e}"));

        let loaded = SettingsState::load_from_startup_path(&path);
        assert!(loaded.load_failed);
        let mut settings = loaded.clone();
        assert!(settings.apply_jsonc_update("editor.tabSize", "2").is_err());
        assert_eq!(std::fs::read(&path).unwrap_or_default(), raw_bad);

        let host = HeadlessHost::new(DEFAULT_VIEWPORT);
        let mut session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            loaded,
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let _ = session.dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light));
        let shell = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state read failed: {e}"))
            .0
            .shell
            .clone();
        assert_eq!(shell.theme, UiTheme::Dark);
        assert_eq!(shell.settings.theme, UiTheme::Dark);
        assert!(shell.notice.is_some());
        assert_eq!(std::fs::read(&path).unwrap_or_default(), raw_bad);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_settings_edit_is_preserved_when_kode_updates_another_key() {
        use crate::workbench_app::shell_state::SettingsState;

        let dir = temp_fixture_dir("settings-external-edit");
        let path = dir.join("settings.jsonc");
        let initial_disk =
            "{\n  // keep me\n  \"editor.fontSize\": 13,\n  \"editor.tabSize\": 4\n}\n";
        std::fs::write(&path, initial_disk).unwrap_or_else(|e| panic!("write settings: {e}"));

        let mut settings = SettingsState::load_from_startup_path(&path);
        assert!(!settings.load_failed);

        // External editor updates fontSize and adds a custom key before Kode saves tabSize.
        let external_disk = "{\n  // keep me\n  \"editor.fontSize\": 18,\n  \"editor.tabSize\": 4,\n  \"custom.flag\": true\n}\n";
        std::fs::write(&path, external_disk)
            .unwrap_or_else(|e| panic!("external edit failed: {e}"));

        settings
            .apply_jsonc_update("editor.tabSize", "2")
            .unwrap_or_else(|e| panic!("tabSize update failed: {e}"));
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(saved.contains("// keep me"));
        assert!(saved.contains("\"editor.fontSize\": 18"));
        assert!(saved.contains("\"custom.flag\": true"));
        assert!(saved.contains("\"editor.tabSize\": 2"));
        assert_eq!(settings.font_size, 18);

        // If an external edit makes the file malformed, writes fail closed without clobbering.
        let broken_disk = "{ broken";
        std::fs::write(&path, broken_disk).unwrap_or_else(|e| panic!("write broken: {e}"));
        assert!(settings.apply_jsonc_update("editor.tabSize", "8").is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            broken_disk
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn explorer_expansion_signals_async_wake_handle() {
        let dir = temp_fixture_dir("explorer-wake");
        std::fs::create_dir_all(dir.join("sub")).unwrap_or_else(|e| panic!("mkdir sub: {e}"));
        std::fs::write(dir.join("sub").join("a.rs"), "fn a() {}\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let ws_fs = std::sync::Arc::new(kode_core::workspace::StdWorkspaceFs::new(dir.clone()));
        let mut tree = kode_core::workspace::WorkspaceTree::new("ws", ws_fs)
            .unwrap_or_else(|e| panic!("tree init: {e}"));
        tree.expand_dir("")
            .unwrap_or_else(|e| panic!("root expand: {e}"));
        let mut explorer =
            crate::explorer::ExplorerController::mount(tree).unwrap_or_else(|e| panic!("{e}"));
        let wake = host::AsyncWakeHandle::default();
        explorer.set_wake_handle(wake.clone());
        explorer
            .request_expand("sub")
            .unwrap_or_else(|e| panic!("expand sub: {e}"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut woke = false;
        while std::time::Instant::now() < deadline {
            if wake.take() {
                woke = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            woke,
            "explorer background expansion must trigger AsyncWakeHandle"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
