// @author kongweiguang
#![deny(unsafe_code)]

//! Guardrail tests verifying every overlay click-outside scrim exposes `SemanticRole::Region`
//! (never a default `SemanticRole::Button` concatenating descendant text) while keeping
//! interactive items and click-outside dismissal intact.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_core::services::ViewId;
use kpui::host::{HostCapabilities, HostError, RuntimeHost};
use kpui::kernel::{Slot, SlotWriter};
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, EventCtx, FramePlan, HeadlessHost, NodeKey, Point, Px,
    ScaleFactor, ScopeId, SemanticRole, Size, ValueState, WindowId,
};

use super::compare_branch::CompareBranchItem;
use super::file_structure::{FILE_STRUCTURE_SCRIM_KEY, FileStructureEntry};
use super::gutter_menu::{GUTTER_MENU_SCRIM_KEY, open_gutter_menu};
use super::recent_files::{RECENT_FILES_SCRIM_KEY, RecentFileEntry};
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::bottom::git_log::log_models::GitLogFilterDropdown;
use crate::workbench_app::emit::editor::tab_menu::TAB_MENU_SCRIM_KEY;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{REGION_OVERLAY, RegionEmitCounters, RegionScopes};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace(PathBuf);

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w43-scrim-a11y-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        Self(dir)
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug)]
enum OverlayCase {
    GitLogFilterPopover,
    TerminalMenu,
    EditorMenu,
    TabMenu,
    CompareBranch,
    RecentFiles,
    FileStructure,
    GitStashModal,
    GutterMenu,
}

impl OverlayCase {
    const ALL: [Self; 9] = [
        Self::GitLogFilterPopover,
        Self::TerminalMenu,
        Self::EditorMenu,
        Self::TabMenu,
        Self::CompareBranch,
        Self::RecentFiles,
        Self::FileStructure,
        Self::GitStashModal,
        Self::GutterMenu,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::GitLogFilterPopover => "git_log_filter_popover",
            Self::TerminalMenu => "terminal_menu",
            Self::EditorMenu => "editor_menu",
            Self::TabMenu => "tab_menu",
            Self::CompareBranch => "compare_branch",
            Self::RecentFiles => "recent_files",
            Self::FileStructure => "file_structure",
            Self::GitStashModal => "git_stash_modal",
            Self::GutterMenu => "gutter_menu",
        }
    }

    fn scrim_key(self) -> NodeKey {
        match self {
            Self::GitLogFilterPopover => NodeKey::from_str("kode/git_log/dropdown_overlay"),
            Self::TerminalMenu => NodeKey::from_str("kode/overlay/terminal_menu_scrim"),
            Self::EditorMenu => NodeKey::from_str("kode/editor_menu/scrim"),
            Self::TabMenu => TAB_MENU_SCRIM_KEY,
            Self::CompareBranch => NodeKey::from_str("kode/compare_branch/scrim"),
            Self::RecentFiles => RECENT_FILES_SCRIM_KEY,
            Self::FileStructure => FILE_STRUCTURE_SCRIM_KEY,
            Self::GitStashModal => NodeKey::from_str("kode/git_log/stash_modal_overlay"),
            Self::GutterMenu => GUTTER_MENU_SCRIM_KEY,
        }
    }

    fn expected_item_role(self) -> SemanticRole {
        match self {
            Self::GitStashModal => SemanticRole::Button,
            Self::RecentFiles => SemanticRole::ListItem,
            Self::FileStructure => SemanticRole::ListItem,
            _ => SemanticRole::MenuItem,
        }
    }

    fn open(self, state: &mut WorkbenchState, root: &std::path::Path) {
        match self {
            Self::GitLogFilterPopover => {
                state
                    .controller
                    .borrow_mut()
                    .git_log_mut()
                    .toggle_filter_dropdown(GitLogFilterDropdown::Branch);
            }
            Self::TerminalMenu => {
                let mut c = state.controller.borrow_mut();
                let slot = c.terminal_slot_mut();
                slot.set_menu_anchor(Some((300.0, 300.0)));
                slot.set_menu_open(true);
            }
            Self::EditorMenu => {
                state.shell.w6.editor_context_menu = Some((320.0, 260.0));
            }
            Self::TabMenu => {
                let grp = state.shell.w6.tab_menu.target_group;
                state.shell.w6.tab_menu.open_at(
                    ViewId::new(1),
                    grp,
                    "main.rs",
                    Some((360.0, 220.0)),
                );
            }
            Self::CompareBranch => {
                let p = &mut state.shell.w6.compare_branch;
                p.open = true;
                p.display_path = "main.rs".to_owned();
                p.branches = vec![
                    CompareBranchItem {
                        full_ref: "refs/heads/main".to_owned(),
                        label: "main".to_owned(),
                        is_local: true,
                        is_current: true,
                    },
                    CompareBranchItem {
                        full_ref: "refs/heads/feature/demo".to_owned(),
                        label: "feature/demo".to_owned(),
                        is_local: true,
                        is_current: false,
                    },
                ];
                p.selected_index = 0;
            }
            Self::RecentFiles => {
                state.shell.w6.recent_files.open_with_entries(vec![
                    RecentFileEntry::from_path("main.rs", [false, true]),
                    RecentFileEntry::from_path("lib.rs", [true, false]),
                ]);
            }
            Self::FileStructure => {
                state.shell.w6.file_structure.open_with_symbols(
                    "main.rs".to_owned(),
                    "AST",
                    vec![FileStructureEntry {
                        name: "main".to_owned(),
                        kind: "fn".to_owned(),
                        line: 1,
                        col: 1,
                        depth: 0,
                    }],
                    1,
                    false,
                );
            }
            Self::GitStashModal => {
                state
                    .controller
                    .borrow_mut()
                    .git_log_mut()
                    .open_stash_push_modal(root.to_path_buf());
            }
            Self::GutterMenu => {
                open_gutter_menu(state, 1, (300.0, 240.0));
            }
        }
    }

    fn is_open(self, state: &WorkbenchState) -> bool {
        match self {
            Self::GitLogFilterPopover => state.controller.borrow().git_log().active_filter_dropdown().is_open(),
            Self::TerminalMenu => state.controller.borrow().terminal_slot().is_menu_open(),
            Self::EditorMenu => state.shell.w6.editor_context_menu.is_some(),
            Self::TabMenu => state.shell.w6.tab_menu.is_open(),
            Self::CompareBranch => state.shell.w6.compare_branch.open,
            Self::RecentFiles => state.shell.w6.recent_files.open,
            Self::FileStructure => state.shell.w6.file_structure.open,
            Self::GitStashModal => state.controller.borrow().git_log().stash_modal().is_some(),
            Self::GutterMenu => state.shell.w6.git_gutter_sync.gutter_menu().is_some(),
        }
    }
}

