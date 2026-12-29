// @author kongweiguang
#![deny(unsafe_code)]

//! Product-level headless harness for F1 single-editor verification.
//!
//! Drives the live `AppRuntime<WorkbenchApp, WorkbenchHost<ShapedQueueHost>>` event loop with
//! temp project files, deterministic cell-width shaped text metrics, and genuine `PlatformEvent`s,
//! exposing committed UI text, visual row keys, buffer state, and saved on-disk file content.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, CloseDecision, EventCtx, FramePlan, Px,
    ScaleFactor, Size, Slot, SlotWriter, ValueState, WindowId,
};
use kpui::text::{
    GlyphBitmap, GlyphRasterRequest, LineMetrics, ParagraphLayout, ParagraphLayoutParts,
    ParagraphMetrics, ParagraphRequest, PositionedGlyph, PositionedGlyphRun, TextBackend,
    TextError, TextProfile, TextRange,
};
use kpui::types::{GlyphCacheId, Rect, ScopeId, Size as KpuiSize};

use crate::fixture::host::{HitTestHostExt, WorkbenchHost};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{
    ALL_REGION_TOPICS, REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT,
    REGION_ROOT, REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes, TOPIC_ALL,
};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

pub(super) const CELL_W: f32 = 8.0;
pub(super) const ROW_H: f32 = 20.0;
pub(super) const MOD_SHIFT: u16 = 1;
pub(super) const MOD_CONTROL: u16 = 2;
pub(super) const VK_SHIFT: u32 = 0x10;
pub(super) const VK_BACK: u32 = 0x08;
pub(super) const VK_S: u32 = 0x53;

static NEXT_F1_DIR: AtomicU64 = AtomicU64::new(1);

/// Temp workspace directory owning real source files for product-level editor tests.
pub(super) struct TempProject {
    pub(super) dir: PathBuf,
}

impl TempProject {
    pub(super) fn new(label: &str, main_content: &str) -> Self {
        let seq = NEXT_F1_DIR.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-f1-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(dir.join("src/main.rs"), main_content)
            .unwrap_or_else(|e| panic!("write main.rs failed: {e}"));
        Self { dir }
    }

    pub(super) fn read_saved(&self, rel: &str) -> String {
        fs::read_to_string(self.dir.join(rel))
            .unwrap_or_else(|e| panic!("read saved {rel} failed: {e}"))
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Constructs a real `PlatformEvent::KeyInput` key-down event.
pub(super) fn key_down(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

/// Constructs a real `PlatformEvent::KeyInput` key-up event.
pub(super) fn key_up(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: false,
        modifiers,
    }
}

/// Returns all committed text strings emitted inside `REGION_EDITOR`.
pub(super) fn editor_texts_for<A: Application>(
    rt: &AppRuntime<A, WorkbenchHost<ShapedQueueHost>>,
    editor_scope: ScopeId,
) -> Vec<String> {
    let Some(slots) = rt.kernel().committed_scope_slots(editor_scope) else {
        return Vec::new();
    };
    slots
        .iter()
        .filter_map(|slot| {
            rt.kernel()
                .committed_text(editor_scope, slot)
                .map(str::to_string)
        })
        .collect()
}

/// Returns all committed slots emitted inside `REGION_EDITOR`.
pub(super) fn editor_slots_for<A: Application>(
    rt: &AppRuntime<A, WorkbenchHost<ShapedQueueHost>>,
    editor_scope: ScopeId,
) -> Vec<Slot> {
    rt.kernel()
        .committed_scope_slots(editor_scope)
        .map_or_else(Vec::new, |slots| slots.to_vec())
}

/// Reads the live active buffer text without mutating UI state.
pub(super) fn buffer_text(controller: &Rc<RefCell<KodeWorkbench>>) -> String {
    controller
        .borrow()
        .active_tab()
        .and_then(|tab| tab.buffer().read_text().ok())
        .unwrap_or_default()
}

/// Polls background analysis until folding regions publish for the active document.
pub(super) fn wait_for_folds(controller: &Rc<RefCell<KodeWorkbench>>) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let count = {
            let mut wb = controller.borrow_mut();
            let _ = wb.poll_async_services();
            wb.editor_composition().folding().regions().len()
        };
        if count > 0 || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) type LiveRuntimeHandle = (
    AppRuntime<EventApp, WorkbenchHost<ShapedQueueHost>>,
    Rc<RefCell<VecDeque<PlatformEvent>>>,
    Rc<RefCell<KodeWorkbench>>,
    RegionScopes,
);

/// Builds a live headless `AppRuntime` backed by `ShapedQueueHost` and eight bound scopes.
pub(super) fn open_live_runtime(
    project: &TempProject,
    width: f32,
    height: f32,
) -> LiveRuntimeHandle {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&project.dir).unwrap_or_else(|e| panic!("wb init failed: {e}")),
    ));
    controller
        .borrow_mut()
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open main.rs failed: {e}"));
    let queue = Rc::new(RefCell::new(VecDeque::new()));
    let host = WorkbenchHost::new(
        ShapedQueueHost::new(
            Rc::clone(&queue),
            Size::new(Px(width), Px(height)),
            CellTextBackend,
        ),
        WindowId::INVALID,
    );
    let scopes_cell = Rc::new(Cell::new(None));
    let counters = Arc::new(RegionEmitCounters::default());
    let inner = WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
        .with_host_context(host.viewport(), host.viewport_share(), WindowId::INVALID)
        .with_regions(Rc::clone(&scopes_cell), Arc::clone(&counters));
    let mut rt = AppRuntime::new(EventApp { inner }, host)
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let scopes = bind_scopes(&mut rt, &scopes_cell);
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("initial frame failed: {e}"));
    (rt, queue, controller, scopes)
}

