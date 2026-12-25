// @author kongweiguang
#![deny(unsafe_code)]

//! Real Kode workbench 4K@150% DPI CPU raster benchmark (`--bench-backend`).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use kpui::host::{AtlasPageUpload, HostCapabilities, HostError, RuntimeHost};
use kpui::prelude::{FramePlan, HeadlessHost, Px, ScaleFactor, Size, WindowConfig, WindowId};
use kpui::renderer_cpu::{
    CpuTileRenderer, ScalarGlyphPage, ScalarReferenceResources, ScalarSpritePage,
};
use kpui::text::TextBackend;
use kpui::types::ScopeId;

use super::create_workbench_runtime;
use super::host::HitTestHostExt;
use kode_core::WorkbenchSettings;

use crate::workbench_app::chrome::tokens::{BENCH_LOGICAL_H, BENCH_LOGICAL_W};
const BENCH_SCALE: f64 = 1.5;

#[derive(Clone, Debug)]
struct OwnedPage {
    page: u16,
    generation: u32,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[derive(Debug, Default)]
struct CapturedAtlas {
    glyph_pages: Vec<OwnedPage>,
    sprite_pages: Vec<OwnedPage>,
}

/// Captures real glyph and RGBA8 sprite pages pushed by `AppRuntime` for offline 4K CPU timing.
#[derive(Debug)]
struct BenchCaptureHost {
    headless: HeadlessHost,
    atlas: Rc<RefCell<CapturedAtlas>>,
    #[cfg(target_os = "windows")]
    text: kpui::text_windows::DirectWriteBackend,
}

impl BenchCaptureHost {
    fn new(size: Size<Px>, scale: ScaleFactor, atlas: Rc<RefCell<CapturedAtlas>>) -> Self {
        Self {
            headless: HeadlessHost::new(size).with_scale_factor(scale),
            atlas,
            #[cfg(target_os = "windows")]
            text: kpui::text_windows::DirectWriteBackend::default(),
        }
    }

    fn store_pages(target: &mut Vec<OwnedPage>, pages: &[AtlasPageUpload<'_>]) {
        for page in pages {
            if page.generation == 0 || page.pixels.is_empty() {
                continue;
            }
            if let Some(slot) = target.iter_mut().find(|p| p.page == page.page) {
                if slot.generation >= page.generation {
                    continue;
                }
                slot.generation = page.generation;
                slot.width = page.width;
                slot.height = page.height;
                slot.pixels.clear();
                slot.pixels.extend_from_slice(page.pixels);
            } else {
                target.push(OwnedPage {
                    page: page.page,
                    generation: page.generation,
                    width: page.width,
                    height: page.height,
                    pixels: page.pixels.to_vec(),
                });
            }
        }
    }
}

impl HitTestHostExt for BenchCaptureHost {}

impl RuntimeHost for BenchCaptureHost {
    fn viewport(&self) -> Size<Px> {
        self.headless.viewport()
    }

    fn scale_factor(&self) -> ScaleFactor {
        self.headless.scale_factor()
    }

