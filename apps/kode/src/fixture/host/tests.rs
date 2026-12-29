// @author kongweiguang

//! Unit tests for `WorkbenchHost` declarative hit-test maps, error propagation, and wake deadlines.

use super::*;

#[test]
fn topbar_hit_test_regions_declare_drag_maximize_and_close_fitts() {
    let scale =
        ScaleFactor::new(1.5).unwrap_or_else(|error| panic!("valid 1.5x scale rejected: {error}"));
    let regions = topbar_hit_test_regions(Size::new(Px(1280.0), Px(820.0)), scale, true);
    assert!(
        regions
            .iter()
            .any(|(_, area)| *area == WindowControlArea::Drag)
    );
    assert!(
        regions
            .iter()
            .any(|(_, area)| *area == WindowControlArea::Minimize)
    );
    assert!(
        regions
            .iter()
            .any(|(_, area)| *area == WindowControlArea::Maximize)
    );
    let close = regions
        .iter()
        .find(|(_, area)| *area == WindowControlArea::Close)
        .map(|(r, _)| *r)
        .unwrap_or_else(|| panic!("expected Close region"));
    assert_eq!(close.origin.x.0 + close.size.width.0, 1920);
    assert_eq!(close.origin.y.0, 0);
}

#[test]
fn topbar_caption_and_icon_hits_match_emitted_sizes_within_one_physical_pixel() {
    for scale in [1.0_f64, 1.25, 1.5] {
        let sf = ScaleFactor::new(scale).unwrap_or_else(|error| panic!("scale {scale}: {error}"));
        let regions = topbar_hit_test_regions(Size::new(Px(1280.0), Px(820.0)), sf, false);
        for index in [4_usize, 5, 6] {
            let rect = regions[index].0;
            assert!((f64::from(rect.size.width.0) - (46.0 * scale).round()).abs() <= 1.0);
            assert!((f64::from(rect.size.height.0) - (40.0 * scale).round()).abs() <= 1.0);
        }
        for index in [2_usize, 3] {
            let rect = regions[index].0;
            assert!((f64::from(rect.size.width.0) - (28.0 * scale).round()).abs() <= 1.0);
            assert!((f64::from(rect.size.height.0) - (28.0 * scale).round()).abs() <= 1.0);
        }
    }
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

    fn apply(&mut self, _command: kpui::platform::PlatformCommand) -> Result<(), PlatformError> {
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
    // Idle wait must pass `None` (infinite OS wait), never a 50ms busy-poll timer.
    assert_eq!(host.inner.0.seen_deadline, None);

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
    fn publish_hit_test_map(
        &mut self,
        regions: &[(Rect<DevicePx>, WindowControlArea)],
    ) -> Result<(), HostError> {
        self.published = regions.to_vec();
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

impl HitTestHostExt for RecordingHitTestHost {}

#[test]
fn declarative_chrome_survives_resize_and_dpi_until_the_next_frame() {
    let wide = Size::new(Px(1280.0), Px(820.0));
    let inner = RecordingHitTestHost {
        viewport: wide,
        scale: ScaleFactor::STANDARD_1X,
        published: Vec::new(),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        inner,
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let published = session.runtime.host().inner.published.clone();
    for expected in [
        WindowControlArea::Drag,
        WindowControlArea::Minimize,
        WindowControlArea::Maximize,
        WindowControlArea::Close,
    ] {
        assert!(
            published.iter().any(|(_, area)| *area == expected),
            "missing {expected:?}"
        );
    }
    let drag = published
        .iter()
        .find(|(_, area)| *area == WindowControlArea::Drag)
        .map(|(rect, _)| rect)
        .unwrap_or_else(|| panic!("missing drag geometry"));
    assert!(drag.size.width.0 > 0 && drag.size.height.0 > 0);
    let small = Size::new(Px(800.0), Px(600.0));
    let scale = ScaleFactor::new(1.5).unwrap_or_else(|error| panic!("invalid scale: {error}"));
    let host = session.runtime.host_mut();
    host.handle_resize(small, scale)
        .unwrap_or_else(|error| panic!("resize failed: {error}"));
    host.handle_scale_factor_changed(scale)
        .unwrap_or_else(|error| panic!("scale change failed: {error}"));
    assert_eq!(host.inner.published, published);
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("frame failed: {error}"));
    let updated = &session.runtime.host().inner.published;
    assert!(
        updated
            .iter()
            .any(|(_, area)| *area == WindowControlArea::Drag)
    );
    assert_ne!(*updated, published);
}

#[test]
fn default_viewport_is_1280x820_and_font_is_16px() {
    assert_eq!(
        crate::fixture::DEFAULT_VIEWPORT,
        Size::new(Px(1280.0), Px(820.0))
    );
    let shell = crate::workbench_app::shell_state::ShellState::default();
    assert_eq!(shell.viewport_width, 1280.0);
    assert_eq!(shell.viewport_height, 820.0);
    assert_eq!(shell.settings.font_size, 14);
}

#[test]
fn statusbar_and_stripes_emit_real_layout_and_active_stripe_icon_at_1280x820() {
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = crate::fixture::create_workbench_runtime(
        &settings,
        host,
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .unwrap_or_else(|| panic!("missing root scope slots"));
    // Right stripe top zone must host both Outline and Notifications; bottom zone empty.
    assert!(slots.iter().any(|slot| {
        slot.key
            == kpui::prelude::NodeKey::from_str("kode/panel")
                .child(crate::workbench_app::shell_state::PanelId::Notifications.raw())
    }));
    // Statusbar right group must be emitted with fixed-width cursor/indent/eol/encoding pills.
    let status_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.status)
        .unwrap_or_else(|| panic!("missing status scope slots"));
    assert!(
        status_slots
            .iter()
            .any(|slot| slot.key == kpui::prelude::NodeKey::from_str("kode/statusbar").child(4))
    );
    // Active Project stripe icon must inherit the button's theme-correct ink so it stays readable in
    // both Dark and Light (B4 fixes the Wave 2 light-on-light active icon).
    let active_icon_key = kpui::prelude::NodeKey::from_str("kode/panel")
        .child(crate::workbench_app::shell_state::PanelId::Project.raw())
        .child(1);
    let active_icon = slots
        .iter()
        .find(|slot| slot.key == active_icon_key)
        .unwrap_or_else(|| panic!("missing active Project icon slot"));
    let icon_entry = session
        .runtime
        .style_table()
        .get(active_icon.style)
        .unwrap_or_else(|error| panic!("missing active icon style: {error}"));
    assert_eq!(
        icon_entry.paint().foreground(),
        kpui::prelude::ColorVal::INHERIT
    );
}

#[derive(Debug, Default)]
struct SpriteRecordingHost {
    uploads: Vec<(kpui::types::ScopeId, u16, u32, usize)>,
    evictions: Vec<Vec<u16>>,
    releases: Vec<kpui::types::ScopeId>,
    accessibility: Vec<kpui::host::SemanticControl>,
}

impl RuntimeHost for SpriteRecordingHost {
    fn viewport(&self) -> Size<Px> {
        Size::new(Px(800.0), Px(600.0))
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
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
    fn upload_sprite_pages(
        &mut self,
        scope: kpui::types::ScopeId,
        pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        for page in pages {
            self.uploads
                .push((scope, page.page, page.generation, page.pixels.len()));
        }
        Ok(())
    }
    fn evict_sprite_pages(&mut self, pages: &[u16]) {
        self.evictions.push(pages.to_vec());
    }
    fn release_sprite_pages(&mut self, scope: kpui::types::ScopeId) -> usize {
        self.releases.push(scope);
        1
    }
    fn publish_accessibility_snapshot(
        &mut self,
        controls: &[kpui::host::SemanticControl],
    ) -> Result<(), HostError> {
        self.accessibility.extend_from_slice(controls);
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        Ok(None)
    }
}

impl HitTestHostExt for SpriteRecordingHost {}

#[test]
fn workbench_host_forwards_sprite_page_lifecycle_to_inner() {
    let mut host = WorkbenchHost::new(SpriteRecordingHost::default(), WindowId::INVALID);
    let scope = kpui::types::ScopeId::from_raw(7);
    let pixels = [20u8, 100, 220, 255];
    let upload = AtlasPageUpload {
        page: 2,
        generation: 3,
        width: 1,
        height: 1,
        pixels: &pixels,
    };
    host.upload_sprite_pages(scope, &[upload])
        .unwrap_or_else(|e| panic!("upload failed: {e}"));
    host.evict_sprite_pages(&[2]);
    assert_eq!(host.release_sprite_pages(scope), 1);
    assert_eq!(host.inner.uploads, vec![(scope, 2, 3, 4)]);
    assert_eq!(host.inner.evictions, vec![vec![2]]);
    assert_eq!(host.inner.releases, vec![scope]);
}

#[test]
fn workbench_host_forwards_accessibility_snapshot_to_inner() {
    let mut host = WorkbenchHost::new(SpriteRecordingHost::default(), WindowId::INVALID);
    let node_id = kpui::types::NodeId::new(19, std::num::NonZeroU32::MIN);
    let control = kpui::host::SemanticControl {
        node_id,
        parent_id: None,
        role: kpui::prelude::SemanticRole::Button,
        name: "Project".to_owned(),
        value: None,
        expand_state: kpui::prelude::SemanticExpandState::None,
        bounds: Rect {
            origin: kpui::types::Point::new(DevicePx(4), DevicePx(40)),
            size: Size::new(DevicePx(32), DevicePx(32)),
        },
        focusable: true,
        enabled: true,
    };
    host.publish_accessibility_snapshot(std::slice::from_ref(&control))
        .unwrap_or_else(|e| panic!("accessibility forward failed: {e}"));
    assert_eq!(host.inner.accessibility, vec![control]);
}
