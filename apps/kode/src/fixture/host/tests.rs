// @author kongweiguang

//! Unit tests for `WorkbenchHost` declarative hit-test maps, error propagation, and wake deadlines.

use super::*;

#[test]
fn topbar_hit_test_regions_declare_drag_maximize_and_close_fitts() {
    let scale =
        ScaleFactor::new(1.5).unwrap_or_else(|error| panic!("valid 1.5x scale rejected: {error}"));
    let regions = topbar_hit_test_regions(Size::new(Px(1280.0), Px(820.0)), scale, true);
    assert!(regions.iter().any(|(_, area)| *area == WindowControlArea::Drag));
    assert!(regions.iter().any(|(_, area)| *area == WindowControlArea::Minimize));
    assert!(regions.iter().any(|(_, area)| *area == WindowControlArea::Maximize));
    let close = regions
        .iter()
        .find(|(_, area)| *area == WindowControlArea::Close)
        .map(|(r, _)| *r)
        .unwrap_or_else(|| panic!("expected Close region"));
    assert_eq!(close.origin.x.0 + close.size.width.0, 1920);
    assert_eq!(close.origin.y.0, 0);
}

#[test]
fn oversized_resize_returns_error_and_retains_last_valid_viewport() {
    let inner = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut host = WorkbenchHost::new(inner, WindowId::INVALID);
    let scale =
        ScaleFactor::new(2.0).unwrap_or_else(|error| panic!("valid 2x scale rejected: {error}"));
    let oversized = Size::new(Px(10_000.0), Px(600.0));
    let err = host.handle_resize(oversized, scale);
    assert!(matches!(
        err,
        Err(HostError::Platform(
            PlatformError::SurfaceDimensionOutOfRange { .. }
        ))
    ));
    assert_eq!(host.viewport(), Size::new(Px(1280.0), Px(720.0)));
    let recovered = Size::new(Px(960.0), Px(540.0));
    assert!(host.handle_resize(recovered, scale).is_ok());
    assert_eq!(host.viewport(), recovered);
}

#[test]
fn wake_handle_signals_immediately_from_background_thread() {
    let inner = HeadlessHost::new(Size::new(Px(800.0), Px(600.0)));
    let mut host = WorkbenchHost::new(inner, WindowId::INVALID);
    let wake = host.wake_handle();
    let handle = std::thread::Builder::new()
        .name("test-wake-producer".to_string())
        .spawn(move || wake.notify())
        .unwrap_or_else(|error| panic!("thread spawn failed: {error}"));
    handle
        .join()
        .unwrap_or_else(|_| panic!("wake thread panicked"));
    assert_eq!(
        host.next_event()
            .unwrap_or_else(|error| panic!("next_event failed: {error}")),
        Some(PlatformEvent::WakeRequested)
    );
}

#[derive(Debug)]
struct OriginClockPlatform {
    origin_ms: u64,
    seen_deadline: Option<kpui::platform::Deadline>,
}

impl PlatformHost for OriginClockPlatform {
    fn create_window(
        &mut self,
        _config: kpui::platform::WindowConfig,
    ) -> Result<WindowId, PlatformError> {
        Ok(WindowId::INVALID)
    }

    fn deadline_after(&self, delay_ms: u64) -> kpui::platform::Deadline {
        kpui::platform::Deadline::from_millis(self.origin_ms.saturating_add(delay_ms))
    }

    fn next_event(
        &mut self,
        deadline: Option<kpui::platform::Deadline>,
    ) -> Result<PlatformEvent, PlatformError> {
        self.seen_deadline = deadline;
        Ok(PlatformEvent::IdleTimeout)
    }

    fn request_wakeup(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn apply(
        &mut self,
        _command: kpui::platform::PlatformCommand,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    fn close_window(&mut self, _window: WindowId) -> Result<(), PlatformError> {
        Ok(())
    }
}

#[derive(Debug)]
struct ClockHost(OriginClockPlatform);

impl RuntimeHost for ClockHost {
    fn window_id(&self) -> Option<WindowId> {
        None
    }
    fn viewport(&self) -> Size<Px> {
        Size::new(Px(800.0), Px(600.0))
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        Some(&mut self.0)
    }
    fn handle_resize(&mut self, _: Size<Px>, _: ScaleFactor) -> Result<(), HostError> {
        Ok(())
    }
    fn handle_scale_factor_changed(&mut self, _: ScaleFactor) -> Result<(), HostError> {
        Ok(())
    }
    fn present(&mut self, _: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        Ok(None)
    }
}

impl HitTestHostExt for ClockHost {}

#[test]
fn next_event_uses_platform_deadline_after_clock_origin() {
    use kpui::platform::Deadline;

    let mut host = WorkbenchHost::new(
        ClockHost(OriginClockPlatform {
            origin_ms: 90_000,
            seen_deadline: None,
        }),
        WindowId::INVALID,
    );
    let _ = host
        .next_event()
        .unwrap_or_else(|error| panic!("next_event failed: {error}"));
    assert_eq!(
        host.inner.0.seen_deadline,
        Some(Deadline::from_millis(90_050))
    );

    let _ = host
        .next_event_with_timeout(Some(8))
        .unwrap_or_else(|error| panic!("next_event_with_timeout failed: {error}"));
    assert_eq!(
        host.inner.0.seen_deadline,
        Some(Deadline::from_millis(90_008))
    );
}

#[derive(Debug)]
struct RecordingHitTestHost {
    viewport: Size<Px>,
    scale: ScaleFactor,
    published: Vec<(Rect<DevicePx>, WindowControlArea)>,
}

impl RuntimeHost for RecordingHitTestHost {
    fn window_id(&self) -> Option<WindowId> {
        None
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        self.scale
    }
    fn handle_resize(&mut self, viewport: Size<Px>, scale: ScaleFactor) -> Result<(), HostError> {
        self.viewport = viewport;
        self.scale = scale;
        Ok(())
    }
    fn handle_scale_factor_changed(&mut self, scale: ScaleFactor) -> Result<(), HostError> {
        self.scale = scale;
        Ok(())
    }
    fn present(&mut self, _: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        Ok(None)
    }
}

impl HitTestHostExt for RecordingHitTestHost {
    fn apply_topbar_hit_test(
        &mut self,
        viewport: Size<Px>,
        scale: ScaleFactor,
        maximized: bool,
    ) {
        self.published = topbar_hit_test_regions(viewport, scale, maximized);
    }
}

#[test]
fn set_maximized_republishes_topbar_hit_test_with_live_flag() {
    let inner = RecordingHitTestHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        scale: ScaleFactor::STANDARD_1X,
        published: Vec::new(),
    };
    let mut host = WorkbenchHost::new(inner, WindowId::INVALID);
    let restored_close = host
        .inner
        .published
        .iter()
        .find(|(_, area)| *area == WindowControlArea::Close)
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("expected restored Close region"));
    let restored_right = restored_close.origin.x.0 + restored_close.size.width.0;

    host.set_maximized(true);
    let max_close = host
        .inner
        .published
        .iter()
        .find(|(_, area)| *area == WindowControlArea::Close)
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("expected maximized Close region"));
    assert_eq!(max_close.origin.x.0 + max_close.size.width.0, 1280);
    assert_eq!(max_close.origin.y.0, 0);
    assert!(max_close.origin.x.0 + max_close.size.width.0 >= restored_right);
}
