// @author kongweiguang

//! Shared native and headless composition for the early Kode workbench fixture.

mod chrome;
mod emit;

use kode_core::WorkbenchSettings;
use kpui::host::RuntimeHost;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, RuntimeError, SlotWriter, ThemeTokens,
    ValueState, WindowConfig,
};
use kpui::types::{ScopeId, Size};

pub(crate) const WINDOW_TITLE: &str = "kode  Project / File  Quick Open";
pub(crate) const DEFAULT_VIEWPORT: Size<kpui::prelude::Px> =
    Size::new(kpui::prelude::Px(1440.0), kpui::prelude::Px(900.0));

/// App state for the static fixture; future workbench providers can replace the region emitters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkbenchFixtureApp {
    font_size: kpui::prelude::Px,
    styles: Option<chrome::FixtureStyles>,
}

/// Creates the shared application composition used by headless smoke and the native desktop entry.
pub(crate) fn build_workbench_fixture_app(settings: &WorkbenchSettings) -> WorkbenchFixtureApp {
    WorkbenchFixtureApp {
        font_size: kpui::prelude::Px(settings.font_size_px()),
        styles: None,
    }
}

impl Application for WorkbenchFixtureApp {
    type State = ValueState<()>;
    type Message = ();
    type Routes = ();

    /// Starts with no mutable workbench state because the early fixture has no editing commands.
    fn initial_state(&self) -> Self::State {
        ValueState(())
    }

    /// Registers shared chrome and text styles once so every fixture region uses the same table.
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        let styles = chrome::register_styles(setup, self.font_size)?;
        self.styles = Some(styles);
        Ok(())
    }

    /// Emits stable regions so editor, terminal, explorer, and search providers can take over independently.
    fn emit(
        &self,
        _state: &Self::State,
        _routes: &Self::Routes,
        _scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        if let Some(styles) = self.styles {
            emit::emit_workbench(writer, styles);
        }
    }

    /// Returns a no-op reducer because the first fixture only validates composition and presentation.
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        reduce_noop
    }
}

/// Applies the pure no-op state transition used by the static composition fixture.
fn reduce_noop(
    _: &mut ValueState<()>,
    _: (),
    _: &mut kpui::prelude::Tx,
) -> Result<(), kpui::kernel::ReduceError> {
    Ok(())
}

/// Builds, emits, lays out, and plans one shared fixture frame without entering an event loop.
pub(crate) fn fixture_smoke_summary(
    settings: &WorkbenchSettings,
    descriptor: &WindowConfig,
) -> Result<String, String> {
    let host = HeadlessHost::new(descriptor.initial_size());
    let (runtime, scope) = create_workbench_runtime(settings, host)
        .map_err(|error| format!("fixture frame build failed: {error}"))?;
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .ok_or_else(|| "fixture root scope was not committed".to_owned())?;
    let text_nodes: Vec<&str> = slots
        .iter()
        .filter_map(|slot| runtime.kernel().committed_text(scope, slot))
        .collect();
    if !emit::EDITOR_LINES
        .iter()
        .all(|(line, _)| text_nodes.iter().any(|text| text == line))
    {
        return Err("fixture editor text nodes were not committed".to_owned());
    }
    let frame = runtime.frame_plan();
    if frame.viewport().width.0 <= 0 || frame.viewport().height.0 <= 0 || frame.damage().is_empty()
    {
        return Err("fixture frame plan has no valid viewport damage".to_owned());
    }
    if frame.quads().is_empty() {
        return Err("fixture frame plan contains no visible chrome geometry".to_owned());
    }
    Ok(format!(
        "{{\"mode\":\"fixture-smoke\",\"window\":\"{}\",\"text_nodes\":{},\"quads\":{},\"viewport_px\":[{},{}]}}",
        descriptor.title(),
        text_nodes.len(),
        frame.quads().len(),
        frame.viewport().width.0,
        frame.viewport().height.0,
    ))
}

