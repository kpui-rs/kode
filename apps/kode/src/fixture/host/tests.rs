// @author kongweiguang

//! Unit tests for `WorkbenchHost` caption exclusions, extent guards, and wake deadlines.

use super::*;

#[test]
fn topbar_exclusions_scale_and_keep_drag_gap_at_normal_width() {
    let scale =
        ScaleFactor::new(1.5).unwrap_or_else(|error| panic!("valid 1.5x scale rejected: {error}"));
    let rects = topbar_hit_test_exclusions(Size::new(Px(960.0), Px(600.0)), scale);
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].size.height.0, 60);
    assert!(rects[0].origin.x.0 + rects[0].size.width.0 < rects[1].origin.x.0);
    assert_eq!(rects[1].origin.x.0 + rects[1].size.width.0, 1440);
}

#[test]
fn topbar_exclusions_merge_cleanly_at_narrow_width() {
    let rects =
        topbar_hit_test_exclusions(Size::new(Px(320.0), Px(480.0)), ScaleFactor::STANDARD_1X);
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].size.width.0, 320);
    assert_eq!(rects[0].size.height.0, 40);
}

#[test]
fn oversized_resize_retains_last_valid_viewport_and_recovers() {
    let inner = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut host = WorkbenchHost::new(inner, WindowId::INVALID);
    let scale =
        ScaleFactor::new(2.0).unwrap_or_else(|error| panic!("valid 2x scale rejected: {error}"));
    let oversized = Size::new(Px(10_000.0), Px(600.0));
    assert!(host.handle_resize(oversized, scale).is_ok());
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
    ) -> Result<WindowId, kpui::platform::PlatformError> {
        Ok(WindowId::INVALID)
    }

    fn deadline_after(&self, delay_ms: u64) -> kpui::platform::Deadline {
        kpui::platform::Deadline::from_millis(self.origin_ms.saturating_add(delay_ms))
    }

    fn next_event(
        &mut self,
        deadline: Option<kpui::platform::Deadline>,
    ) -> Result<PlatformEvent, kpui::platform::PlatformError> {
        self.seen_deadline = deadline;
        Ok(PlatformEvent::IdleTimeout)
    }

    fn request_wakeup(&self) -> Result<(), kpui::platform::PlatformError> {
        Ok(())
    }

    fn apply(
        &mut self,
        _command: kpui::platform::PlatformCommand,
    ) -> Result<(), kpui::platform::PlatformError> {
        Ok(())
    }

    fn close_window(&mut self, _window: WindowId) -> Result<(), kpui::platform::PlatformError> {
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
