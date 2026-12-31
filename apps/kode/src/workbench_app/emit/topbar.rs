// @author kongweiguang

//! Compact 40px desktop IDE topbar with a 28px menu slot, measured project/branch pills,
//! 28px search/settings hits, 16px icon glyphs, and 40x40 caption controls.

#[path = "topbar_layout.rs"]
mod topbar_layout;

use kode_core::i18n::ArgValue;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, SemanticRole, SlotWriter};
use kpui::render::IconSource;

use kode_core::derive_project_badge;

use crate::icons::KodeIcon;

use self::topbar_layout::{
    PillPlan, branch_aux_label, branch_display_label, branch_tooltip_label, plan_pills,
    repo_op_label_key,
};
use super::common::{RenderContext, command_action, key};
#[cfg(test)]
use crate::workbench_app::geometry::{LEFT_CONTROLS_COMPACT_MAX, LEFT_CONTROLS_WIDE_MAX};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, WindowAction};

/// Formats compact `↑A` / `↓B` tracking counts, returning `None` when both counts are zero.
#[must_use]
fn format_ahead_behind(ahead: u64, behind: u64) -> Option<String> {
    match (ahead, behind) {
        (0, 0) => None,
        (a, 0) => Some(format!("↑{a}")),
        (0, b) => Some(format!("↓{b}")),
        (a, b) => Some(format!("↑{a} ↓{b}")),
    }
}

/// Builds the compact topbar branch aux text (`↑A`, `↓B`, `↑A ↓B`, and/or active repo op).
fn topbar_branch_aux_label(context: &RenderContext<'_>) -> String {
    let mut parts = Vec::new();
    let ref_counts = context
        .view
        .git_log
        .refs
        .iter()
        .find(|entry| entry.kind == kode_git::GitRefKind::Local && entry.is_current)
        .map(|entry| (u64::from(entry.ahead), u64::from(entry.behind)));
    let counts = context
        .view
        .branches
        .local()
        .iter()
        .find(|branch| branch.is_current())
        .map(|branch| (branch.ahead(), branch.behind()))
        .filter(|&(a, b)| a > 0 || b > 0)
        .or(ref_counts)
        .unwrap_or((0, 0));
    if counts.0 == 0 && counts.1 == 0 {
        return branch_aux_label(&context.view.branches, context.view.repo_op_state);
    }
    if let Some(badge) = format_ahead_behind(counts.0, counts.1) {
        parts.push(badge);
    }
    if let Some(key) = repo_op_label_key(context.view.repo_op_state) {
        parts.push(tr(key));
    }
    parts.join(" ")
}

/// Resolves the active branch label, falling back to multi-repo `.git/HEAD` hint while loading.
fn effective_branch_label(context: &RenderContext<'_>) -> String {
    if !context.view.branch.trim().is_empty() && context.view.branch != "No repository" {
        return context.view.branch.clone();
    }
    context
        .shell
        .w6
        .git_multi
        .active_repo()
        .map(|repo| repo.branch.clone())
        .unwrap_or_default()
}

/// Returns the live `(x, width)` logical bounds of the topbar Branch pill trigger.
///
/// Reuses [`plan_pills`] so anchored popups align flush with the rendered pill across
/// arbitrary project names without duplicating width arithmetic.
#[must_use]
pub(crate) fn branch_pill_trigger_rect(context: &RenderContext<'_>) -> (f32, f32) {
    let raw_branch = effective_branch_label(context);
    let branch = branch_display_label(&raw_branch);
    let aux = topbar_branch_aux_label(context);
    let plan = plan_pills(context.viewport.width.0, &context.view.title, &branch, &aux);
    let gap = crate::workbench_app::chrome::tokens::spacing().s4().0;
    let x = crate::workbench_app::geometry::STRIPE_W + gap + plan.project_width + gap;
    (x, plan.branch_width)
}

/// Emits the leading and trailing topbar groups (menu, project, branch | search, settings, captions).
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    let raw_branch = effective_branch_label(context);
    let has_branch = !raw_branch.trim().is_empty();
    let pill_plan = (!context.shell.menu_bar.expanded).then(|| {
        let branch = branch_display_label(&raw_branch);
        let aux = topbar_branch_aux_label(context);
        (
            plan_pills(context.viewport.width.0, &context.view.title, &branch, &aux),
            aux,
        )
    });
    writer.begin_container(key("kode/topbar"), styles.frame.topbar);
    writer.a11y(SemanticRole::Toolbar, &tr("topbar-a11y-bar"));
    {
        writer.container(
            key("kode/topbar/left"),
            styles.frame.topbar_group,
            |writer| {
                writer.container(
                    key("kode/topbar/leading"),
                    styles.frame.topbar_leading,
                    |writer| {
                        let menu_lbl = tr("topbar-a11y-menu");
                        topbar_icon_button(
                            writer,
                            key("kode/topbar/menu"),
                            styles.controls.icon_button,
                            KodeIcon::Menu,
                            context.styles.text.inherit,
                            command_action(context, Command::ToggleMenuPopup),
                            (SemanticRole::Button, &menu_lbl),
                        );
                    },
                );
                if context.shell.menu_bar.expanded {
                    super::topbar_menu::emit_topbar_bar(writer, context);
                } else if let Some((plan, aux)) = pill_plan.as_ref() {
                    emit_project_pill(writer, context, plan);
                    if plan.show_branch && has_branch {
                        emit_branch_pill(writer, context, plan, aux);
                    }
                }
            },
        );
        writer.begin_container(
            key("kode/topbar/drag-space"),
            styles.frame.topbar_drag_space,
        );
        writer.on_double_click(
            context
                .routes
                .window_action
                .bind(WindowAction::Maximize.raw()),
        );
        writer.end();
        emit_trailing_controls(writer, context);
    }
    writer.end();
}

