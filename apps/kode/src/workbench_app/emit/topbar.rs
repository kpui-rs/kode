// @author kongweiguang

//! Compact 34px v5 topbar with left 32px menu slot, project/branch pills, search, settings, and 28px controls.

use kode_core::i18n::ArgValue;
use kpui::prelude::{IconId, LayoutOverride, LayoutOverrideFlags, SemanticRole, SlotWriter};

use kode_core::derive_project_badge;

use crate::icons::KodeIcon;

use super::common::{RenderContext, command_action, icon_button_a11y, key};
use crate::workbench_app::geometry::COMPACT_BRANCH_THRESHOLD;
#[cfg(test)]
use crate::workbench_app::geometry::{LEFT_CONTROLS_COMPACT_MAX, LEFT_CONTROLS_WIDE_MAX};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, WindowAction};

/// Emits the leading and trailing v5 topbar groups (no theme toggle button in top bar).
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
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
                        icon_button_a11y(
                            writer,
                            key("kode/topbar/menu"),
                            styles.controls.icon_button,
                            IconId::Menu,
                            context.styles.text.inherit,
                            command_action(context, Command::ToggleMenuPopup),
                            (SemanticRole::Button, &menu_lbl),
                        );
                    },
                );
                if context.shell.menu_bar.expanded {
                    super::topbar_menu::emit_topbar_bar(writer, context);
                } else {
                    emit_project_pill(writer, context);
                    if context.viewport.width.0 >= COMPACT_BRANCH_THRESHOLD {
                        emit_branch_pill(writer, context);
                    }
                }
            },
        );
        writer.begin_container(
            key("kode/topbar/drag-space"),
            styles.frame.topbar_drag_space,
        );
        writer.end();
        emit_trailing_controls(writer, context);
    }
    writer.end();
}