/// Runs a batch of real `PlatformEvent`s through `AppRuntime::run_until_close`, then rebuilds.
pub(super) fn pump_events(
    rt: &mut AppRuntime<EventApp, WorkbenchHost<ShapedQueueHost>>,
    queue: &Rc<RefCell<VecDeque<PlatformEvent>>>,
    events: impl IntoIterator<Item = PlatformEvent>,
) {
    {
        let mut q = queue.borrow_mut();
        q.clear();
        q.extend(events);
        q.push_back(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        });
    }
    rt.run_until_close()
        .unwrap_or_else(|e| panic!("event pump failed: {e}"));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("frame rebuild after events failed: {e}"));
}

/// Thin forwarding wrapper around `WorkbenchApp` for live `PlatformEvent` tests.
pub(super) struct EventApp {
    inner: WorkbenchApp,
}

impl Application for EventApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.inner.register(setup)
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        self.inner.emit(state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        WorkbenchApp::reducer()
    }
    fn on_close_requested(&mut self, state: &mut Self::State, window: WindowId) -> CloseDecision {
        self.inner.on_close_requested(state, window)
    }
    fn on_platform_event(&mut self, state: &mut Self::State, event: &PlatformEvent) -> bool {
        self.inner.on_platform_event(state, event)
    }
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
    fn on_pointer_capture_request(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> CaptureRequest {
        self.inner.on_pointer_capture_request(state, event, ctx)
    }
}

/// Deterministic cell-width `TextBackend` enabling exact caret/hit-test queries in headless runs.
#[derive(Debug)]
pub(super) struct CellTextBackend;

impl TextBackend for CellTextBackend {
    fn profile(&self) -> TextProfile {
        TextProfile::PinnedPortable
    }