/// Emits trailing Search/Settings (28x28, 4px gap), 8px spacer, and flush 40x40 caption controls.
fn emit_trailing_controls(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    writer.container(
        key("kode/topbar/right"),
        styles.frame.topbar_caption_group,
        |writer| {
            writer.container(
                key("kode/topbar/actions"),
                styles.frame.topbar_group,
                |writer| {
                    let search_lbl = tr("topbar-a11y-search");
                    topbar_icon_button(
                        writer,
                        key("kode/topbar/search"),
                        styles.controls.icon_button,
                        KodeIcon::Search,
                        context.styles.text.inherit,
                        command_action(context, Command::OpenQuickOpenFiles),
                        (SemanticRole::Button, &search_lbl),
                    );
                    let settings_lbl = tr("topbar-a11y-settings");
                    topbar_icon_button(
                        writer,
                        key("kode/topbar/settings"),
                        styles.controls.icon_button,
                        KodeIcon::Settings,
                        context.styles.text.inherit,
                        command_action(context, Command::ToggleSettings),
                        (SemanticRole::Button, &settings_lbl),
                    );
                },
            );
            writer.begin_container(key("kode/topbar/right-spacer"), styles.frame.spacer);
            apply_fixed_width(writer, TOPBAR_ACTION_CAPTION_SPACER_PX);
            writer.end();
            writer.container(
                key("kode/topbar/captions"),
                styles.frame.topbar_caption_group,
                |writer| emit_caption_controls(writer, context),
            );
        },
    );
}

