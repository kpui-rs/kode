// @author kongweiguang

//! Interactive Rebase modal dialog (`640x460`), single-key actions (`p/r/e/s/f/d`), and warnings.

use kode_git::{RebaseAction, RebasePlan};
use kpui::prelude::{
    LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter,
};

use super::super::common::{RenderContext, command_action, spacer};
use crate::workbench_app::messages::Command;

pub(crate) use crate::workbench_app::chrome::tokens::{REBASE_DIALOG_H_PX, REBASE_DIALOG_W_PX};

/// Interactive dialog state holding the ordered plan, active row selection, and validation error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InteractiveRebaseState {
    pub(crate) plan: RebasePlan,
    pub(crate) selected_row: usize,
    pub(crate) validation_error: Option<String>,
}

#[allow(dead_code, reason = "Interactive rebase keyboard/state methods invoked on open dialog")]
impl InteractiveRebaseState {
    /// Creates a new dialog state selecting row 0 and computing initial validation status.
    #[must_use]
    pub(crate) fn new(plan: RebasePlan) -> Self {
        let validation_error = plan.validate().err().map(|e| e.to_string());
        Self {
            plan,
            selected_row: 0,
            validation_error,
        }
    }

    /// Handles single-key rebase shortcuts (`p/r/e/s/f/d`) on the active row.
    pub(crate) fn handle_action_key(&mut self, ch: char) -> bool {
        let Some(action) = RebaseAction::from_key(ch) else {
            return false;
        };
        self.plan.set_action(self.selected_row, action);
        self.revalidate();
        true
    }

    /// Handles `Alt+Up` (`-1`) and `Alt+Down` (`+1`) row reordering.
    pub(crate) fn handle_move_key(&mut self, delta: isize) -> bool {
        if let Some(next_idx) = self.plan.move_item(self.selected_row, delta) {
            self.selected_row = next_idx;
            self.revalidate();
            return true;
        }
        false
    }

    /// Returns whether the `Start Rebasing` button may be activated.
    #[must_use]
    pub(crate) fn can_start(&self) -> bool {
        self.validation_error.is_none()
    }

    /// Recomputes plan validation after an action or ordering mutation.
    pub(crate) fn revalidate(&mut self) {
        self.validation_error = self.plan.validate().err().map(|e| e.to_string());
    }
}

/// Optional route hooks wired by Integration Owner for Interactive Rebase dialog actions.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InteractiveRebaseRoutes {
    pub(crate) select_row: Option<Route<u64>>,
    pub(crate) cycle_action: Option<Route<u64>>,
    pub(crate) move_up: Option<Route<u64>>,
    pub(crate) move_down: Option<Route<u64>>,
    pub(crate) confirm: Option<Route<u64>>,
    pub(crate) cancel: Option<kpui::prelude::BoundAction>,
}

/// Emits the `640x460` Interactive Rebase modal dialog with pushed-commit warning banner.
pub(crate) fn emit_interactive_rebase_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &InteractiveRebaseState,
    routes: InteractiveRebaseRoutes,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, controls.scrim);
    super::mark_scrim_a11y(writer);
    if let Some(cancel) = routes.cancel {
        writer.on_click(cancel);
    }
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    if let Ok(ov) = LayoutOverride::new_checked(
        REBASE_DIALOG_W_PX,
        REBASE_DIALOG_H_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(command_action(context, Command::Noop));

    let title = crate::workbench_app::i18n::tr("common-rebase-title");
    writer.text_styled(dialog.child(1), context.styles.text.title, &title);

    let pushed = state.plan.pushed_count();
    if pushed > 0 {
        let warning = crate::workbench_app::i18n::tr_args(
            "common-rebase-pushed-warning",
            &[("count", kode_core::i18n::ArgValue::Int(pushed as i64))],
        );
        writer.container(dialog.child(2), styles.log_options_bar, |w| {
            w.text_styled(dialog.child(2).child(1), context.styles.text.warn, &warning);
        });
    }

    let list = dialog.child(3);
    writer.container(list, styles.log_center_pane, |w| {
        for (idx, item) in state.plan.items.iter().enumerate() {
            emit_rebase_row(w, context, list.child(100 + idx as u64), idx, item, state.selected_row, routes);
        }
    });

    if let Some(err) = state.validation_error.as_deref() {
        writer.text_styled(dialog.child(4), context.styles.text.error, err);
    }

    emit_rebase_footer(writer, context, dialog.child(5), state, routes);
    writer.end();
    writer.end();
}

