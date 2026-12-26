// @author kongweiguang

//! Safe `RuntimeHost` delegation for viewport sharing, declarative hit-test maps, and close effects.

use std::sync::Arc;

use kpui::host::{
    ActiveRenderBackend, AtlasPageUpload, HostCapabilities, HostError, RenderBackendPreference,
    RuntimeHost,
};
use kpui::platform::{CoalescedWaker, PlatformError, PlatformEvent, PlatformEventPump, PlatformHost};
use kpui::prelude::{Effect, FramePlan, HeadlessHost, Px, ScaleFactor, Size, WindowId};
use kpui::text::TextBackend;
use kpui::types::{DevicePx, Rect, WindowControlArea};

use crate::workbench_app::ViewportShare;
use crate::workbench_app::messages::WINDOW_CLOSE_EFFECT;

const MAX_PHYSICAL_EXTENT: f64 = 16_384.0;

type NativeWakeFn = Box<dyn Fn() + Send + Sync>;

/// Thread-safe coalesced completion wakeup shared between background services and `WorkbenchHost`.
#[derive(Clone, Default)]
pub(crate) struct AsyncWakeHandle {
    waker: Arc<CoalescedWaker>,
    native_wake: Arc<std::sync::OnceLock<NativeWakeFn>>,
}

impl std::fmt::Debug for AsyncWakeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncWakeHandle")
            .field("waker", &self.waker)
            .field("has_native_wake", &self.native_wake.get().is_some())
            .finish()
    }
}

impl AsyncWakeHandle {
    /// Attaches a platform kernel wakeup callback so background signals interrupt idle waits.
    #[cfg(target_os = "windows")]
    pub(crate) fn attach_native_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.native_wake.set(Box::new(wake));
    }

    /// Arms a single coalesced wakeup event and signals any attached native kernel wake handle.
    pub(crate) fn notify(&self) {
        let _ = self.waker.request_wake();
        if let Some(wake) = self.native_wake.get() {
            wake();
        }
    }

    /// Consumes a pending coalesced wakeup latch if one was signaled.
    pub(crate) fn take(&self) -> bool {
        self.waker.take_wake()
    }
}

/// Host extension for connecting native wake hooks.
pub(crate) trait HitTestHostExt: RuntimeHost {
    /// Connects a platform kernel wakeup callback to `wake` when supported by the host.
    fn connect_wake_handle(&self, _wake: &AsyncWakeHandle) {}
}

impl HitTestHostExt for HeadlessHost {}

#[cfg(target_os = "windows")]
impl HitTestHostExt for kpui::host::windows::WindowsRuntimeHost {
    fn connect_wake_handle(&self, wake: &AsyncWakeHandle) {
        if let Ok(handle) = self.wake_handle() {
            wake.attach_native_wake(move || {
                let _ = handle.wake();
            });
        }
    }
}

#[cfg(target_os = "macos")]
impl HitTestHostExt for kpui::host::macos::MacosRuntimeHost {}

#[cfg(target_os = "linux")]
impl HitTestHostExt for kpui::host::linux::LinuxRuntimeHost {}

/// Computes Z-ordered client-relative `WindowControlArea` regions directly from topbar metrics.
#[cfg(test)]
pub(crate) fn topbar_hit_test_regions(
    viewport: Size<Px>,
    scale_factor: ScaleFactor,
    maximized: bool,
) -> Vec<(Rect<DevicePx>, WindowControlArea)> {
    crate::workbench_app::geometry::topbar_control_hit_regions(viewport, scale_factor, maximized)
}

/// Validates that a logical viewport at `scale_factor` fits KPUI's physical backing limit.
fn validate_extent(size: Size<Px>, scale_factor: ScaleFactor) -> Result<(), HostError> {
    let scale = scale_factor.value();
    if !scale.is_finite() || scale <= 0.0 || !size.width.0.is_finite() || !size.height.0.is_finite()
        || size.width.0 < 0.0 || size.height.0 < 0.0
    {
        return Err(HostError::Platform(PlatformError::InvalidWindowConfig));
    }
    let width = (f64::from(size.width.0) * scale).round();
    let height = (f64::from(size.height.0) * scale).round();
    if width > MAX_PHYSICAL_EXTENT || height > MAX_PHYSICAL_EXTENT {
        return Err(HostError::Platform(
            PlatformError::SurfaceDimensionOutOfRange {
                width: width.min(f64::from(u32::MAX)) as u32,
                height: height.min(f64::from(u32::MAX)) as u32,
            },
        ));
    }
    Ok(())
}

pub(crate) use super::backend_bridge::BackendBridge;

/// Delegates all rendering and platform work while sharing logical viewport updates.
#[derive(Debug)]
pub(crate) struct WorkbenchHost<H: HitTestHostExt> {
    inner: H,
    viewport: ViewportShare,
    last_valid_size: Size<Px>,
    window_id: WindowId,
    wake: AsyncWakeHandle,
    backend: BackendBridge,
    last_backend_pref: Option<RenderBackendPreference>,
}

