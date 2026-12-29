// @author kongweiguang

//! Committed-slot tests for Branch popup prompts, live validation, and recent search groups.

use kode_core::WorkbenchSettings;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, Px, Size, SlotWriter, ValueState, WindowId,
};
use kpui::types::ScopeId;

use super::tests::UiTempRepo;
use super::*;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::git_commit::branch_ops::ui::CheckoutPromptUi;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PopupKind};

/// Minimal application wrapper seeding shell state before the first emitted frame.
struct SeededBranchApp {
    inner: WorkbenchApp,
    seed: fn(&mut WorkbenchState),
}

impl Application for SeededBranchApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        (self.seed)(&mut state.0);
        state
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
}

/// Emits one seeded frame and returns all committed text labels in the popup.
fn emit_seeded_texts(tmp: &UiTempRepo, seed: fn(&mut WorkbenchState)) -> Vec<String> {
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&tmp.root)
            .unwrap_or_else(|error| panic!("open workbench: {error}")),
    ));
    controller.borrow_mut().ensure_branch_inventory_loaded();
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(
            std::rc::Rc::clone(&scopes_cell),
            std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
        );
    let app = SeededBranchApp { inner, seed };
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut runtime =
        AppRuntime::new(app, host).unwrap_or_else(|error| panic!("runtime init failed: {error}"));
    let scope = runtime
        .create_scope()
        .unwrap_or_else(|error| panic!("scope: {error}"));
    runtime
        .bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|error| panic!("bind overlay: {error}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: dummy,
        right: dummy,
        status: dummy,
        overlay: scope,
    }));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("frame: {error}"));
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing slots"));
    slots
        .iter()
        .filter_map(|slot| {
            runtime
                .kernel()
                .committed_text(scope, slot)
                .map(str::to_string)
        })
        .collect()
}

fn branch_repo(label: &str) -> UiTempRepo {
    let tmp = UiTempRepo::new(label);
    tmp.write("base.txt", "base\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "base"]);
    tmp.git(&["branch", "topic"]);
    tmp
}

#[test]
fn smart_checkout_prompt_emits_all_choices_and_detached_filter_keeps_popup() {
    fn seed(state: &mut WorkbenchState) {
        state.shell.open_popup = Some(PopupKind::Branch);
        state.shell.branch_flow.prompt = Some(CheckoutPromptUi {
            target_ref: "refs/heads/topic".to_owned(),
            target_name: "topic".to_owned(),
            would_overwrite: vec!["base.txt".to_owned()],
            dirty_buffers: vec!["base.txt".to_owned()],
            git_detail: "Entry 'base.txt' not uptodate".to_owned(),
            can_stash: true,
            remote_tracking: false,
        });
    }
    let tmp = branch_repo("prompt-popup");
    let texts = emit_seeded_texts(&tmp, seed);
    assert!(texts.iter().any(|text| text.contains("topic")));
    assert!(texts.iter().any(|text| text == "Commit First"));
    assert!(
        texts
            .iter()
            .any(|text| text.as_str() == tr("git-branch-smart-stash"))
    );
    assert!(
        texts
            .iter()
            .any(|text| text.as_str() == tr("git-commit-cancel"))
    );
    assert!(texts.iter().any(|text| text.contains("base.txt")));
}

#[test]
fn new_branch_live_validation_and_existing_branch_switch_are_rendered() {
    fn invalid_seed(state: &mut WorkbenchState) {
        state.shell.open_popup = Some(PopupKind::Branch);
        state.shell.new_branch_open = true;
        state.shell.new_branch_name = "bad..name".to_owned();
        state.shell.active_input = ActiveInput::NewBranch;
    }
    let tmp = branch_repo("validation-popup");
    let texts = emit_seeded_texts(&tmp, invalid_seed);
    assert!(texts.iter().any(|text| text.contains("..")));

    fn existing_seed(state: &mut WorkbenchState) {
        state.shell.open_popup = Some(PopupKind::Branch);
        state.shell.new_branch_open = true;
        state.shell.new_branch_name = "topic".to_owned();
        state.shell.active_input = ActiveInput::NewBranch;
    }
    let texts = emit_seeded_texts(&tmp, existing_seed);
    assert!(
        texts
            .iter()
            .any(|text| text.as_str() == tr("git-branch-switch"))
    );
    assert!(
        !texts
            .iter()
            .any(|text| text.as_str() == tr("git-branch-create"))
    );
}

#[test]
fn recent_branch_group_is_emitted_and_searchable() {
    fn seed(state: &mut WorkbenchState) {
        state.shell.open_popup = Some(PopupKind::Branch);
        state
            .shell
            .w6
            .branch_prefs
            .record_recent("refs/heads/topic");
    }
    let tmp = branch_repo("recent-popup");
    let texts = emit_seeded_texts(&tmp, seed);
    assert!(
        texts
            .iter()
            .any(|text| text.as_str() == tr("git-branch-section-recent"))
    );
    assert!(texts.iter().any(|text| text == "topic"));
}

#[test]
fn escape_cancels_prompt_before_clearing_filter_or_closing_popup() {
    let tmp = branch_repo("esc-prompt");
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&tmp.root)
            .unwrap_or_else(|error| panic!("open workbench: {error}")),
    ));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&controller), WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.branch_filter = "topic".to_owned();
    state.shell.branch_flow.prompt = Some(CheckoutPromptUi {
        target_ref: "refs/heads/topic".to_owned(),
        target_name: "topic".to_owned(),
        would_overwrite: Vec::new(),
        dirty_buffers: vec!["base.txt".to_owned()],
        git_detail: String::new(),
        can_stash: true,
        remote_tracking: false,
    });
    let event = kpui::platform::PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x1B,
        pressed: true,
        modifiers: 0,
    };
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state, &event
    ));
    assert!(state.shell.branch_flow.prompt.is_none());
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert_eq!(state.shell.branch_filter, "topic");
}