/// Emits the three flush 40x40 native window caption buttons (`0px` gap).
fn emit_caption_controls(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    let maximize = if context.shell.window_maximized {
        KodeIcon::WindowRestore
    } else {
        KodeIcon::WindowMaximize
    };
    for (index, (icon, action, button_style, label_key)) in [
        (
            KodeIcon::WindowMinimize,
            WindowAction::Minimize,
            styles.controls.window_button_min,
            "topbar-a11y-minimize",
        ),
        (
            maximize,
            WindowAction::Maximize,
            styles.controls.window_button_max,
            "topbar-a11y-maximize",
        ),
        (
            KodeIcon::WindowClose,
            WindowAction::Close,
            styles.controls.window_close_button,
            "topbar-a11y-close",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let label = tr(label_key);
        topbar_caption_button(
            writer,
            key("kode/topbar/window").child(index as u64),
            button_style,
            icon.source(),
            context.styles.text.inherit,
            context.routes.window_action.bind(action.raw()),
            (SemanticRole::Button, &label),
        );
    }
}

/// Pill height centered inside the 40px topbar regardless of the shared frame style.
const TOPBAR_PILL_HEIGHT_PX: f32 = 28.0;
/// Required visual icon size and regular interactive square in logical pixels.
const TOPBAR_ICON_SIDE_PX: f32 = 16.0;
const TOPBAR_HIT_SIDE_PX: f32 = 28.0;
/// Visual separation between `[Search][Settings]` and the flush 40x40 caption controls.
const TOPBAR_ACTION_CAPTION_SPACER_PX: f32 = 8.0;

/// Applies a fixed-width layout override to the most recently emitted node.
fn apply_fixed_width(writer: &mut SlotWriter, width_px: f32) {
    if let Ok(over) =
        LayoutOverride::new_checked(width_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(over);
    }
}

/// Applies a fixed-height layout override to the most recently emitted node.
fn apply_fixed_height(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(over) =
        LayoutOverride::new_checked(0.0, height_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(over);
    }
}

/// Applies a square layout override so glyphs hit the exact 16px visual or 28px hit target.
fn apply_square_size(writer: &mut SlotWriter, side_px: f32) {
    if let Ok(over) = LayoutOverride::new_checked(
        side_px,
        side_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// Emits a topbar icon button with a 28px hit square and a 16px visual glyph.
fn topbar_icon_button(
    writer: &mut SlotWriter,
    node: kpui::prelude::NodeKey,
    container_style: kpui::prelude::StyleId,
    icon: KodeIcon,
    icon_style: kpui::prelude::StyleId,
    action: BoundAction,
    a11y: (SemanticRole, &str),
) {
    writer.begin_container(node, container_style);
    apply_square_size(writer, TOPBAR_HIT_SIDE_PX);
    writer.on_click(action);
    writer.a11y(a11y.0, a11y.1);
    writer.icon_source(node.child(1), icon.source(), icon_style);
    apply_square_size(writer, TOPBAR_ICON_SIDE_PX);
    writer.end();
}

/// Emits a 40x40 caption button preserving its style hit box with a 16px visual glyph.
fn topbar_caption_button(
    writer: &mut SlotWriter,
    node: kpui::prelude::NodeKey,
    container_style: kpui::prelude::StyleId,
    icon: IconSource,
    icon_style: kpui::prelude::StyleId,
    action: BoundAction,
    a11y: (SemanticRole, &str),
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(a11y.0, a11y.1);
    writer.icon_source(node.child(1), icon, icon_style);
    apply_square_size(writer, TOPBAR_ICON_SIDE_PX);
    writer.end();
}

/// Keeps focused project text on body ink and unfocused text one calm step dimmer.
fn project_text_style(context: &RenderContext<'_>) -> kpui::prelude::StyleId {
    if context.shell.window_focused {
        context.styles.text.inherit
    } else {
        context.styles.text.muted
    }
}

/// Keeps branch ink at the same 12px size in both focus states to avoid layout shift.
fn branch_text_style(context: &RenderContext<'_>) -> kpui::prelude::StyleId {
    if context.shell.window_focused {
        context.styles.text.inherit_sm
    } else {
        context.styles.text.dim
    }
}

/// Emits the deterministic two-letter project badge, measured project name, and chevron.
fn emit_project_pill(writer: &mut SlotWriter, context: &RenderContext<'_>, plan: &PillPlan) {
    let styles = &context.styles.shell;
    let badge = derive_project_badge(&context.view.title);
    let badge_styles = styles.project_badges[usize::from(badge.color_slot)];
    let node = key("kode/topbar/project");
    writer.begin_container(node, styles.frame.topbar_pill);
    apply_fixed_height(writer, TOPBAR_PILL_HEIGHT_PX);
    writer.on_click(command_action(context, Command::ToggleProjectPopup));
    writer.a11y(
        SemanticRole::Button,
        &tr_args(
            "topbar-a11y-project",
            &[("title", ArgValue::Str(&context.view.title))],
        ),
    );
    writer.begin_container(node.child(1), badge_styles.container);
    writer.text_styled(node.child(2), badge_styles.text, &badge.initials);
    writer.end();
    writer.text_styled(
        node.child(3),
        project_text_style(context),
        &plan.project_text,
    );
    writer.icon_source(
        node.child(4),
        KodeIcon::ChevronDown.source(),
        branch_text_style(context),
    );
    apply_square_size(writer, TOPBAR_ICON_SIDE_PX);
    writer.end();
}

/// Emits the measured branch pill with optional upstream/operation auxiliary text.
fn emit_branch_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    plan: &PillPlan,
    aux: &str,
) {
    let styles = &context.styles.shell;
    let node = key("kode/topbar/branch");
    writer.begin_container(node, styles.frame.topbar_pill);
    apply_fixed_height(writer, TOPBAR_PILL_HEIGHT_PX);
    writer.on_click(command_action(context, Command::ToggleBranchPopup));
    let raw_branch = effective_branch_label(context);
    let multi = &context.shell.w6.git_multi;
    let full_label = if multi.is_multi_repo() {
        multi.multi_repo_tooltip()
    } else {
        branch_tooltip_label(&raw_branch, aux)
    };
    writer.a11y(
        SemanticRole::Button,
        &tr_args(
            "topbar-a11y-branch",
            &[("branch", ArgValue::Str(&full_label))],
        ),
    );
    writer.icon_source(
        node.child(1),
        KodeIcon::GitBranch.source(),
        branch_text_style(context),
    );
    apply_square_size(writer, TOPBAR_ICON_SIDE_PX);
    writer.text_styled(node.child(2), branch_text_style(context), &plan.branch_text);
    if plan.show_aux {
        writer.text_styled(node.child(4), context.styles.text.dim, aux);
    }
    writer.icon_source(
        node.child(3),
        KodeIcon::ChevronDown.source(),
        branch_text_style(context),
    );
    apply_square_size(writer, TOPBAR_ICON_SIDE_PX);
    writer.end();
}

#[cfg(test)]
pub(crate) use self::topbar_layout::plan_pills as plan_pills_for_test;

#[cfg(test)]
#[path = "topbar_tests.rs"]
mod tests;

#[cfg(test)]
mod diff_merge_tests {
    use super::*;

    #[test]
    fn topbar_ahead_behind_omits_zeros_and_formats_compactly() {
        assert_eq!(format_ahead_behind(0, 0), None);
        assert_eq!(format_ahead_behind(2, 0), Some("↑2".to_owned()));
        assert_eq!(format_ahead_behind(0, 3), Some("↓3".to_owned()));
        assert_eq!(format_ahead_behind(2, 3), Some("↑2 ↓3".to_owned()));
        assert!(plan_pills_for_test(1280.0, "kode", "main", "↑2").show_aux);
    }
}