impl<H: HitTestHostExt> WorkbenchHost<H> {
    /// Wraps a host and shares its viewport without publishing uncommitted chrome geometry.
    pub(crate) fn new(inner: H, window_id: WindowId) -> Self {
        let initial = inner.viewport();
        let wake = AsyncWakeHandle::default();
        inner.connect_wake_handle(&wake);
        Self {
            inner,
            viewport: ViewportShare::new(std::cell::Cell::new(initial)),
            last_valid_size: initial,
            window_id,
            wake,
            backend: BackendBridge::default(),
            last_backend_pref: None,
        }
    }

    /// Seeds the initial backend preference so startup does not trigger a redundant hot-switch.
    pub(crate) fn with_backend_preference(mut self, pref: RenderBackendPreference) -> Self {
        self.backend.set_desired(pref);
        self.last_backend_pref = Some(pref);
        self
    }

    /// Returns a cloneable bridge sharing backend switch requests and fallback notices.
    pub(crate) fn backend_bridge(&self) -> BackendBridge {
        self.backend.clone()
    }

    /// Returns a cloneable coalesced wakeup handle for background workers.
    pub(crate) fn wake_handle(&self) -> AsyncWakeHandle {
        self.wake.clone()
    }

    /// Returns the shared cell consumed by `WorkbenchApp::emit`.
    pub(crate) fn viewport_share(&self) -> ViewportShare {
        std::rc::Rc::clone(&self.viewport)
    }

    /// Returns the current cached logical viewport.
    pub(crate) fn viewport(&self) -> Size<Px> {
        self.viewport.get()
    }
}

impl<H: HitTestHostExt> RuntimeHost for WorkbenchHost<H> {
    fn window_id(&self) -> Option<WindowId> {
        self.inner.window_id()
    }

    /// Returns and publishes the latest logical viewport before layout.
    fn viewport(&self) -> Size<Px> {
        let viewport = self.inner.viewport();
        self.viewport.set(viewport);
        viewport
    }