    fn layout_paragraph(
        &self,
        request: &ParagraphRequest,
    ) -> Result<Arc<ParagraphLayout>, TextError> {
        let text = request.text();
        let mut glyphs = Vec::new();
        let mut boundaries = vec![0_u32];
        let mut bidi = Vec::new();
        let mut x = 0.0_f32;
        for (idx, ch) in text.char_indices() {
            let cells = if ch.is_ascii() { 1.0 } else { 2.0 };
            let adv = cells * CELL_W;
            glyphs.push(PositionedGlyph {
                cache_id: GlyphCacheId::new((idx as u64) + 1)
                    .ok_or(TextError::InvalidRasterRequest)?,
                glyph_id: ch as u32,
                byte_offset: idx,
                char_byte_len: ch.len_utf8() as u8,
                x: Px(x),
                visual_x_offset: Px(0.0),
                baseline_y: Px(15.0),
                advance: Px(adv),
                ink_rect: Rect::from_xywh(x, 0.0, adv, ROW_H),
            });
            x += adv;
            boundaries.push((idx + ch.len_utf8()) as u32);
            bidi.push(0_u8);
        }
        let run_style = request
            .spans()
            .first()
            .map_or(request.base_style(), |span| *span.style());
        let run = PositionedGlyphRun::new(0, run_style, glyphs);
        let line = LineMetrics {
            line_index: 0,
            range: TextRange::new(0, text.len()),
            top_y: Px(0.0),
            baseline_y: Px(15.0),
            height: Px(ROW_H),
            advance_width: Px(x),
            ink_bounds: Rect::from_xywh(0.0, 0.0, x, ROW_H),
        };
        let metrics = ParagraphMetrics::new(
            KpuiSize::new(Px(x), Px(ROW_H)),
            Rect::from_xywh(0.0, 0.0, x, ROW_H),
            Px(15.0),
            Px(15.0),
            1,
        );
        let mut parts = ParagraphLayoutParts::new(text, metrics, vec![line], vec![run])
            .with_scale_factor(request.scale_factor())
            .with_grapheme_boundaries(boundaries);
        if !bidi.is_empty() {
            parts = parts.with_bidi_levels(bidi);
        }
        ParagraphLayout::build_checked(parts)
            .map(Arc::new)
            .map_err(|_| TextError::InvalidRasterRequest)
    }

    fn rasterize(&self, _request: &GlyphRasterRequest) -> Result<GlyphBitmap, TextError> {
        GlyphBitmap::new(8, 20, 0, 15, vec![200_u8; 8 * 20])
    }
}

#[derive(Debug)]
pub(super) struct ShapedQueueHost {
    events: Rc<RefCell<VecDeque<PlatformEvent>>>,
    viewport: Size<Px>,
    backend: CellTextBackend,
}

impl ShapedQueueHost {
    pub(super) fn new(
        events: Rc<RefCell<VecDeque<PlatformEvent>>>,
        viewport: Size<Px>,
        backend: CellTextBackend,
    ) -> Self {
        Self {
            events,
            viewport,
            backend,
        }
    }
}

impl RuntimeHost for ShapedQueueHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn text_backend(&self) -> Option<&dyn TextBackend> {
        Some(&self.backend)
    }
    fn present(&mut self, _: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            platform_events: true,
            text_shaping: true,
            frame_presentation: false,
        }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        Ok(self.events.borrow_mut().pop_front())
    }
}
impl HitTestHostExt for ShapedQueueHost {}

pub(super) fn bind_scopes<A: Application>(
    rt: &mut AppRuntime<A, WorkbenchHost<ShapedQueueHost>>,
    scopes_cell: &Rc<Cell<Option<RegionScopes>>>,
) -> RegionScopes {
    let mut next = || rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    let scopes = RegionScopes {
        root: next(),
        topbar: next(),
        left: next(),
        editor: next(),
        bottom: next(),
        right: next(),
        status: next(),
        overlay: next(),
    };
    for (region, scope) in [
        (REGION_ROOT, scopes.root),
        (REGION_TOPBAR, scopes.topbar),
        (REGION_LEFT, scopes.left),
        (REGION_EDITOR, scopes.editor),
        (REGION_BOTTOM, scopes.bottom),
        (REGION_RIGHT, scopes.right),
        (REGION_STATUS, scopes.status),
        (REGION_OVERLAY, scopes.overlay),
    ] {
        rt.bind_region(region, scope)
            .unwrap_or_else(|e| panic!("bind_region: {e}"));
    }
    for (region, topic) in ALL_REGION_TOPICS {
        rt.subscribe_region(region, &[topic, TOPIC_ALL])
            .unwrap_or_else(|e| panic!("subscribe_region: {e}"));
    }
    scopes_cell.set(Some(scopes));
    scopes
}
