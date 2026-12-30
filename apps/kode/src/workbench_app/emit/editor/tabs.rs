// @author kongweiguang
#![deny(unsafe_code)]

//! Flat IDEA `36px` tab bar emission with a `2px` active accent indicator, edge fades, and toggles.

mod aux_tabs;
mod measure;
mod window;

pub(crate) use self::window::{
    TAB_RAIL_DRAG_BEGIN_TAG, TAB_RAIL_DRAG_END, TAB_RAIL_DRAG_OVER_TAG, TAB_RAIL_SCROLL_LEFT,
    TAB_RAIL_SCROLL_RIGHT, fit_tab_label_chars, hidden_tabs,
    pack_tab_rail_action, split_overflow_badge_width_px, split_tab_actions_width_px,
    visible_tab_window,
};
use self::window::{hidden_tab_count, rail_window, truncate_tab_label};
use crate::workbench_app::chrome::tokens::TAB_UNDERLINE;

use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{
    RenderContext, command_action, icon_button_a11y, icon_source_button_a11y,
};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::TabView;
use crate::workbench_app::tabs_state::PreviewMode;

/// Semantic key prefix for the active tab's bottom `2px` accent indicator.
pub(crate) const TAB_UNDERLINE_CHILD: u64 = 1;
/// Height of IDEA's solid active-tab bottom accent bar (shared `2px` underline token).
pub(crate) const TAB_ACTIVE_INDICATOR_HEIGHT_PX: f32 = TAB_UNDERLINE;
/// Semantic key prefix for the Markdown 3-icon `[Source | Split | Preview]` segmented track.
pub(crate) const PREVIEW_SEG_TRACK_KEY: u64 = 10;

/// Emits the flat IDEA `36px` tab bar: `tabs + 24px fade | [v] [Src|Split|Prev] [+] [split]`.
///
/// Back/Forward navigation stays bound to `Alt+Left` / `Alt+Right` and the Navigate menu,
/// so the rail starts cleanly with the first tab like `idea-ref-4-main-shell.png`.
/// The `[v]` trigger is emitted only when this frame actually has hidden tabs.
pub(super) fn emit_tabbar_v5(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.editor.tabbar);
    let tabbar_a11y = tr("editor-tabbar-a11y");
    writer.a11y(SemanticRole::Tab, &tabbar_a11y);
    {
        emit_tab_rail(writer, context, node.child(1), true);
        emit_tab_actions(writer, context, node.child(2));
    }
    writer.end();
}

/// Returns whether an auxiliary preview tab should be rendered beside the registry tabs.
///
/// Markdown `Code | Split | Preview` switches the active Markdown tab in-place, so emitting an
/// auxiliary tab when the active tab already displays that Markdown document creates a duplicate.
pub(super) fn should_emit_aux_preview_tab(context: &RenderContext<'_>) -> bool {
    if !context.shell.preview_active
        || context.view.diff.is_some()
        || context.view.preview_tab_label.is_none()
    {
        return false;
    }
    let active_md_preview = matches!(
        context.view.preview_snapshot.as_ref(),
        Some(crate::workbench_app::preview::PreviewSnapshot::Markdown { .. })
    ) && context
        .view
        .tabs
        .iter()
        .any(|tab| tab.active && tab.markdown);
    !active_md_preview
}