fn assert_overlay_scrim_region_and_items(case: OverlayCase, ws: &TempWorkspace) {
    let (runtime, overlay_scope) = open_case_runtime(case, ws);
    let kernel = runtime.kernel();
    let slots = kernel
        .committed_scope_slots(overlay_scope)
        .unwrap_or(&[]);
    let scrim_key = case.scrim_key();
    let expected_label = tr("common-settings-sc-dismiss");
    let mut scrim_found = false;
    let mut scrim_bound = false;
    let mut scrim_a11y = None;
    let mut item_count = 0usize;
    let mut button_scrims = 0usize;

    for (idx, slot) in slots.iter().enumerate() {
        let meta = kernel.committed_a11y(overlay_scope, idx as u32);
        if slot.key == scrim_key {
            scrim_found = true;
            scrim_bound = slot.binding != Slot::NONE_INDEX;
            scrim_a11y = meta.map(|(role, name)| (role, name.to_owned()));
            if meta.is_some_and(|(role, _)| role == SemanticRole::Button) {
                button_scrims += 1;
            }
        }
        if meta.is_some_and(|(role, _)| role == case.expected_item_role()) {
            item_count += 1;
        }
    }

    assert!(scrim_found, "{}: scrim node must be committed in overlay scope", case.name());
    assert!(scrim_bound, "{}: scrim must keep click-outside binding", case.name());
    assert_eq!(button_scrims, 0, "{}: scrim must never expose SemanticRole::Button", case.name());
    assert_eq!(
        scrim_a11y,
        Some((SemanticRole::Region, expected_label)),
        "{}: scrim must expose SemanticRole::Region with localized dismiss label",
        case.name()
    );
    assert!(
        item_count > 0,
        "{}: expected interactive {:?} controls inside overlay",
        case.name(),
        case.expected_item_role()
    );
}

struct SeededOverlayApp {
    inner: WorkbenchApp,
    case: OverlayCase,
    root: PathBuf,
    queue: Rc<RefCell<VecDeque<PlatformEvent>>>,
}

impl Application for SeededOverlayApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut st = <WorkbenchApp as Application>::initial_state(&self.inner);
        self.case.open(&mut st.0, &self.root);
        st
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }

    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        let _ = self.queue.borrow().len();
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

#[derive(Debug)]
struct ScrimQueueHost {
    viewport: Size<Px>,
    queue: Rc<RefCell<VecDeque<PlatformEvent>>>,
}

