// @author kongweiguang

//! Safe `RuntimeHost` delegation for viewport sharing and negotiated window close effects.

use kpui::host::{AtlasPageUpload, HostCapabilities, HostError, RuntimeHost};
use kpui::platform::{PlatformEvent, PlatformHost};
use kpui::prelude::{Effect, FramePlan, Px, ScaleFactor, Size, WindowId};
use kpui::text::TextBackend;

use crate::workbench_app::ViewportShare;
use crate::workbench_app::messages::WINDOW_CLOSE_EFFECT;

/// Delegates all rendering and platform work while sharing logical viewport updates.
#[derive(Debug)]
pub(crate) struct WorkbenchHost<H: RuntimeHost> {
    inner: H,
    viewport: ViewportShare,
    window_id: WindowId,
}

impl<H: RuntimeHost> WorkbenchHost<H> {
    /// Wraps one concrete host and captures its initial logical viewport.
    pub(crate) fn new(inner: H, window_id: WindowId) -> Self {
        let initial = inner.viewport();
        Self {
            inner,
            viewport: ViewportShare::new(std::cell::Cell::new(initial)),
            window_id,
        }
    }

    /// Returns the shared cell consumed by `WorkbenchApp::emit`.
    pub(crate) fn viewport_share(&self) -> ViewportShare {
        std::rc::Rc::clone(&self.viewport)
    }
}

impl<H: RuntimeHost> RuntimeHost for WorkbenchHost<H> {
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

    /// Publishes resize state before delegating the concrete host update.
    fn handle_resize(
        &mut self,
        size: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> Result<(), HostError> {
        self.inner.handle_resize(size, scale_factor)?;
        self.viewport.set(size);
        Ok(())
    }

    fn handle_scale_factor_changed(&mut self, scale_factor: ScaleFactor) -> Result<(), HostError> {
        self.inner.handle_scale_factor_changed(scale_factor)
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
        self.inner.next_event()
    }
}
