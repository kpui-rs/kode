// @author kongweiguang
#![deny(unsafe_code)]
//! Shared measurement harness for E2: real shaped caret geometry at 100/125/150% DPI.
use crate::fixture::WorkbenchHost;
use crate::fixture::host::HitTestHostExt;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::editor::pointer::{resolve_doc_byte, resolve_pointer_target};
use crate::workbench_app::messages::chrome_layout::W10Msg;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::kernel::RegisterError;
use kpui::platform::PlatformEvent;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, EventCtx, FramePlan, Px, ScaleFactor, Size,
    SlotWriter, ValueState, WindowId,
};
use kpui::text::{
    GlyphBitmap, GlyphRasterRequest, LineMetrics, ParagraphLayout, ParagraphLayoutParts,
    ParagraphMetrics, ParagraphRequest, PositionedGlyph, PositionedGlyphRun, TextBackend,
    TextError, TextProfile, TextRange,
};
use kpui::types::{GlyphCacheId, Point, Size as KpuiSize};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
pub(super) const ROW_H: f32 = 20.0;
pub(super) const CELL_W: f32 = 8.0;
const SCROLL_COL: usize = 6;
const FOLD_START_LINE: u64 = 8;
const FOLD_END_LINE: u64 = 19;
/// Deterministic cell-advance backend that exposes real shaped caret rectangles.
#[derive(Debug)]
struct CellTextBackend;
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
        let mut col = 0_usize;
        for (idx, ch) in text.char_indices() {
            let width = char_cells(ch, col);
            glyphs.push(PositionedGlyph {
                cache_id: GlyphCacheId::new((idx as u64) + 1)
                    .ok_or(TextError::InvalidRasterRequest)?,
                glyph_id: ch as u32,
                byte_offset: idx,
                char_byte_len: ch.len_utf8() as u8,
                x: Px(x),
                visual_x_offset: Px(0.0),
                baseline_y: Px(15.0),
                advance: Px(width as f32 * CELL_W),
                ink_rect: kpui::types::Rect::from_xywh(x, 0.0, width as f32 * CELL_W, ROW_H),
            });
            x += width as f32 * CELL_W;
            col += width;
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
            ink_bounds: kpui::types::Rect::from_xywh(0.0, 0.0, x, ROW_H),
        };
        let metrics = ParagraphMetrics::new(
            KpuiSize::new(Px(x), Px(ROW_H)),
            kpui::types::Rect::from_xywh(0.0, 0.0, x, ROW_H),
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
fn char_cells(ch: char, col: usize) -> usize {
    if ch == '\t' {
        return 4 - (col % 4);
    }
    let v = ch as u32;
    let wide = matches!(v, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x1F300..=0x1FAFF);
    if wide { 2 } else { 1 }
}
/// One selected character-boundary probe point.
#[derive(Clone, Debug)]
pub(super) struct ProbePoint {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) expected: u64,
    pub(super) category: &'static str,
    pub(super) line: u64,
}
/// Resolved hit for one probe, captured from the same committed frame geometry.
#[derive(Clone, Debug)]
pub(super) struct HitResult {
    pub(super) category: &'static str,
    pub(super) expected: u64,
    pub(super) actual: u64,
    pub(super) line: u64,
    pub(super) scroll_col: usize,
    pub(super) scroll_base: usize,
    pub(super) x: f32,
    pub(super) y: f32,
}
#[derive(Default, Debug)]
struct ProbeCapture {
    captured: bool,
    points: Vec<ProbePoint>,
    results: Vec<HitResult>,
}
/// Application wrapper that snapshots exact laid-out caret geometry from committed `EventCtx`.
struct ProbeApp {
    inner: WorkbenchApp,
    probe: Rc<RefCell<ProbeCapture>>,
    seed: u64,
}
impl Application for ProbeApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = crate::workbench_app::messages::WorkbenchRoutes;
    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, RegisterError> {
        self.inner.register(setup)
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: kpui::types::ScopeId,
        writer: &mut SlotWriter,
    ) {
        self.inner.emit(state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        WorkbenchApp::reducer()
    }
    fn on_viewport_changed(
        &mut self,
        state: &mut Self::State,
        viewport: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> bool {
        self.inner
            .on_viewport_changed(state, viewport, scale_factor)
    }
    fn desired_palette(&self, state: &Self::State) -> Option<kpui::style::Palette> {
        self.inner.desired_palette(state)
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
        if matches!(event, PlatformEvent::IdleTimeout) && !self.probe.borrow().captured {
            let points = capture_probes(&state.0, ctx, self.seed);
            let results = record_results(&state.0, ctx, &points);
            let mut probe = self.probe.borrow_mut();
            probe.points = points;
            probe.results = results;
            probe.captured = true;
        }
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
    fn take_platform_commands(
        &mut self,
        state: &mut Self::State,
        window: WindowId,
    ) -> Vec<kpui::platform::PlatformCommand> {
        self.inner.take_platform_commands(state, window)
    }
}
/// Deterministic LCG used to sample 20 boundaries from each covered category.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }
}
/// Samples exactly 100 boundary points with 20 from each required category.
fn select_probes(points: &[ProbePoint], seed: u64) -> Vec<ProbePoint> {
    let mut rng = Lcg(seed | 1);
    let categories = ["cjk", "emoji", "tab", "fold", "hscroll"];
    let mut out = Vec::with_capacity(100);
    for category in categories {
        let bucket: Vec<&ProbePoint> = points.iter().filter(|p| p.category == category).collect();
        if bucket.is_empty() {
            continue;
        }
        for _ in 0..20 {
            let idx = (rng.next() % bucket.len() as u64) as usize;
            out.push(bucket[idx].clone());
        }
    }
    out
}
/// Captures caret-accurate probe points from committed visible rows at the active DPI.
fn capture_probes(state: &WorkbenchState, ctx: &EventCtx<'_>, seed: u64) -> Vec<ProbePoint> {
    let Ok(controller) = state.controller.try_borrow() else {
        return Vec::new();
    };
    let total = controller.active_line_count();
    let scroll_col = controller.active_view_state().scroll_col;
    let lines_root = kpui::prelude::NodeKey::from_str("kode/editor/surface").child(10);
    let mut all = Vec::new();
    for line in 1..=total {
        let row_key = kode_editor::visual_row_node_key(lines_root, line, 0);
        let Some(text_key) = ctx
            .node_bounds(kpui::prelude::LocalNodeKey::semantic(row_key.child(4)))
            .map(|_| kpui::prelude::LocalNodeKey::semantic(row_key.child(4)))
        else {
            continue;
        };
        let Some(text_bounds) = ctx.node_bounds(text_key) else {
            continue;
        };
        let Some(line_text) = controller.line_text_for_view(line) else {
            continue;
        };
        let Some((line_start, _)) = controller.line_byte_range_for_view(line) else {
            continue;
        };
        let boundaries = kpui::types::text_span::compute_grapheme_boundaries(&line_text);
        let cluster_count = boundaries.len().saturating_sub(1);
        if scroll_col >= cluster_count.max(1) {
            continue;
        }
        let start_cluster = scroll_col.min(cluster_count);
        let slice_start = boundaries[start_cluster];
        let slice = &line_text[slice_start..boundaries[cluster_count]];
        if slice.is_empty() {
            continue;
        }
        let slice_bounds = kpui::types::text_span::compute_grapheme_boundaries(slice);
        let mut carets = Vec::with_capacity(slice_bounds.len());
        for &byte in &slice_bounds {
            let Some(rect) = ctx.text_caret_rect(text_key, byte) else {
                carets.clear();
                break;
            };
            carets.push(rect);
        }
        if carets.len() != slice_bounds.len() {
            continue;
        }
        let category = category_for(&line_text, scroll_col);
        let y = carets[0].origin.y.0 + carets[0].size.height.0 * 0.5;
        let caret_count = carets.len();
        for k in 4..caret_count.saturating_sub(1) {
            let adv = carets[k + 1].origin.x.0 - carets[k].origin.x.0;
            let x = carets[k].origin.x.0 + adv * 0.25;
            let expected = line_start
                .saturating_add(slice_start as u64)
                .saturating_add(slice_bounds[k] as u64);
            if x >= text_bounds.origin.x.0
                && x < text_bounds.origin.x.0 + text_bounds.size.width.0.max(1.0)
            {
                all.push(ProbePoint {
                    x,
                    y,
                    expected,
                    category,
                    line,
                });
            }
        }
    }
    select_probes(&all, seed)
}
fn category_for(text: &str, scroll_col: usize) -> &'static str {
    if text.contains("[CJK]") {
        "cjk"
    } else if text.contains("[EMOJI]") {
        "emoji"
    } else if text.contains("[TAB]") {
        "tab"
    } else if text.contains("[FOLD]") {
        "fold"
    } else if scroll_col > 0 {
        "hscroll"
    } else {
        "plain"
    }
}
/// Resolves every sampled point through the production hit-test chain on the captured frame.
fn record_results(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    points: &[ProbePoint],
) -> Vec<HitResult> {
    let total = state.controller.borrow().active_line_count();
    let visible: Vec<u64> = (1..=total).collect();
    let view = state.controller.borrow().active_view_state();
    let scroll_col = view.scroll_col;
    points
        .iter()
        .map(|p| {
            let target = resolve_pointer_target(ctx, Point::new(Px(p.x), Px(p.y)), &visible);
            let actual = resolve_doc_byte(state, target).unwrap_or(u64::MAX);
            let scroll_base = state
                .controller
                .borrow()
                .line_scroll_byte_offset(p.line)
                .unwrap_or(0);
            HitResult {
                category: p.category,
                expected: p.expected,
                actual,
                line: p.line,
                scroll_col,
                scroll_base,
                x: p.x,
                y: p.y,
            }
        })
        .collect()
}
/// Minimal host that presents one committed frame, then lets the wrapper sample geometry.
#[derive(Debug)]
struct GeometryHost {
    viewport: Size<Px>,
    scale: ScaleFactor,
    window: WindowId,
    backend: CellTextBackend,
    idle_sent: bool,
}
impl RuntimeHost for GeometryHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        self.scale
    }
    fn text_backend(&self) -> Option<&dyn TextBackend> {
        Some(&self.backend)
    }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> {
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
        if !self.idle_sent {
            self.idle_sent = true;
            return Ok(Some(PlatformEvent::IdleTimeout));
        }
        Ok(Some(PlatformEvent::WindowDestroyed {
            window: self.window,
        }))
    }
}
impl HitTestHostExt for GeometryHost {}
pub(super) fn new_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-e2-{label}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}
pub(super) fn run_session(scale: f64, seed: u64) -> Vec<HitResult> {
    let dir = new_temp_dir(&format!("dpi{scale}"));
    fs::write(dir.join("doc.txt"), super::e2_document()).unwrap_or_else(|e| panic!("write: {e}"));
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller: {e}")),
    ));
    controller
        .borrow_mut()
        .open_file("doc.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let window = WindowId::INVALID;
    let probe = Rc::new(RefCell::new(ProbeCapture::default()));
    let scale_factor = ScaleFactor::new(scale).unwrap_or_else(|e| panic!("scale: {e}"));
    let host = WorkbenchHost::new(
        GeometryHost {
            viewport,
            scale: scale_factor,
            window,
            backend: CellTextBackend,
            idle_sent: false,
        },
        window,
    );
    let viewport_share = host.viewport_share();
    let bridge = host.backend_bridge();
    let settings = kode_core::WorkbenchSettings::new();
    let scopes_cell = Rc::new(std::cell::Cell::new(None));
    let app = ProbeApp {
        inner: WorkbenchApp::new(Rc::clone(&controller), &settings)
            .with_host_context(viewport, viewport_share, window)
            .with_backend_bridge(bridge)
            .with_regions(
                Rc::clone(&scopes_cell),
                Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
            ),
        probe: Rc::clone(&probe),
        seed,
    };
    let mut runtime = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime: {e}"));
    runtime.register_asset_source(Arc::new(crate::icons::KodeAssetSource));
    let scope = runtime.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    let _ = runtime.bind_region(crate::workbench_app::regions::REGION_EDITOR, scope);
    let d = kpui::types::ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: d, topbar: d, left: d, editor: scope, bottom: d, right: d, status: d, overlay: d,
    }));
    { let mut c = controller.borrow_mut(); let _ = c.scroll_active_horizontal(SCROLL_COL as i64); c.set_editor_row_height_px(ROW_H); c.set_viewport_metrics(30, 120); }
    let packed = (FOLD_START_LINE << 32) | FOLD_END_LINE;
    let _ = runtime.dispatch_message(WorkbenchMsg::W10(W10Msg::ToggleEditorFold(packed)));
    let _ = runtime.rebuild_frame();
    let _ = runtime.run_until_close();
    let _ = fs::remove_dir_all(&dir);
    probe.borrow().results.clone()
}
/// Creates an isolated workbench state with two tabs for pointer lifecycle unit tests.
pub(super) fn simple_state(
    label: &str,
    body: &str,
) -> (PathBuf, WorkbenchState, Rc<RefCell<KodeWorkbench>>) {
    let dir = new_temp_dir(label);
    fs::write(dir.join("a.txt"), body).unwrap_or_else(|e| panic!("write: {e}"));
    fs::write(dir.join("b.txt"), "beta\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.set_editor_row_height_px(ROW_H);
    wb.open_file("b.txt")
        .unwrap_or_else(|e| panic!("open b: {e}"));
    wb.open_file("a.txt")
        .unwrap_or_else(|e| panic!("open a: {e}"));
    let controller = Rc::new(RefCell::new(wb));
    let state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    (dir, state, controller)
}
