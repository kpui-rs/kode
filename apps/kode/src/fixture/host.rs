// @author kongweiguang

//! Safe `RuntimeHost` delegation for viewport sharing, hit-test exclusions, and close effects.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kpui::host::{AtlasPageUpload, HostCapabilities, HostError, RuntimeHost};
use kpui::platform::{CoalescedWaker, PlatformEvent, PlatformHost};
use kpui::prelude::{Effect, FramePlan, HeadlessHost, Px, ScaleFactor, Size, WindowId};
use kpui::text::TextBackend;
#[cfg(any(target_os = "windows", test))]
use kpui::types::{DevicePx, Point, Rect};

use crate::workbench_app::ViewportShare;
use crate::workbench_app::messages::WINDOW_CLOSE_EFFECT;

#[cfg(any(target_os = "windows", test))]
const TOPBAR_HEIGHT_PX: f32 = 40.0;
#[cfg(any(target_os = "windows", test))]
const RIGHT_CONTROLS_WIDTH_PX: f32 = 212.0;
#[cfg(any(target_os = "windows", test))]
pub(crate) const LEFT_CONTROLS_WIDE_PX: f32 = 340.0;
#[cfg(any(target_os = "windows", test))]
pub(crate) const LEFT_CONTROLS_COMPACT_PX: f32 = 216.0;
#[cfg(any(target_os = "windows", test))]
pub(crate) const COMPACT_BRANCH_THRESHOLD_PX: f32 = 640.0;
const MAX_PHYSICAL_EXTENT: f64 = 16_384.0;
const ASYNC_POLL_INTERVAL: Duration = Duration::from_millis(50);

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

/// Host extension that publishes borderless caption exclusion rects and native wake hooks.
pub(crate) trait HitTestHostExt: RuntimeHost {
    /// Updates borderless caption exclusions after viewport or DPI changes.
    fn apply_topbar_exclusions(&mut self, _viewport: Size<Px>, _scale_factor: ScaleFactor) {}

    /// Connects a platform kernel wakeup callback to `wake` when supported by the host.
    fn connect_wake_handle(&self, _wake: &AsyncWakeHandle) {}
}

impl HitTestHostExt for HeadlessHost {}

#[cfg(target_os = "windows")]
impl HitTestHostExt for kpui::host::windows::WindowsRuntimeHost {
    fn apply_topbar_exclusions(&mut self, viewport: Size<Px>, scale_factor: ScaleFactor) {
        let rects = topbar_hit_test_exclusions(viewport, scale_factor);
        let _ = self.set_hit_test_exclusions(rects);
    }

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

/// Computes left and right topbar client-control rects in physical pixels.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn topbar_hit_test_exclusions(
    viewport: Size<Px>,
    scale_factor: ScaleFactor,
) -> Vec<Rect<DevicePx>> {
    if viewport.width.0 <= 0.0 || viewport.height.0 <= 0.0 {
        return Vec::new();
    }
    let scale = scale_factor.value();
    let height = (f64::from(TOPBAR_HEIGHT_PX) * scale).round().max(1.0) as i32;
    let total_width = (f64::from(viewport.width.0) * scale).round().max(1.0) as i32;
    let left_logical = if viewport.width.0 >= COMPACT_BRANCH_THRESHOLD_PX {
        LEFT_CONTROLS_WIDE_PX
    } else {
        LEFT_CONTROLS_COMPACT_PX
    };
    let left_width = ((f64::from(left_logical) * scale).round() as i32).clamp(0, total_width);
    let right_width =
        ((f64::from(RIGHT_CONTROLS_WIDTH_PX) * scale).round() as i32).clamp(0, total_width);
    let right_x = total_width.saturating_sub(right_width);
    if left_width >= right_x {
        return vec![Rect {
            origin: Point::new(DevicePx(0), DevicePx(0)),
            size: Size::new(DevicePx(total_width), DevicePx(height)),
        }];
    }
    vec![
        Rect {
            origin: Point::new(DevicePx(0), DevicePx(0)),
            size: Size::new(DevicePx(left_width), DevicePx(height)),
        },
        Rect {
            origin: Point::new(DevicePx(right_x), DevicePx(0)),
            size: Size::new(DevicePx(right_width), DevicePx(height)),
        },
    ]
}

/// Returns whether a logical viewport at `scale_factor` fits KPUI's physical backing limit.
fn is_supported_extent(size: Size<Px>, scale_factor: ScaleFactor) -> bool {
    let scale = scale_factor.value();
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    let width_ok = size.width.0.is_finite()
        && size.width.0 >= 0.0
        && (f64::from(size.width.0) * scale).round() <= MAX_PHYSICAL_EXTENT;
    let height_ok = size.height.0.is_finite()
        && size.height.0 >= 0.0
        && (f64::from(size.height.0) * scale).round() <= MAX_PHYSICAL_EXTENT;
    width_ok && height_ok
}