fn emit_rebase_row(
    w: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    idx: usize,
    item: &kode_git::RebasePlanItem,
    selected_row: usize,
    routes: InteractiveRebaseRoutes,
) {
    let styles = &context.styles.shell.git_diff;
    let is_selected = idx == selected_row;
    let is_dark = context.shell.theme == crate::workbench_app::theme::UiTheme::Dark;
    let secondary_fg = if is_selected && is_dark {
        context.styles.text.body
    } else if is_selected {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    let row_style = if is_selected {
        styles.log_row_selected
    } else {
        styles.log_row
    };
    w.begin_container(row, row_style);
    if let Some(sel) = routes.select_row {
        w.on_click(sel.bind(idx as u64));
    }
    let badge = row.child(1);
    w.begin_container(badge, styles.log_chip_active);
    if let Some(cyc) = routes.cycle_action {
        w.on_click(cyc.bind(idx as u64));
    }
    w.text_static(badge.child(1), context.styles.text.accent, item.action.label());
    w.end();
    w.text_styled(row.child(2), secondary_fg, &item.short_oid);
    let display_msg = item
        .edited_message
        .as_deref()
        .unwrap_or(&item.original_subject);
    w.text_styled(row.child(3), context.styles.text.body, display_msg);
    spacer(w, context, row.child(4));
    w.text_styled(row.child(5), secondary_fg, &item.author);
    w.end();
}

fn emit_rebase_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer: NodeKey,
    state: &InteractiveRebaseState,
    routes: InteractiveRebaseRoutes,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(footer, context.styles.shell.frame.fit_row, |w| {
        let up_btn = footer.child(1);
        w.begin_container(up_btn, styles.log_chip);
        if let Some(up) = routes.move_up {
            w.on_click(up.bind(state.selected_row as u64));
        }
        w.text_static(up_btn.child(1), context.styles.text.muted, "Alt+Up"); // I18N-ALLOW: shortcut chord
        w.end();
        let down_btn = footer.child(2);
        w.begin_container(down_btn, styles.log_chip);
        if let Some(down) = routes.move_down {
            w.on_click(down.bind(state.selected_row as u64));
        }
        w.text_static(down_btn.child(1), context.styles.text.muted, "Alt+Down"); // I18N-ALLOW: shortcut chord
        w.end();
        spacer(w, context, footer.child(3));
        let cancel_btn = footer.child(4);
        w.begin_container(cancel_btn, styles.log_chip);
        if let Some(cancel) = routes.cancel {
            w.on_click(cancel);
        }
        let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
        w.text_styled(cancel_btn.child(1), context.styles.text.body, &cancel_lbl);
        w.end();
        let start_btn = footer.child(5);
        w.begin_container(
            start_btn,
            if state.can_start() {
                styles.log_chip_active
            } else {
                styles.log_chip
            },
        );
        if state.can_start()
            && let Some(confirm) = routes.confirm
        {
            w.on_click(confirm.bind(0));
        }
        let start_lbl = crate::workbench_app::i18n::tr("common-rebase-start");
        w.text_styled(
            start_btn.child(1),
            if state.can_start() {
                context.styles.text.accent
            } else {
                context.styles.text.dim
            },
            &start_lbl,
        );
        w.end();
    });
}
