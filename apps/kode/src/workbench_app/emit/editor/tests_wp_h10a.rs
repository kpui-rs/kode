// @author kongweiguang
#![deny(unsafe_code)]

//! WP-H10a `FramePlan` geometry and wiring regression tests (`BUG-H-R2-01..03`, `A06`, `R2-06`).

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_git::{RebaseAction, RebasePlan, RebasePlanItem};
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Size, WindowId};
use kpui::types::Px;

use super::find_card::{FIND_CARD_KEY, FindCardGeometry};
use super::helpers::visible_editor_columns_for_surface_width;
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::emit::overlays::interactive_rebase::InteractiveRebaseState;
use crate::workbench_app::messages::reduce_w10::{W10Msg, reduce_w10_for_test};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::quick_open::commands_catalog::COMMANDS;

const MOD_CONTROL: u16 = 2;
const VK_F: u32 = 0x46;

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-h10a-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

#[test]
fn wp_h10a_find_card_stays_strictly_inside_editor_card_at_1280x820() {
    let dir = make_temp_dir("find-bounds");
    fs::write(dir.join("main.rs"), "fn alpha() {}\nfn beta() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));

    let editor_rect = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .find(|q| q.bounds[2] >= 700.0 && q.bounds[2] <= 1150.0 && q.bounds[3] >= 500.0)
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected editor card quad at 1280x820"));
    let find_geom = FindCardGeometry::compute(editor_rect[2], false, 1, 0);
    let find_left = editor_rect[0] + find_geom.x;
    let find_right = find_left + find_geom.width;
    assert!(
        find_left >= editor_rect[0] + 8.0 - 1.0,
        "find left escaped: left={find_left} vs editor={editor_rect:?}"
    );
    assert!(
        find_right <= editor_rect[0] + editor_rect[2] - 16.0 + 1.0,
        "find right escaped: right={find_right} vs editor={editor_rect:?}"
    );
    assert!(
        find_right <= 1280.0,
        "find card clipped past window edge: right={find_right}"
    );

    // Also verify Ctrl+F opens find state cleanly and stays inside the computed bounds.
    let controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    let _ = state
        .controller
        .borrow_mut()
        .open_file_at("main.rs", 1, 1);
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: VK_F,
            pressed: true,
            modifiers: MOD_CONTROL,
        },
    ));
    assert!(state.shell.w6.find_replace.open);
    let _ = FIND_CARD_KEY;

    let narrow = FindCardGeometry::compute(320.0, false, 1, 0);
    assert!(narrow.x >= 8.0);
    assert!(narrow.x + narrow.width <= 320.0 - 16.0 + 0.5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_markdown_split_keeps_right_stripe_inside_1280_and_clamps_columns() {
    let dir = make_temp_dir("md-split");
    let long_line = "x".repeat(220);
    let md = format!("# Title\n\n{long_line}\n\n- [x] done\n");
    fs::write(dir.join("README.md"), &md).unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("README.md");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(Command::decode(Command::PreviewModeSplit.raw()))
        .unwrap_or_else(|e| panic!("{e}"));

    let offenders: Vec<[f32; 4]> = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .filter(|q| q.bounds[0] + q.bounds[2] > 1281.0)
        .map(|q| q.bounds)
        .take(5)
        .collect();
    let huge: Vec<[f32; 4]> = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .filter(|q| q.bounds[0] + q.bounds[2] > 3000.0)
        .map(|q| q.bounds)
        .take(5)
        .collect();
    let max_right = session
        .runtime
        .frame_plan()
        .quads()
        .iter()
        .map(|q| q.bounds[0] + q.bounds[2])
        .fold(0.0_f32, f32::max);
    assert!(
        max_right <= 1281.0,
        "Markdown Split pushed content off right edge: max_right={max_right}, offenders={offenders:?}, huge={huge:?}"
    );
    assert!(visible_editor_columns_for_surface_width(450.0) < 60);
    assert!(
        visible_editor_columns_for_surface_width(450.0)
            < visible_editor_columns_for_surface_width(920.0)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_interactive_rebase_routes_mutate_plan_and_confirm() {
    let dir = make_temp_dir("rebase");
    let controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    let plan = RebasePlan {
        base_oid: "0000000000000000000000000000000000000000".to_owned(),
        items: vec![
            RebasePlanItem {
                oid: "1111111111111111111111111111111111111111".to_owned(),
                short_oid: "1111111".to_owned(),
                original_subject: "first".to_owned(),
                edited_message: None,
                author: "dev".to_owned(),
                action: RebaseAction::Pick,
                pushed: false,
            },
            RebasePlanItem {
                oid: "2222222222222222222222222222222222222222".to_owned(),
                short_oid: "2222222".to_owned(),
                original_subject: "second".to_owned(),
                edited_message: None,
                author: "dev".to_owned(),
                action: RebaseAction::Pick,
                pushed: false,
            },
        ],
    };
    state.shell.w6.rebase_dialog = Some(InteractiveRebaseState::new(plan));

    reduce_w10_for_test(&mut state, W10Msg::RebaseCycleAction(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state
            .shell
            .w6
            .rebase_dialog
            .as_ref()
            .and_then(|d| d.plan.items.get(1))
            .map(|i| i.action),
        Some(RebaseAction::Reword)
    );
    reduce_w10_for_test(&mut state, W10Msg::RebaseMoveUp(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state
            .shell
            .w6
            .rebase_dialog
            .as_ref()
            .and_then(|d| d.plan.items.first())
            .map(|i| i.short_oid.as_str()),
        Some("2222222")
    );
    reduce_w10_for_test(&mut state, W10Msg::RebaseConfirm(0))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.rebase_dialog.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_command_palette_uses_canonical_idea_shortcut_hints() {
    for stale in [
        "Ctrl+P",
        "Ctrl+Shift+O",
        "Ctrl+H",
        "Ctrl+W",
        "Ctrl+,",
        "Ctrl+B",
        "Ctrl+J",
    ] {
        assert!(
            !COMMANDS.iter().any(|c| c.shortcut == stale),
            "stale non-IDEA shortcut hint remained in catalog: {stale}"
        );
    }
    for expected in [
        "Ctrl+Shift+N",
        "Ctrl+F12",
        "Ctrl+R",
        "Ctrl+F4",
        "Ctrl+Alt+S",
        "Alt+1",
        "Alt+7",
        "Alt+9",
        "Alt+6",
        "Alt+F12",
    ] {
        assert!(
            COMMANDS.iter().any(|c| c.shortcut == expected),
            "missing canonical IDEA shortcut hint in catalog: {expected}"
        );
    }
}
