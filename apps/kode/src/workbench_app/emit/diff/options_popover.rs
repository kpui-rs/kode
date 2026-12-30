// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive Diff Options popover anchored under the `⚙` toolbar button.

use kode_git::{DiffViewLayout, DiffViewRow};
use kpui::kit::LocalOffset;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::toolbar::DIFF_COMPACT_TOOLBAR_H_PX;
use super::{DIFF_CMD_TOGGLE_ALL_FOLDS, DIFF_CMD_TOGGLE_OPTIONS, DIFF_CMD_TOGGLE_WORD_WRAP};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::DiffViewData;
use crate::workbench_app::emit::common::{RenderContext, command_action, g3_action, key};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, G3Command};

/// Fixed popover card width sized for localized English and Chinese option labels.
const OPTIONS_CARD_WIDTH_PX: f32 = 224.0;
/// Preferred horizontal offset aligning the menu under the `⚙` button in the Diff toolbar.
const OPTIONS_PREFERRED_X_PX: f32 = 168.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OptionState {
    Checked,
    Unchecked,
    Disabled,
}

impl OptionState {
    const fn from_checked(checked: bool) -> Self {
        if checked { Self::Checked } else { Self::Unchecked }
    }
}

/// Returns `(has_folds, any_collapsed)` so the fold menu item reflects live diff fold state.
#[must_use]
pub(super) fn fold_summary(rows: &[DiffViewRow]) -> (bool, bool) {
    let mut has_folds = false;
    let mut any_collapsed = false;
    for row in rows {
        if let DiffViewRow::UnchangedFold { expanded, .. } = row {
            has_folds = true;
            if !expanded {
                any_collapsed = true;
                break;
            }
        }
    }
    (has_folds, any_collapsed)
}

/// Emits the Diff Options popover with click-outside dismissal when `shell.diff_options_open` is set.
pub(super) fn emit_if_open(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    if !context.shell.diff_options_open {
        return;
    }
    let vp_w = context.viewport.width.0.max(240.0);
    let vp_h = context.viewport.height.0.max(120.0);
    let side_w = if context.left_visible { 240.0 } else { 0.0 }
        + if context.right_visible { 240.0 } else { 0.0 };
    let avail_w = (vp_w - side_w).max(OPTIONS_CARD_WIDTH_PX + 16.0);
    let card_x = OPTIONS_PREFERRED_X_PX.min((avail_w - OPTIONS_CARD_WIDTH_PX - 8.0).max(8.0));

    writer.begin_container(key("kode/diff/options_scrim"), context.styles.shell.controls.popup_scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    LocalOffset::apply_box(writer, 0.0, 0.0, vp_w, vp_h);
    writer.on_click(context.routes.command.bind(DIFF_CMD_TOGGLE_OPTIONS));

    writer.begin_container(key("kode/diff/options_menu"), context.styles.shell.controls.menu);
    LocalOffset::apply_fixed_width(writer, card_x, DIFF_COMPACT_TOOLBAR_H_PX + 2.0, OPTIONS_CARD_WIDTH_PX);
    writer.a11y(SemanticRole::Menu, &tr("git-diff-options-a11y"));
    writer.on_click(command_action(context, Command::Noop));

    emit_layout_items(writer, context, diff, node);
    writer.begin_container(node.child(4), context.styles.shell.git_diff.diff_divider_h);
    writer.end();
    emit_toggle_items(writer, context, diff, node);

    writer.end();
    writer.end();
}

fn emit_layout_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let entries = [
        (1, "git-diff-opt-side-by-side", DiffViewLayout::SideBySide, G3Command::DiffLayoutSideBySide),
        (2, "git-diff-opt-unified", DiffViewLayout::Unified, G3Command::DiffLayoutUnified),
        (3, "git-diff-opt-top-bottom", DiffViewLayout::TopBottom, G3Command::DiffLayoutTopBottom),
    ];
    for (slot, label_key, layout, cmd) in entries {
        emit_option_row(
            writer,
            context,
            node.child(slot),
            &tr(label_key),
            OptionState::from_checked(diff.layout == layout),
            g3_action(context, cmd),
        );
    }
}