    fn scale_factor(&self) -> ScaleFactor {
        self.inner.scale_factor()
    }

    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        self.inner.platform_host()
    }

    fn text_backend(&self) -> Option<&dyn TextBackend> {
        self.inner.text_backend()
    }

    fn event_pump(&self) -> Option<Box<dyn PlatformEventPump>> {
        self.inner.event_pump()
    }

    fn refresh_after_event(&mut self, event: &PlatformEvent) -> Result<(), HostError> {
        match event {
            PlatformEvent::Resized {
                size, scale_factor, ..
            } if validate_extent(*size, *scale_factor).is_ok() => {
                self.last_valid_size = *size;
                self.viewport.set(*size);
            }
            _ => {}
        }
        self.inner.refresh_after_event(event)
    }

    /// Validates and forwards resize state, surfacing errors instead of swallowing them.
    fn handle_resize(
        &mut self,
        size: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> Result<(), HostError> {
        validate_extent(size, scale_factor)?;
        self.inner.handle_resize(size, scale_factor)?;
        self.last_valid_size = size;
        self.viewport.set(size);
        Ok(())
    }

    /// Validates and forwards DPI scale changes, surfacing errors instead of swallowing them.
    fn handle_scale_factor_changed(&mut self, scale_factor: ScaleFactor) -> Result<(), HostError> {
        let viewport = self.last_valid_size;
        validate_extent(viewport, scale_factor)?;
        self.inner.handle_scale_factor_changed(scale_factor)?;
        Ok(())
    }

    fn publish_hit_test_map(
        &mut self,
        regions: &[(Rect<DevicePx>, WindowControlArea)],
    ) -> Result<(), HostError> {
        self.inner.publish_hit_test_map(regions)
    }

    /// Restores the host's previous committed map, including its initial default policy.
    fn restore_hit_test_map(
        &mut self,
        regions: Option<&[(Rect<DevicePx>, WindowControlArea)]>,
    ) -> Result<(), HostError> {
        self.inner.restore_hit_test_map(regions)
    }

    /// Forwards runtime diagnostics without routing them through the effect queue.
    fn on_runtime_error(&mut self, record: &kpui::runtime::RuntimeErrorRecord) {
        self.inner.on_runtime_error(record);
    }

    /// Preserves the inner host's deferred effect eviction handling.
    fn on_effect_dropped(&mut self, dropped: kpui::kernel::EffectDropped) {
        self.inner.on_effect_dropped(dropped);
    }

    /// Forwards committed interactive controls to the inner native UIA bridge.
    fn publish_accessibility_snapshot(
        &mut self,
        controls: &[kpui::host::SemanticControl],
    ) -> Result<(), HostError> {
        self.inner.publish_accessibility_snapshot(controls)
    }

    fn present(&mut self, plan: &FramePlan) -> Result<(), HostError> {
        self.inner.present(plan)
    }

    fn present_with_atlas(
        &mut self,
        plan: &FramePlan,
        glyph_pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        let desired = self.backend.desired();
        if self.inner.active_render_backend().is_some()
            && self.last_backend_pref != Some(desired)
        {
            let started = std::time::Instant::now();
            match self.inner.set_render_backend(desired) {
                Ok(active) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    self.last_backend_pref = Some(desired);
                    if let Some(new_win) = self.inner.window_id() {
                        self.window_id = new_win;
                    }
                    let label = match active {
                        ActiveRenderBackend::Gpu => "GPU",
                        ActiveRenderBackend::Cpu => "CPU",
                        _ => "Unknown",
                    };
                    let ms_str = format!("{ms:.1}");
                    self.wake.notify();
                    self.backend.set_notice(kode_core::i18n::t_args(
                        "common-backend-switched",
                        &[
                            ("label", kode_core::i18n::ArgValue::Str(label)),
                            ("ms", kode_core::i18n::ArgValue::Str(&ms_str)),
                        ],
                    ));
                }
                Err(error) => {
                    self.last_backend_pref = Some(desired);
                    let err_str = error.to_string();
                    self.wake.notify();
                    self.backend.set_notice(kode_core::i18n::t_args(
                        "common-backend-switch-failed",
                        &[("err", kode_core::i18n::ArgValue::Str(&err_str))],
                    ));
                }
            }
        }
        let result = self.inner.present_with_atlas(plan, glyph_pages);
        if let Some(reason) = self.inner.take_backend_fallback_notice() {
            self.wake.notify();
            self.backend.set_notice(kode_core::i18n::t_args(
                "common-backend-fallback-cpu",
                &[("reason", kode_core::i18n::ArgValue::Str(reason))],
            ));
        }
        result
    }

    fn active_render_backend(&self) -> Option<ActiveRenderBackend> {
        self.inner.active_render_backend()
    }

    fn set_render_backend(
        &mut self,
        preference: RenderBackendPreference,
    ) -> Result<ActiveRenderBackend, HostError> {
        let active = self.inner.set_render_backend(preference)?;
        self.last_backend_pref = Some(preference);
        self.backend.set_desired(preference);
        if let Some(new_win) = self.inner.window_id() {
            self.window_id = new_win;
        }
        Ok(active)
    }

    fn take_backend_fallback_notice(&mut self) -> Option<&'static str> {
        self.inner.take_backend_fallback_notice()
    }

    fn upload_sprite_pages(
        &mut self,
        scope: kpui::types::ScopeId,
        pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        self.inner.upload_sprite_pages(scope, pages)
    }

    fn evict_sprite_pages(&mut self, pages: &[u16]) {
        self.inner.evict_sprite_pages(pages);
    }

    fn release_sprite_pages(&mut self, scope: kpui::types::ScopeId) -> usize {
        self.inner.release_sprite_pages(scope)
    }

    /// Consumes only a validated close effect; all other effects retain their original owner.
    fn handle_effect(&mut self, effect: Effect) -> Result<(), HostError> {
        if effect.tag() == WINDOW_CLOSE_EFFECT {
            if !self.window_id.is_defined() || effect.payload() != self.window_id.raw() {
                return Err(HostError::UnhandledEffect);
            }
            let platform = self
                .inner
                .platform_host()
                .ok_or(HostError::UnhandledEffect)?;
            return platform
                .close_window(WindowId::from_raw(effect.payload()))
                .map_err(HostError::Platform);
        }
        self.inner.handle_effect(effect)
    }

    fn capabilities(&self) -> HostCapabilities {
        self.inner.capabilities()
    }

    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        self.next_event_with_timeout(None)
    }

    fn next_event_with_timeout(
        &mut self,
        timeout_ms: Option<u64>,
    ) -> Result<Option<PlatformEvent>, HostError> {
        if self.wake.take() {
            return Ok(Some(PlatformEvent::WakeRequested));
        }
        // Block indefinitely when no caller supplied a deadline; background completions signal
        // the attached kernel wake handle via `AsyncWakeHandle::notify`.
        let event = if let Some(platform) = self.inner.platform_host() {
            let deadline = timeout_ms.map(|ms| platform.deadline_after(ms));
            let next = platform
                .next_event(deadline)
                .map_err(HostError::Platform)?;
            self.refresh_after_event(&next)?;
            Some(next)
        } else {
            self.inner.next_event_with_timeout(timeout_ms)?
        };
        if self.wake.take() {
            return Ok(Some(PlatformEvent::WakeRequested));
        }
        Ok(event)
    }
}

#[cfg(test)]
mod tests;