/// Delegates all rendering and platform work while sharing logical viewport updates.
#[derive(Debug)]
pub(crate) struct WorkbenchHost<H: HitTestHostExt> {
    inner: H,
    viewport: ViewportShare,
    last_valid_size: Size<Px>,
    last_valid_scale: ScaleFactor,
    window_id: WindowId,
    wake: AsyncWakeHandle,
    last_async_poll: Instant,
}

impl<H: HitTestHostExt> WorkbenchHost<H> {
    /// Wraps one concrete host, captures its initial viewport, and seeds caption exclusions.
    pub(crate) fn new(mut inner: H, window_id: WindowId) -> Self {
        let initial = inner.viewport();
        let scale = inner.scale_factor();
        inner.apply_topbar_exclusions(initial, scale);
        let wake = AsyncWakeHandle::default();
        inner.connect_wake_handle(&wake);
        let now = Instant::now();
        Self {
            inner,
            viewport: ViewportShare::new(std::cell::Cell::new(initial)),
            last_valid_size: initial,
            last_valid_scale: scale,
            window_id,
            wake,
            last_async_poll: now,
        }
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

    /// Publishes resize state and recomputes borderless topbar hit-test exclusions.
    ///
    /// Unsupported extents (for example >16,384 physical pixels on multi-monitor desktops)
    /// retain the last valid rendering size so close negotiation is never bypassed.
    fn handle_resize(
        &mut self,
        size: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> Result<(), HostError> {
        if !is_supported_extent(size, scale_factor) {
            return Ok(());
        }
        if self.inner.handle_resize(size, scale_factor).is_err() {
            return Ok(());
        }
        self.last_valid_size = size;
        self.last_valid_scale = scale_factor;
        self.viewport.set(size);
        self.inner.apply_topbar_exclusions(size, scale_factor);
        Ok(())
    }

    fn handle_scale_factor_changed(&mut self, scale_factor: ScaleFactor) -> Result<(), HostError> {
        let viewport = self.last_valid_size;
        if !is_supported_extent(viewport, scale_factor) {
            return Ok(());
        }
        if self
            .inner
            .handle_scale_factor_changed(scale_factor)
            .is_err()
        {
            return Ok(());
        }
        self.last_valid_scale = scale_factor;
        self.inner.apply_topbar_exclusions(viewport, scale_factor);
        Ok(())
    }

    fn present(&mut self, plan: &FramePlan) -> Result<(), HostError> {
        self.inner.present(plan)
    }

    fn present_with_atlas(
        &mut self,
        plan: &FramePlan,
        glyph_pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        self.inner.present_with_atlas(plan, glyph_pages)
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
            self.last_async_poll = Instant::now();
            return Ok(Some(PlatformEvent::WakeRequested));
        }
        let poll_ms = ASYNC_POLL_INTERVAL.as_millis() as u64;
        let wait_ms = timeout_ms.map_or(poll_ms, |ms| ms.min(poll_ms));
        let event = if let Some(platform) = self.inner.platform_host() {
            // Compute the fallback deadline from the platform host's own monotonic clock origin
            // so late initialization never produces an expired 0ms idle busy loop.
            let deadline = platform.deadline_after(wait_ms);
            let next = platform
                .next_event(Some(deadline))
                .map_err(HostError::Platform)?;
            match next {
                PlatformEvent::Moved { .. } => {
                    self.inner
                        .apply_topbar_exclusions(self.last_valid_size, self.last_valid_scale);
                }
                PlatformEvent::Resized {
                    size, scale_factor, ..
                } if is_supported_extent(size, scale_factor) => {
                    self.inner.apply_topbar_exclusions(size, scale_factor);
                }
                PlatformEvent::ScaleFactorChanged { scale_factor, .. }
                    if is_supported_extent(self.last_valid_size, scale_factor) =>
                {
                    self.inner
                        .apply_topbar_exclusions(self.last_valid_size, scale_factor);
                }
                _ => {}
            }
            Some(next)
        } else {
            self.inner.next_event_with_timeout(Some(wait_ms))?
        };
        if let Some(ref other) = event
            && *other != PlatformEvent::IdleTimeout
        {
            return Ok(event);
        }
        if self.wake.take() {
            self.last_async_poll = Instant::now();
            return Ok(Some(PlatformEvent::WakeRequested));
        }
        if self.last_async_poll.elapsed() >= ASYNC_POLL_INTERVAL {
            self.last_async_poll = Instant::now();
            return Ok(Some(PlatformEvent::IdleTimeout));
        }
        Ok(event)
    }
}

#[cfg(test)]
mod tests;