/// Emits visible tabs separated by `1x16` dividers (hidden next to active/hovered).
///
/// Inline `<` / `>` arrows are intentionally omitted so tabs fill cleanly to `[v] [+] [split]`;
/// horizontal wheel scrolling remains active on the tab rail.
fn emit_tab_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    rail_node: NodeKey,
    pane_focused: bool,
) {
    writer.container(
        rail_node,
        context.styles.shell.editor.tabs_scroll,
        |writer| {
            let tab_ui = &context.shell.w6.tabs_ui;
            let window = rail_window(context);
            let hovered = tab_ui.hovered_tab;
            let label_cap = window.label_cap;
            let available = window.available;
            let slice = &window.ordered[window.range.clone()];
            let locked_cap = window::clamped_locked_tab_width(
                tab_ui.scroll.locked_tab_width_px,
                slice.len(),
                available,
            );
            for (idx, tab) in slice.iter().enumerate() {
                if idx > 0 {
                    let prev = &slice[idx - 1];
                    let adj_active_or_hover = prev.active
                        || tab.active
                        || hovered == Some(prev.view_id.raw())
                        || hovered == Some(tab.view_id.raw());
                    if !adj_active_or_hover {
                        writer.begin_container(
                            rail_node.child(700_000 + tab.view_id.raw()),
                            context.styles.shell.editor.tab_divider,
                        );
                        writer.end();
                    }
                }
                let localized =
                    crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
                let per_tab_cap = if tab.active {
                    fit_tab_label_chars(&localized, label_cap, available)
                } else {
                    label_cap
                };
                emit_tab_in_pane_with_lock(
                    writer,
                    context,
                    tab,
                    rail_node,
                    per_tab_cap,
                    pane_focused,
                    Some(context.routes.open_tab_menu.bind(tab.view_id.raw())),
                    locked_cap,
                );
            }
            if should_emit_aux_preview_tab(context)
                && let Some(label) = context.view.preview_tab_label.as_deref()
            {
                aux_tabs::emit_preview_tab(writer, context, label, rail_node.child(997_000));
            }
            if let Some(diff) = &context.view.diff {
                aux_tabs::emit_diff_tab(writer, context, diff, rail_node.child(998_000));
            }
        },
    );
}

/// Emits `[v]` overflow, Markdown 3 pure-icon `[Source | Split | Preview]`, `[+]`, and `[split]`.
fn emit_tab_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.container(node, context.styles.shell.editor.tab_actions, |writer| {
        // Only emit the `[v]` trigger when this exact frame actually hides tabs. When nothing
        // overflows the node is absent, so it cannot be clicked and can never open an empty popup.
        if hidden_tab_count(context) > 0 {
            let overflow_lbl = tr("editor-tab-overflow");
            icon_button_a11y(
                writer,
                node.child(1),
                context.styles.shell.editor.tab_nav_btn,
                KodeIcon::ChevronDown,
                context.styles.text.muted,
                command_action(context, Command::ToggleTabOverflow),
                (SemanticRole::Button, &overflow_lbl),
            );
        }
        if context.view.diff.is_none()
            && let Some(active_tab) = context.view.tabs.iter().find(|tab| tab.active)
            && active_tab.markdown
        {
            emit_markdown_preview_toggle(
                writer,
                context,
                node.child(PREVIEW_SEG_TRACK_KEY),
                active_tab,
            );
        }
        let new_tab_lbl = tr("editor-tab-new");
        icon_button_a11y(
            writer,
            node.child(4),
            context.styles.shell.editor.tab_nav_btn,
            KodeIcon::Plus,
            context.styles.text.muted,
            command_action(context, Command::NewTab),
            (SemanticRole::Button, &new_tab_lbl),
        );
        let split_lbl = tr("editor-tab-split");
        icon_source_button_a11y(
            writer,
            node.child(5),
            context.styles.shell.editor.tab_nav_btn,
            KodeIcon::DiffSideBySide.source(),
            context.styles.text.muted,
            command_action(context, Command::SplitEditor),
            (SemanticRole::Button, &split_lbl),
        );
    });
}

/// Resolves the effective Markdown preview mode using the shared live editor surface width.
pub(super) fn effective_markdown_preview_mode(
    context: &RenderContext<'_>,
    active_tab: &TabView,
) -> PreviewMode {
    let editor_w = super::helpers::compute_editor_surface_width(context);
    let stored = context
        .shell
        .w6
        .tabs_ui
        .preview_mode_for(active_tab.view_id.raw(), &active_tab.path)
        .unwrap_or(PreviewMode::Split);
    stored.effective_for_width(editor_w)
}