    fn text_backend(&self) -> Option<&dyn TextBackend> {
        #[cfg(target_os = "windows")]
        {
            Some(&self.text)
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    fn present_with_atlas(
        &mut self,
        _plan: &FramePlan,
        glyph_pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        if let Ok(mut atlas) = self.atlas.try_borrow_mut() {
            Self::store_pages(&mut atlas.glyph_pages, glyph_pages);
        }
        Ok(())
    }

    fn upload_sprite_pages(
        &mut self,
        _scope: ScopeId,
        pages: &[AtlasPageUpload<'_>],
    ) -> Result<(), HostError> {
        if let Ok(mut atlas) = self.atlas.try_borrow_mut() {
            Self::store_pages(&mut atlas.sprite_pages, pages);
        }
        Ok(())
    }

    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            platform_events: false,
            text_shaping: cfg!(target_os = "windows"),
            frame_presentation: true,
        }
    }
}

/// Renders a real Kode workbench frame at `3840x2160` (`2560x1440 @ 1.5x`) via `CpuTileRenderer`
/// and reports separate full-frame and incremental scroll-frame timings in milliseconds.
pub(crate) fn bench_cpu_4k_summary(
    settings: &WorkbenchSettings,
    _descriptor: &WindowConfig,
    root: impl AsRef<Path>,
) -> Result<String, String> {
    let logical = Size::new(Px(BENCH_LOGICAL_W), Px(BENCH_LOGICAL_H));
    let scale = ScaleFactor::new(BENCH_SCALE)
        .map_err(|error| format!("invalid benchmark scale factor: {error}"))?;
    let phys_w = (f64::from(BENCH_LOGICAL_W) * BENCH_SCALE).round() as u32;
    let phys_h = (f64::from(BENCH_LOGICAL_H) * BENCH_SCALE).round() as u32;
    let atlas = Rc::new(RefCell::new(CapturedAtlas::default()));
    let host = BenchCaptureHost::new(logical, scale, Rc::clone(&atlas));
    let mut session = create_workbench_runtime(settings, host, root, WindowId::INVALID)
        .map_err(|error| format!("bench runtime init failed: {error}"))?;
    session
        .runtime
        .rebuild_frame()
        .map_err(|error| format!("bench frame build failed: {error}"))?;

    let plan = session.runtime.frame_plan().clone();
    let captured = atlas.borrow();
    let mut glyph_views = Vec::with_capacity(captured.glyph_pages.len());
    for page in &captured.glyph_pages {
        glyph_views.push(
            ScalarGlyphPage::new(
                page.page,
                page.generation,
                page.width,
                page.height,
                &page.pixels,
            )
            .map_err(|error| format!("glyph page view failed: {error}"))?,
        );
    }
    let mut sprite_views = Vec::with_capacity(captured.sprite_pages.len());
    for page in &captured.sprite_pages {
        sprite_views.push(
            ScalarSpritePage::new(
                page.page,
                page.generation,
                page.width,
                page.height,
                &page.pixels,
            )
            .map_err(|error| format!("sprite page view failed: {error}"))?,
        );
    }
    let resources = ScalarReferenceResources::new()
        .with_glyph_pages(&glyph_views)
        .with_sprite_pages(&sprite_views);
    let mut renderer = CpuTileRenderer::new(phys_w, phys_h, plan.clear_color())
        .map_err(|error| format!("cpu renderer init failed: {error}"))?; // I18N-ALLOW: CLI benchmark stderr error

    let full_start = Instant::now();
    renderer
        .render_frame(&plan, &resources)
        .map_err(|error| format!("cpu full 4K render failed: {error}"))?; // I18N-ALLOW: CLI benchmark stderr error
    let full_ms = full_start.elapsed().as_secs_f64() * 1000.0;
    let full_dirty_tiles = renderer.last_dirty_tile_count();

    let scroll_start = Instant::now();
    renderer
        .render_with_scroll_delta(&plan, &resources, 0, -24)
        .map_err(|error| format!("cpu incremental 4K render failed: {error}"))?; // I18N-ALLOW: CLI benchmark stderr error
    let scroll_ms = scroll_start.elapsed().as_secs_f64() * 1000.0;
    let scroll_dirty_tiles = renderer.last_dirty_tile_count();

    Ok(format!(
        "{{\"mode\":\"bench-backend\",\"backend\":\"cpu\",\"physical_px\":[{phys_w},{phys_h}],\"scale\":{BENCH_SCALE:.2},\"full_ms\":{full_ms:.2},\"scroll_ms\":{scroll_ms:.2},\"full_dirty_tiles\":{full_dirty_tiles},\"scroll_dirty_tiles\":{scroll_dirty_tiles},\"quads\":{},\"glyph_pages\":{},\"sprite_pages\":{}}}",
        plan.quads().len(),
        glyph_views.len(),
        sprite_views.len(),
    ))
}