/// Shares application setup between the native host and the deterministic headless fixture.
fn create_workbench_runtime<H: RuntimeHost>(
    settings: &WorkbenchSettings,
    host: H,
) -> Result<(AppRuntime<WorkbenchFixtureApp, H>, ScopeId), RuntimeError> {
    let app = build_workbench_fixture_app(settings);
    let mut runtime = AppRuntime::new(app, host)?;
    runtime.set_palette(ThemeTokens::dark().to_palette());
    let scope = runtime.create_scope()?;
    runtime.rebuild_frame()?;
    Ok((runtime, scope))
}

/// Runs the fixture in the native host's blocking event loop and returns after window close.
#[cfg(target_os = "windows")]
pub(crate) fn run_native_workbench(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
) -> Result<(), String> {
    let host = kpui::host::windows::WindowsRuntimeHost::new(descriptor)
        .map_err(|error| format!("native KPUI window creation failed: {error}"))?;
    let (mut runtime, _) = create_workbench_runtime(settings, host)
        .map_err(|error| format!("native workbench composition failed: {error}"))?;
    runtime
        .run_until_close()
        .map_err(|error| format!("native workbench event loop failed: {error}"))
}

/// Reports the supported native desktop target when no matching host adapter is compiled in.
#[cfg(not(target_os = "windows"))]
pub(crate) fn run_native_workbench(
    _settings: &WorkbenchSettings,
    _descriptor: WindowConfig,
) -> Result<(), String> {
    Err("native Kode desktop launch requires KPUI's Windows desktop host".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrome::WorkbenchLayoutTokens;

    /// Keeps the four externally specified chrome dimensions exact in logical pixels.
    #[test]
    fn default_layout_tokens_match_the_workbench_spec() {
        let tokens = WorkbenchLayoutTokens::default();
        assert_eq!(tokens.activity_bar_width, kpui::prelude::Px(44.0));
        assert_eq!(tokens.titlebar_height, kpui::prelude::Px(36.0));
        assert_eq!(tokens.tabbar_height, kpui::prelude::Px(34.0));
        assert_eq!(tokens.statusbar_height, kpui::prelude::Px(24.0));
    }

    /// Verifies the chrome builder applies each fixed token to its intended axis.
    #[test]
    fn chrome_layout_builder_uses_fixed_token_metrics() {
        let tokens = WorkbenchLayoutTokens::default();
        assert_eq!(
            tokens.activity_layout().width(),
            kpui::prelude::Sizing::Fixed(kpui::prelude::Px(44.0))
        );
        assert_eq!(
            tokens.titlebar_layout().height(),
            kpui::prelude::Sizing::Fixed(kpui::prelude::Px(36.0))
        );
        assert_eq!(
            tokens.tabbar_layout().height(),
            kpui::prelude::Sizing::Fixed(kpui::prelude::Px(34.0))
        );
        assert_eq!(
            tokens.statusbar_layout().height(),
            kpui::prelude::Sizing::Fixed(kpui::prelude::Px(24.0))
        );
    }

    /// Keeps internal diagnostics and frame-rate noise out of every default statusbar item.
    #[test]
    fn default_statusbar_contains_only_useful_work_state() {
        assert_eq!(
            chrome::DEFAULT_STATUS_ITEMS,
            ["main", "Changes 3", "Ln 28, Col 7", "UTF-8"]
        );
        assert!(chrome::DEFAULT_STATUS_ITEMS.iter().all(|item| {
            let lower = item.to_ascii_lowercase();
            !lower.contains("kui") && !lower.contains("fps") && !lower.contains("frame")
        }));
    }

    /// Builds a valid headless frame and confirms editor source is stored as real KPUI text slots.
    #[test]
    fn fixture_smoke_builds_scene_with_real_editor_text_nodes() {
        let settings = WorkbenchSettings::new()
            .with_font_size_px(14.0)
            .with_tab_spaces(4);
        let descriptor = WindowConfig::new(WINDOW_TITLE, DEFAULT_VIEWPORT);
        let summary = fixture_smoke_summary(&settings, &descriptor)
            .unwrap_or_else(|error| panic!("fixture smoke failed: {error}"));
        assert!(summary.contains("\"text_nodes\":27"));
        assert!(summary.contains("\"quads\":"));
        assert!(summary.contains(WINDOW_TITLE));
    }
}