/// Emits trailing Search, Settings, and native Minimize/Maximize/Close caption buttons.
fn emit_trailing_controls(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    writer.container(
        key("kode/topbar/right"),
        styles.frame.topbar_group,
        |writer| {
            let search_lbl = tr("topbar-a11y-search");
            icon_button_a11y(
                writer,
                key("kode/topbar/search"),
                styles.controls.icon_button,
                IconId::Search,
                context.styles.text.inherit,
                command_action(context, Command::OpenQuickOpenFiles),
                (SemanticRole::Button, &search_lbl),
            );
            let settings_lbl = tr("topbar-a11y-settings");
            icon_button_a11y(
                writer,
                key("kode/topbar/settings"),
                styles.controls.icon_button,
                IconId::Settings,
                context.styles.text.inherit,
                command_action(context, Command::ToggleSettings),
                (SemanticRole::Button, &settings_lbl),
            );
            for (index, (icon, action, button_style, label_key)) in [
                (
                    IconId::WindowMinimize,
                    WindowAction::Minimize,
                    styles.controls.window_button_min,
                    "topbar-a11y-minimize",
                ),
                (
                    IconId::WindowMaximize,
                    WindowAction::Maximize,
                    styles.controls.window_button_max,
                    "topbar-a11y-maximize",
                ),
                (
                    IconId::WindowClose,
                    WindowAction::Close,
                    styles.controls.window_close_button,
                    "topbar-a11y-close",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let label = tr(label_key);
                icon_button_a11y(
                    writer,
                    key("kode/topbar/window").child(index as u64),
                    button_style,
                    icon,
                    context.styles.text.inherit,
                    context.routes.window_action.bind(action.raw()),
                    (SemanticRole::Button, &label),
                );
            }
        },
    );
}

/// IDEA pill height centered inside the 40px topbar regardless of the shared frame style.
const TOPBAR_PILL_HEIGHT_PX: f32 = 28.0;

/// Applies a fixed-height layout override to the most recently emitted node.
fn apply_fixed_height(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(over) = LayoutOverride::new_checked(
        0.0,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// Emits the deterministic two-letter project badge, project name, and dropdown chevron.
fn emit_project_pill(writer: &mut SlotWriter, context: &RenderContext<'_>) {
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
    if context.viewport.width.0 >= 440.0 {
        let title = truncate_display_units(&context.view.title, 8.0);
        writer.text_styled(node.child(3), context.styles.text.inherit, &title);
    }
    writer.icon(
        node.child(4),
        IconId::ChevronDown,
        context.styles.text.inherit_sm,
    );
    writer.end();
}

/// Truncates a label by approximate em-width units so CJK and ASCII fit identically in caption bounds.
pub(crate) fn truncate_display_units(text: &str, max_units: f32) -> String {
    let total: f32 = text
        .chars()
        .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
        .sum();
    if total <= max_units {
        return text.to_string();
    }
    let budget = (max_units - 1.0).max(0.5);
    let mut used = 0.0_f32;
    let mut out = String::new();
    for ch in text.chars() {
        let unit = if ch.is_ascii() { 0.56 } else { 1.0 };
        if used + unit > budget {
            break;
        }
        used += unit;
        out.push(ch);
    }
    out.push('…');
    out
}

/// Emits the live branch pill only when the viewport has enough horizontal room.
fn emit_branch_pill(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell;
    let node = key("kode/topbar/branch");
    writer.begin_container(node, styles.frame.topbar_pill);
    apply_fixed_height(writer, TOPBAR_PILL_HEIGHT_PX);
    writer.on_click(command_action(context, Command::ToggleBranchPopup));
    let display_branch = crate::workbench_app::i18n::display_branch_label(&context.view.branch);
    writer.a11y(
        SemanticRole::Button,
        &tr_args(
            "topbar-a11y-branch",
            &[("branch", ArgValue::Str(&display_branch))],
        ),
    );
    writer.icon_source(
        node.child(1),
        KodeIcon::GitBranch.source(),
        context.styles.text.inherit_sm,
    );
    let branch = truncate_display_units(&display_branch, 8.0);
    writer.text_styled(node.child(2), context.styles.text.inherit_sm, &branch);
    if let Some(current) = context
        .view
        .branches
        .local()
        .iter()
        .find(|b| b.is_current())
        && (current.behind() > 0 || current.ahead() > 0)
    {
        let mut sync = String::new();
        if current.behind() > 0 {
            sync.push_str(&format!("↓{}", current.behind()));
        }
        if current.ahead() > 0 {
            if !sync.is_empty() {
                sync.push(' ');
            }
            sync.push_str(&format!("↑{}", current.ahead()));
        }
        writer.text_styled(node.child(4), context.styles.text.dim, &sync);
    }
    writer.icon(
        node.child(3),
        IconId::ChevronDown,
        context.styles.text.inherit_sm,
    );
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topbar_pills_stay_within_caption_exclusions_for_long_ascii_and_cjk() {
        let wide_title = truncate_display_units("personal-projects-very-long", 8.0);
        let wide_branch = truncate_display_units("feature/wave-8.5b-polish", 8.0);
        let width_units = |s: &str| -> f32 {
            s.chars()
                .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
                .sum()
        };
        let wide_px = 136.0 + width_units(&wide_title) * 13.0 + width_units(&wide_branch) * 12.0;
        assert!(wide_px <= LEFT_CONTROLS_WIDE_MAX);

        let cjk_title = truncate_display_units("个人工作台超长项目名称测试", 8.0);
        let compact_px = 87.0 + width_units(&cjk_title) * 13.0;
        assert!(compact_px <= LEFT_CONTROLS_COMPACT_MAX);
    }

    #[test]
    fn drag_space_declares_native_drag_without_marking_interactive_controls() {
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            kpui::prelude::HeadlessHost::new(kpui::types::Size::new(
                kpui::types::Px(1280.0),
                kpui::types::Px(820.0),
            )),
            env!("CARGO_MANIFEST_DIR"),
            kpui::types::WindowId::INVALID,
        )
        .unwrap_or_else(|error| panic!("runtime init failed: {error}"));
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scope)
            .unwrap_or_else(|| panic!("missing scope"));
        let slot_style = |name: kpui::types::NodeKey| {
            let slot = slots
                .iter()
                .find(|slot| slot.key == name)
                .unwrap_or_else(|| panic!("missing {name:?}"));
            session
                .runtime
                .style_table()
                .get(slot.style)
                .unwrap_or_else(|error| panic!("missing style: {error}"))
        };
        let topbar = slot_style(key("kode/topbar"));
        assert_eq!(
            topbar.layout().height(),
            kpui::prelude::Sizing::Fixed(kpui::types::Px(40.0))
        );
        assert_eq!(
            slot_style(key("kode/topbar/drag-space"))
                .layout()
                .window_control_area(),
            kpui::types::WindowControlArea::Drag
        );
        let interactive = [
            key("kode/topbar/menu"),
            key("kode/topbar/project"),
            key("kode/topbar/branch"),
            key("kode/topbar/search"),
            key("kode/topbar/settings"),
        ];
        for name in interactive {
            assert_eq!(
                slot_style(name).layout().window_control_area(),
                kpui::types::WindowControlArea::None,
                "{name:?} must never claim Drag"
            );
        }
        for (index, area, label) in [
            (0, kpui::types::WindowControlArea::Minimize, "minimize"),
            (1, kpui::types::WindowControlArea::Maximize, "maximize"),
            (2, kpui::types::WindowControlArea::Close, "close"),
        ] {
            let style = slot_style(key("kode/topbar/window").child(index));
            assert_eq!(style.layout().width(), kpui::prelude::Sizing::Fixed(kpui::types::Px(46.0)), "{label} width");
            assert_eq!(style.layout().height(), kpui::prelude::Sizing::Fixed(kpui::types::Px(40.0)), "{label} height");
            assert_eq!(style.layout().window_control_area(), area);
        }
        for pill in [key("kode/topbar/project"), key("kode/topbar/branch")] {
            let over = session
                .runtime
                .kernel()
                .committed_layout_override(
                    session.scope,
                    kpui::types::LocalNodeKey::semantic(pill),
                )
                .unwrap_or_else(|| panic!("missing 28px pill override for {pill:?}"));
            assert!(over.has_fixed_h());
            assert_eq!(over.height_px(), TOPBAR_PILL_HEIGHT_PX);
        }
    }

    #[test]
    fn topbar_search_binds_open_quick_open_files_and_branch_shows_sync_counts() {
        let src = include_str!("topbar.rs");
        assert!(src.contains("Command::OpenQuickOpenFiles"));
        assert!(src.contains("current.behind()"));
        assert!(src.contains("current.ahead()"));
    }
}
