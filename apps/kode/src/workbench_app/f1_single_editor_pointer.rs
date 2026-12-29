// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-driven live `AppRuntime` helper split from `f1_single_editor_harness.rs`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use kode_core::WorkbenchSettings;
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, CaptureRequest, CloseDecision, EventCtx, LocalNodeKey,
    NodeKey, Point, Px, Size, SlotWriter, ValueState, WindowId,
};
use kpui::types::ScopeId;

use super::harness::{
    CellTextBackend, MOD_CONTROL, MOD_SHIFT, ShapedQueueHost, TempProject, VK_BACK, VK_S, VK_SHIFT,
    bind_scopes, buffer_text, key_down, key_up,
};
use crate::fixture::host::WorkbenchHost;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::RegionEmitCounters;
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

#[derive(Clone, Copy)]
pub(super) enum PointerScenario {
    MixedHitTest,
    ShiftDragReplaceBackspace,
}

pub(super) struct PointerRunResult {
    pub(super) clicks: Vec<(usize, u64)>,
    pub(super) drag_range: Option<(u64, u64)>,
    pub(super) final_text: String,
    pub(super) saved_text: String,
}

struct PointerDriverApp {
    inner: WorkbenchApp,
    queue: Rc<RefCell<VecDeque<PlatformEvent>>>,
    phase: usize,
    scenario: PointerScenario,
    clicks: Rc<RefCell<Vec<(usize, u64)>>>,
    drag_range: Rc<RefCell<Option<(u64, u64)>>>,
    final_text: Rc<RefCell<String>>,
    saved_text: Rc<RefCell<String>>,
    project_dir: PathBuf,
}

impl Application for PointerDriverApp {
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
        if matches!(event, PlatformEvent::IdleTimeout) {
            self.enqueue_next_step(ctx);
        }
        let inv = self.inner.on_platform_event_with_ctx(state, event, ctx);
        if matches!(event, PlatformEvent::WakeRequested) {
            self.record_step(&state.0);
        }
        inv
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

impl PointerDriverApp {
    fn row1_text_key() -> LocalNodeKey {
        let lines_root = NodeKey::from_str("kode/editor/surface").child(10);
        let row = kode_editor::visual_row_node_key(lines_root, 1, 0);
        LocalNodeKey::semantic(row.child(4))
    }

    fn caret_center(ctx: &EventCtx<'_>, byte: usize) -> Option<Point<Px>> {
        let rect = ctx.text_caret_rect(Self::row1_text_key(), byte)?;
        Some(Point::new(
            Px(rect.origin.x.0 + 0.5),
            Px(rect.origin.y.0 + rect.size.height.0 * 0.5),
        ))
    }

    fn enqueue_next_step(&mut self, ctx: &EventCtx<'_>) {
        let mut q = self.queue.borrow_mut();
        match self.scenario {
            PointerScenario::MixedHitTest => self.enqueue_mixed_hit_test(ctx, &mut q),
            PointerScenario::ShiftDragReplaceBackspace => {
                self.enqueue_shift_select_replace(ctx, &mut q);
            }
        }
    }