/// Emits the pure-icon 3-segment `[Source | Split | Preview]` toggle without text labels.
fn emit_markdown_preview_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    track_node: NodeKey,
    active_tab: &TabView,
) {
    let editor_w = super::helpers::compute_editor_surface_width(context);
    let split_allowed = PreviewMode::is_split_allowed(editor_w);
    let effective = if context.shell.preview_active {
        PreviewMode::Preview
    } else {
        effective_markdown_preview_mode(context, active_tab)
    };
    let icons = [
        (PreviewMode::Source, KodeIcon::Code.source()),
        (PreviewMode::Split, KodeIcon::DiffSideBySide.source()),
        (PreviewMode::Preview, KodeIcon::Preview.source()),
    ];
    writer.container(
        track_node,
        context.styles.shell.editor.seg_track,
        |writer| {
            for (idx, (mode, icon)) in icons.into_iter().enumerate() {
                let disabled = mode == PreviewMode::Split && !split_allowed;
                let selected = !disabled && mode == effective;
                let btn_style = if disabled {
                    context.styles.shell.editor.seg_btn_disabled
                } else if selected {
                    context.styles.shell.editor.seg_btn_active
                } else {
                    context.styles.shell.editor.seg_btn
                };
                let fg = if disabled {
                    context.styles.text.dim
                } else if selected {
                    context.styles.text.white
                } else {
                    context.styles.text.muted
                };
                let action = if disabled {
                    command_action(context, Command::Noop)
                } else {
                    match mode {
                        PreviewMode::Source => command_action(context, Command::PreviewModeSource),
                        PreviewMode::Split => command_action(context, Command::PreviewModeSplit),
                        PreviewMode::Preview => {
                            command_action(context, Command::PreviewModePreview)
                        }
                    }
                };
                let label = tr(match mode {
                    PreviewMode::Source => "editor-preview-source",
                    PreviewMode::Split => "editor-preview-split",
                    PreviewMode::Preview => "editor-preview-rendered",
                });
                icon_source_button_a11y(
                    writer,
                    track_node.child(1 + idx as u64),
                    btn_style,
                    icon,
                    fg,
                    action,
                    (SemanticRole::ToggleButton, &label),
                );
            }
        },
    );
}

/// Emits one tab with a `2px` solid bottom accent indicator, italic preview, and pinned/dirty slot.
pub(super) fn emit_tab_in_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
    pane_focused: bool,
    secondary_action: Option<BoundAction>,
) {
    emit_tab_in_pane_with_lock(
        writer,
        context,
        tab,
        parent,
        label_cap,
        pane_focused,
        secondary_action,
        context.shell.w6.tabs_ui.scroll.locked_tab_width_px,
    );
}

#[allow(clippy::too_many_arguments, reason = "Internal tab emitter with bounded lock override")]
fn emit_tab_in_pane_with_lock(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
    pane_focused: bool,
    secondary_action: Option<BoundAction>,
    locked_width_px: Option<f32>,
) {
    let node = parent.child(tab.view_id.raw());
    let tab_ui = &context.shell.w6.tabs_ui;
    let preview_tab_active = should_emit_aux_preview_tab(context);
    let is_active = tab.active && context.view.diff.is_none() && !preview_tab_active;
    let is_pinned = tab_ui.is_pinned(tab.view_id.raw());
    let is_preview = tab_ui.is_preview(tab.view_id.raw());
    let is_hovered = tab_ui.hovered_tab == Some(tab.view_id.raw());
    let is_missing = context.missing_on_disk_views.contains(&tab.view_id.raw());
    let renaming = tab_ui
        .rename
        .as_ref()
        .filter(|r| r.view_raw == tab.view_id.raw());
    let style = if is_active && pane_focused {
        context.styles.shell.editor.tab_active
    } else if is_active {
        context.styles.shell.editor.tab_active_inactive
    } else {
        context.styles.shell.editor.tab
    };
    let localized_label = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
    let display_label = truncate_tab_label(&localized_label, label_cap);
    writer.begin_container(node, style);
    window::apply_locked_tab_width(writer, locked_width_px);
    writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
    attach_tab_drag_routes(writer, context, tab.view_id.raw());
    let tab_a11y = if is_missing {
        tr_args("editor-tab-missing-on-disk", &[("name", kode_core::i18n::ArgValue::Str(&localized_label))])
    } else {
        localized_label
    };
    writer.a11y(SemanticRole::TabItem, &tab_a11y);
    if let Some(action) = secondary_action {
        writer.on_secondary_click(action);
    }
    emit_tab_inner(writer, context, node, tab, &display_label, renaming.map(|r| r.draft.as_str()), [is_preview, is_missing, is_pinned, is_hovered]);
    // Bottom 2px IDEA accent bar: 100% accent when pane focused, 50% dimmed when inactive.
    let underline = if is_active && pane_focused {
        context.styles.shell.editor.tab_accent
    } else if is_active {
        context.styles.shell.editor.tab_accent_inactive
    } else {
        context.styles.shell.editor.tab_accent_idle
    };
    writer.begin_container(node.child(TAB_UNDERLINE_CHILD), underline);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        TAB_ACTIVE_INDICATOR_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.end();
}