impl RuntimeHost for ScrimQueueHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _plan: &FramePlan) -> Result<(), HostError> {
        Ok(())
    }
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, HostError> {
        if let Some(ev) = self.queue.borrow_mut().pop_front() {
            return Ok(Some(ev));
        }
        Ok(Some(PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        }))
    }
}

fn open_case_runtime(
    case: OverlayCase,
    ws: &TempWorkspace,
) -> (AppRuntime<SeededOverlayApp, HeadlessHost>, ScopeId) {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("open workbench: {e}")),
    ));
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(controller, &WorkbenchSettings::new())
        .with_regions(scopes_cell.clone(), Arc::new(RegionEmitCounters::default()));
    let app = SeededOverlayApp {
        inner,
        case,
        root: ws.0.clone(),
        queue: Rc::new(RefCell::new(VecDeque::new())),
    };
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut rt = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime init: {e}"));
    let overlay = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(REGION_OVERLAY, overlay)
        .unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: dummy,
        right: dummy,
        status: dummy,
        overlay,
    }));
    rt.dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop: {e}"));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("{}: rebuild: {e}", case.name()));
    (rt, overlay)
}

fn click_outside_and_assert_dismissed(case: OverlayCase, ws: &TempWorkspace) {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("open workbench: {e}")),
    ));
    let scopes_cell = Rc::new(Cell::new(None));
    let inner = WorkbenchApp::new(controller, &WorkbenchSettings::new())
        .with_regions(scopes_cell.clone(), Arc::new(RegionEmitCounters::default()));
    let mut queue = VecDeque::new();
    let outside = Point::new(Px(4.0), Px(4.0));
    queue.push_back(PlatformEvent::PointerButton {
        window: WindowId::INVALID,
        button: PointerButton::Primary,
        pressed: true,
        position: outside,
    });
    queue.push_back(PlatformEvent::PointerButton {
        window: WindowId::INVALID,
        button: PointerButton::Primary,
        pressed: false,
        position: outside,
    });
    let queue = Rc::new(RefCell::new(queue));
    let app = SeededOverlayApp {
        inner,
        case,
        root: ws.0.clone(),
        queue: Rc::clone(&queue),
    };
    let host = ScrimQueueHost {
        viewport: Size::new(Px(1440.0), Px(900.0)),
        queue,
    };
    let mut rt = AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime init: {e}"));
    let overlay = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(REGION_OVERLAY, overlay)
        .unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: dummy,
        right: dummy,
        status: dummy,
        overlay,
    }));
    rt.rebuild_frame()
        .unwrap_or_else(|e| panic!("{}: initial rebuild: {e}", case.name()));
    assert!(
        case.is_open(&rt.state().unwrap_or_else(|e| panic!("state: {e}")).0),
        "{}: overlay must start open before scrim click",
        case.name()
    );
    let _ = rt.run_until_close();
    assert!(
        !case.is_open(&rt.state().unwrap_or_else(|e| panic!("state: {e}")).0),
        "{}: clicking outside on Region scrim must still dismiss overlay",
        case.name()
    );
}

#[test]
fn all_key_overlay_scrims_expose_region_role_and_dismiss_on_outside_click() {
    let ws = TempWorkspace::new("all");
    for case in OverlayCase::ALL {
        assert_overlay_scrim_region_and_items(case, &ws);
        click_outside_and_assert_dismissed(case, &ws);
    }
}

#[test]
fn mark_scrim_a11y_delegates_to_kpui_kit_region_role() {
    let mut writer = SlotWriter::new();
    let label = tr("common-settings-sc-dismiss");
    writer.begin_container(NodeKey::from_str("test/scrim/kode"), kpui::types::StyleId::DEFAULT);
    super::mark_scrim_a11y(&mut writer);
    writer.end();
    writer.begin_container(NodeKey::from_str("test/scrim/kit"), kpui::types::StyleId::DEFAULT);
    kpui::kit::mark_overlay_scrim_a11y(&mut writer, &label);
    writer.end();
    let chunk = writer.finish().unwrap_or_else(|e| panic!("chunk: {e:?}"));
    let kode_meta = chunk
        .payloads()
        .a11y_meta_for_slot(0)
        .unwrap_or_else(|| panic!("missing kode scrim a11y meta"));
    let kit_meta = chunk
        .payloads()
        .a11y_meta_for_slot(1)
        .unwrap_or_else(|| panic!("missing kit scrim a11y meta"));
    assert_eq!(kode_meta.0, SemanticRole::Region);
    assert_eq!(kode_meta.0, kit_meta.0);
    assert_eq!(kode_meta.1, kit_meta.1);
}