    fn enqueue_mixed_hit_test(&self, ctx: &EventCtx<'_>, q: &mut VecDeque<PlatformEvent>) {
        // Mixed ASCII + two 3-byte CJK chars + newline: boundaries 0, 1, 2, 5, 8, 9, 10.
        let probes = [0_usize, 1, 2, 5, 8, 9, 10];
        let Some(&byte) = probes.get(self.phase) else {
            q.push_back(PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            });
            return;
        };
        let Some(pos) = Self::caret_center(ctx, byte) else {
            q.push_back(PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            });
            return;
        };
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: true,
            position: pos,
        });
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: false,
            position: pos,
        });
        q.push_back(PlatformEvent::WakeRequested);
        q.push_back(PlatformEvent::IdleTimeout);
    }

    fn enqueue_shift_select_replace(&self, ctx: &EventCtx<'_>, q: &mut VecDeque<PlatformEvent>) {
        if self.phase != 0 {
            return;
        }
        let (Some(start), Some(end)) = (Self::caret_center(ctx, 2), Self::caret_center(ctx, 8))
        else {
            q.push_back(PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            });
            return;
        };
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: true,
            position: start,
        });
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: false,
            position: start,
        });
        q.push_back(key_down(VK_SHIFT, MOD_SHIFT));
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: true,
            position: end,
        });
        q.push_back(PlatformEvent::PointerButton {
            window: WindowId::INVALID,
            button: PointerButton::Primary,
            pressed: false,
            position: end,
        });
        q.push_back(key_up(VK_SHIFT, 0));
        q.push_back(PlatformEvent::WakeRequested);
        q.push_back(PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "XY".to_owned(),
            from_ime: false,
        });
        q.push_back(key_down(VK_BACK, 0));
        q.push_back(key_down(VK_S, MOD_CONTROL));
        q.push_back(PlatformEvent::WakeRequested);
        q.push_back(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        });
    }

    fn record_step(&mut self, state: &WorkbenchState) {
        match self.scenario {
            PointerScenario::MixedHitTest => {
                let offset = state.controller.borrow().active_view_state().offset;
                self.clicks.borrow_mut().push((self.phase, offset));
                self.phase += 1;
            }
            PointerScenario::ShiftDragReplaceBackspace => {
                if self.phase == 0 {
                    *self.drag_range.borrow_mut() = state
                        .controller
                        .borrow()
                        .active_view_state()
                        .selection_range();
                } else {
                    *self.final_text.borrow_mut() = buffer_text(&state.controller);
                    *self.saved_text.borrow_mut() =
                        fs::read_to_string(self.project_dir.join("src/main.rs"))
                            .unwrap_or_default();
                }
                self.phase += 1;
            }
        }
    }
}

/// Runs a pointer scenario on a live `AppRuntime` backed by shaped cell-width text metrics.
pub(super) fn run_pointer_scenario(
    project: &TempProject,
    scenario: PointerScenario,
) -> PointerRunResult {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&project.dir).unwrap_or_else(|e| panic!("wb init failed: {e}")),
    ));
    controller
        .borrow_mut()
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let queue = Rc::new(RefCell::new(VecDeque::from([PlatformEvent::IdleTimeout])));
    let host = WorkbenchHost::new(
        ShapedQueueHost::new(
            Rc::clone(&queue),
            Size::new(Px(1280.0), Px(820.0)),
            CellTextBackend,
        ),
        WindowId::INVALID,
    );
    let scopes_cell = Rc::new(Cell::new(None));
    let counters = Arc::new(RegionEmitCounters::default());
    let inner = WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
        .with_host_context(host.viewport(), host.viewport_share(), WindowId::INVALID)
        .with_regions(Rc::clone(&scopes_cell), Arc::clone(&counters));
    let clicks = Rc::new(RefCell::new(Vec::new()));
    let drag_range = Rc::new(RefCell::new(None));
    let final_text = Rc::new(RefCell::new(String::new()));
    let saved_text = Rc::new(RefCell::new(String::new()));
    let app = PointerDriverApp {
        inner,
        queue,
        phase: 0,
        scenario,
        clicks: Rc::clone(&clicks),
        drag_range: Rc::clone(&drag_range),
        final_text: Rc::clone(&final_text),
        saved_text: Rc::clone(&saved_text),
        project_dir: project.dir.clone(),
    };
    let mut rt = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime failed: {e}"));
    bind_scopes(&mut rt, &scopes_cell);
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("initial shaped frame failed: {e}"));
    rt.run_until_close()
        .unwrap_or_else(|e| panic!("pointer run_until_close failed: {e}"));
    PointerRunResult {
        clicks: clicks.borrow().clone(),
        drag_range: *drag_range.borrow(),
        final_text: final_text.borrow().clone(),
        saved_text: saved_text.borrow().clone(),
    }
}