/// Emits the icon, label (or rename draft), optional missing-on-disk warning icon, and right slot.
fn emit_tab_inner(
    writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, tab: &TabView,
    display_label: &str, rename_draft: Option<&str>, flags: [bool; 4],
) {
    let [is_preview, is_missing, is_pinned, is_hovered] = flags;
    writer.container(node.child(2), context.styles.shell.editor.tab_content, |writer| {
        let icon_target = if tab.path.is_empty() { &tab.label } else { &tab.path };
        let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
            context.shell.settings.v5.icon_theme.as_str(),
            context.styles,
            icon_target,
            crate::icons::file_icons::EntryKind::File,
        );
        writer.icon_source(node.child(3), icon_src, icon_style);
        if let Some(draft) = rename_draft {
            writer.begin_container(node.child(4), context.styles.shell.editor.rename_input);
            writer.text_styled(node.child(4).child(1), context.styles.text.body, draft);
            writer.end();
        } else {
            let label_style = if is_preview { context.styles.shell.editor.tab_label_italic } else { context.styles.shell.editor.tab_label };
            writer.text_styled(node.child(4), label_style, display_label);
        }
        if is_missing {
            writer.icon_source(node.child(6), KodeIcon::WarningTriangle.source(), context.styles.text.warn);
        }
        emit_right_slot(writer, context, node.child(5), tab, (is_pinned, is_hovered));
    });
}

/// Binds pointer-down/enter/up drag-reorder routes onto one tab header.
fn attach_tab_drag_routes(writer: &mut SlotWriter, context: &RenderContext<'_>, view_raw: u64) {
    writer.on_pointer_down(
        context
            .routes
            .tab_rail_action
            .bind(pack_tab_rail_action(TAB_RAIL_DRAG_BEGIN_TAG, view_raw)),
    );
    writer.on_pointer_enter(
        context
            .routes
            .tab_rail_action
            .bind(pack_tab_rail_action(TAB_RAIL_DRAG_OVER_TAG, view_raw)),
    );
    writer.on_pointer_up(context.routes.tab_rail_action.bind(TAB_RAIL_DRAG_END));
}

/// Emits the reusable `16x16` right slot obeying the pinned+dirty dot rule.
fn emit_right_slot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    slot_node: NodeKey,
    tab: &TabView,
    flags: (bool, bool),
) {
    let (is_pinned, is_hovered) = flags;
    if is_pinned {
        if tab.dirty && !is_hovered {
            writer.begin_container(slot_node, context.styles.shell.editor.tab_close);
            writer.begin_container(
                slot_node.child(1),
                context.styles.shell.editor.tab_dirty_dot,
            );
            writer.end();
            writer.end();
        } else {
            let localized_label =
                crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
            let pinned_lbl = tr_args(
                "editor-tab-pinned",
                &[("name", kode_core::i18n::ArgValue::Str(&localized_label))],
            );
            icon_button_a11y(
                writer,
                slot_node,
                context.styles.shell.editor.tab_close,
                KodeIcon::Pin,
                context.styles.text.accent,
                context.routes.activate_tab.bind(tab.view_id.raw()),
                (SemanticRole::Button, &pinned_lbl),
            );
        }
        return;
    }
    let localized_label = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
    let close_lbl = tr_args(
        "editor-tab-close",
        &[("name", kode_core::i18n::ArgValue::Str(&localized_label))],
    );
    if tab.dirty && !is_hovered {
        writer.begin_container(slot_node, context.styles.shell.editor.tab_close);
        writer.on_click(context.routes.close_tab.bind(tab.view_id.raw()));
        writer.a11y(SemanticRole::Button, &close_lbl);
        writer.begin_container(
            slot_node.child(1),
            context.styles.shell.editor.tab_dirty_dot,
        );
        writer.end();
        writer.end();
    } else {
        icon_button_a11y(
            writer,
            slot_node,
            context.styles.shell.editor.tab_close,
            KodeIcon::Close,
            context.styles.text.inherit_sm,
            context.routes.close_tab.bind(tab.view_id.raw()),
            (SemanticRole::Button, &close_lbl),
        );
    }
}