fn emit_toggle_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    emit_option_row(
        writer,
        context,
        node.child(5),
        &tr("git-diff-opt-ignore-ws"),
        OptionState::from_checked(diff.ignore_whitespace),
        g3_action(context, G3Command::DiffToggleIgnoreWhitespace),
    );
    emit_option_row(
        writer,
        context,
        node.child(6),
        &tr("git-diff-opt-soft-wrap"),
        OptionState::from_checked(diff.word_wrap),
        context.routes.command.bind(DIFF_CMD_TOGGLE_WORD_WRAP),
    );
    let (has_folds, any_collapsed) = fold_summary(&diff.rows);
    let fold_label = tr(if any_collapsed {
        "git-diff-opt-expand-unchanged"
    } else {
        "git-diff-opt-collapse-unchanged"
    });
    let fold_state = if !has_folds {
        OptionState::Disabled
    } else {
        OptionState::from_checked(!any_collapsed)
    };
    emit_option_row(
        writer,
        context,
        node.child(7),
        &fold_label,
        fold_state,
        context.routes.command.bind(DIFF_CMD_TOGGLE_ALL_FOLDS),
    );
}

fn emit_option_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    state: OptionState,
    action: BoundAction,
) {
    let fg = match state {
        OptionState::Disabled => context.styles.text.dim,
        OptionState::Checked => context.styles.text.body,
        OptionState::Unchecked => context.styles.text.muted,
    };
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    match state {
        OptionState::Disabled => {
            writer.a11y_value("disabled");
            writer.set_disabled(true);
        }
        OptionState::Checked => {
            writer.a11y_value("checked");
            writer.on_click(action);
        }
        OptionState::Unchecked => {
            writer.a11y_value("unchecked");
            writer.on_click(action);
        }
    }
    if state == OptionState::Checked {
        writer.icon_source(node.child(1), KodeIcon::Check.source(), context.styles.text.accent);
    } else {
        writer.begin_container(node.child(1), context.styles.shell.git_diff.diff_icon_btn);
        writer.end();
    }
    writer.text_styled(node.child(2), fg, label);
    writer.end();
}

#[cfg(test)]
mod scrim_a11y_unit_tests {
    use super::*;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    #[test]
    fn diff_options_scrim_exposes_region_role_not_button() {
        let dir = std::env::temp_dir().join(format!(
            "kode-w44-diff-scrim-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let run_git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        };
        std::fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
        run_git(&["init"]);
        run_git(&["config", "user.email", "test@example.com"]);
        run_git(&["config", "user.name", "Test"]);
        run_git(&["add", "main.rs"]);
        run_git(&["commit", "-m", "init"]);
        std::fs::write(dir.join("main.rs"), "fn main() { let _x = 1; }\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
        {
            let mut c = session.controller.borrow_mut();
            c.git_log_mut()
                .open_diff_path("main.rs", kode_git::DiffCompareMode::IndexVsWorktree)
                .unwrap_or_else(|e| panic!("open diff: {e}"));
            c.sync_diff_active();
        }
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::G3(
                G3Command::DiffToggleOptions,
            ))
            .unwrap_or_else(|e| panic!("toggle options: {e}"));
        let scrim = key("kode/diff/options_scrim");
        let editor = session.scopes.editor;
        let kernel = session.runtime.kernel();
        let idx = kernel
            .committed_scope_slots(editor)
            .unwrap_or(&[])
            .iter()
            .position(|slot| slot.key == scrim)
            .unwrap_or_else(|| panic!("missing diff options scrim"));
        let a11y = kernel.committed_a11y(editor, idx as u32);
        assert_eq!(
            a11y.map(|(role, _)| role),
            Some(SemanticRole::Region),
            "diff options scrim must expose SemanticRole::Region, got {a11y:?}"
        );
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
