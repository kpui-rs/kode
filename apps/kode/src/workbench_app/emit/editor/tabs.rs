// @author kongweiguang
#![deny(unsafe_code)]

//! `32px` underline tab bar emission with `2px` focus/inactive indicators, edge fades, and toggles.

mod window;

pub(crate) use self::window::{
    TAB_RAIL_DRAG_BEGIN_TAG, TAB_RAIL_DRAG_END, TAB_RAIL_DRAG_OVER_TAG, TAB_RAIL_SCROLL_LEFT,
    TAB_RAIL_SCROLL_RIGHT, fit_tab_label_chars, hidden_tabs, max_tab_label_chars,
    pack_tab_rail_action, visible_tab_window, visible_tab_window_with_offset,
};
use self::window::ordered_tabs;
use self::window::{tab_rail_budget_px, truncate_tab_label};

use kpui::prelude::{BoundAction, IconId, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{RenderContext, command_action, icon_button_a11y, icon_source_button_a11y};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::TabView;
use crate::workbench_app::tabs_state::PreviewMode;

/// Semantic key prefix for the active tab's bottom `2px` underline indicator.
pub(crate) const TAB_UNDERLINE_CHILD: u64 = 1;
/// Semantic key prefix for the `24px` left/right edge fade slots.
pub(crate) const TAB_FADE_LEFT_KEY: u64 = 999_991;
pub(crate) const TAB_FADE_RIGHT_KEY: u64 = 999_992;
/// Semantic key prefix for the Markdown 3-icon `[Source | Split | Preview]` segmented track.
pub(crate) const PREVIEW_SEG_TRACK_KEY: u64 = 10;

/// Emits the complete `32px` tab bar: `[<][>] | tabs + 24px fade | [v] [Src|Split|Prev] [+] [split]`.
pub(super) fn emit_tabbar_v5(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let tab_ui = &context.shell.w6.tabs_ui;
    let can_back = tab_ui.nav_history.can_go_back();
    let can_fwd = tab_ui.nav_history.can_go_forward();
    writer.begin_container(node, context.styles.shell.editor.tabbar);
    let tabbar_a11y = tr("editor-tabbar-a11y");
    writer.a11y(SemanticRole::Tab, &tabbar_a11y);
    {
        emit_history_nav(writer, context, node.child(20), (can_back, can_fwd));
        writer.begin_container(node.child(21), context.styles.shell.editor.tab_divider);
        writer.end();
        emit_tab_rail(writer, context, node.child(1), true);
        emit_tab_actions(writer, context, node.child(2));
    }
    writer.end();
}

fn emit_history_nav(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    enabled: (bool, bool),
) {
    let (can_back, can_fwd) = enabled;
    let back_style = if can_back {
        context.styles.shell.editor.tab_nav_btn
    } else {
        context.styles.shell.editor.tab_nav_btn_disabled
    };
    let fwd_style = if can_fwd {
        context.styles.shell.editor.tab_nav_btn
    } else {
        context.styles.shell.editor.tab_nav_btn_disabled
    };
    let back_fg = if can_back {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    let fwd_fg = if can_fwd {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    let back_lbl = tr("common-back");
    icon_button_a11y(writer, node.child(1), back_style, IconId::ArrowLeft, back_fg, command_action(context, Command::TabHistoryBack), (SemanticRole::Button, &back_lbl));
    let fwd_lbl = tr("common-forward");
    icon_button_a11y(writer, node.child(2), fwd_style, IconId::ArrowRight, fwd_fg, command_action(context, Command::TabHistoryForward), (SemanticRole::Button, &fwd_lbl));
}

/// Emits visible tabs separated by `1x16` dividers (hidden next to active/hovered) and edge fades.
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
            let ordered_owned = ordered_tabs(&context.view.tabs, &tab_ui.tab_order_override);
            let tab_count = ordered_owned.len().max(1);
            let label_cap = max_tab_label_chars(context.viewport.width.0, tab_count);
            let available = tab_rail_budget_px(context);
            let manual_offset = (tab_ui.scroll_offset > 0).then_some(tab_ui.scroll_offset);
            let (range, hidden) =
                visible_tab_window_with_offset(&ordered_owned, available, label_cap, manual_offset);
            let left_fade = range.start > 0;
            let right_fade = range.end < ordered_owned.len();
            if left_fade {
                let lbl = tr("common-tabs-scroll-left");
                icon_button_a11y(writer, rail_node.child(TAB_FADE_LEFT_KEY), context.styles.shell.editor.tab_fade_left, IconId::ChevronLeft, context.styles.text.muted, context.routes.tab_rail_action.bind(TAB_RAIL_SCROLL_LEFT), (SemanticRole::Button, &lbl));
            }
            let hovered = tab_ui.hovered_tab;
            let slice = &ordered_owned[range];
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
                let per_tab_cap = if tab.active {
                    fit_tab_label_chars(&tab.label, label_cap, available)
                } else {
                    label_cap
                };
                emit_tab_in_pane(
                    writer,
                    context,
                    tab,
                    rail_node,
                    per_tab_cap,
                    pane_focused,
                    Some(context.routes.open_tab_menu.bind(tab.view_id.raw())),
                );
            }
            if context.shell.preview_active
                && context.view.diff.is_none()
                && let Some(label) = context.view.preview_tab_label.as_deref()
            {
                emit_preview_tab(writer, context, label, rail_node.child(997_000));
            }
            if let Some(diff) = &context.view.diff {
                emit_diff_tab(writer, context, diff, rail_node.child(998_000));
            }
            if right_fade || hidden > 0 {
                let lbl = tr("common-tabs-scroll-right");
                icon_button_a11y(writer, rail_node.child(TAB_FADE_RIGHT_KEY), context.styles.shell.editor.tab_fade_right, IconId::ChevronRight, context.styles.text.muted, context.routes.tab_rail_action.bind(TAB_RAIL_SCROLL_RIGHT), (SemanticRole::Button, &lbl));
            }
        },
    );
}

/// Emits `[v]` overflow, Markdown 3 pure-icon `[Source | Split | Preview]`, `[+]`, and `[split]`.
fn emit_tab_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.container(node, context.styles.shell.editor.tab_actions, |writer| {
        let overflow_lbl = tr("editor-tab-overflow");
        icon_button_a11y(writer, node.child(1), context.styles.shell.editor.tab_nav_btn, IconId::ChevronDown, context.styles.text.muted, command_action(context, Command::ToggleTabOverflow), (SemanticRole::Button, &overflow_lbl));
        if let Some(active_tab) = context.view.tabs.iter().find(|tab| tab.active)
            && active_tab.markdown
        {
            emit_markdown_preview_toggle(writer, context, node.child(PREVIEW_SEG_TRACK_KEY), active_tab);
        }
        let new_tab_lbl = tr("editor-tab-new");
        icon_button_a11y(writer, node.child(4), context.styles.shell.editor.tab_nav_btn, IconId::Plus, context.styles.text.muted, command_action(context, Command::NewTab), (SemanticRole::Button, &new_tab_lbl));
        let split_lbl = tr("editor-tab-split");
        icon_source_button_a11y(writer, node.child(5), context.styles.shell.editor.tab_nav_btn, KodeIcon::DiffSideBySide.source(), context.styles.text.muted, command_action(context, Command::SplitEditor), (SemanticRole::Button, &split_lbl));
    });
}

/// Emits the pure-icon 3-segment `[Source | Split | Preview]` toggle without text labels.
fn emit_markdown_preview_toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    track_node: NodeKey,
    active_tab: &TabView,
) {
    let editor_w = tab_rail_budget_px(context) + 120.0;
    let split_allowed = PreviewMode::is_split_allowed(editor_w);
    let stored = context
        .shell
        .w6
        .tabs_ui
        .preview_mode_for(active_tab.view_id.raw(), &active_tab.path)
        .unwrap_or(PreviewMode::Split);
    let effective = if context.shell.preview_active {
        PreviewMode::Preview
    } else {
        stored.effective_for_width(editor_w)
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

/// Emits one tab with a `2.0px` bottom `tab_underline`, italic preview, and pinned/dirty slot.
pub(super) fn emit_tab_in_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: NodeKey,
    label_cap: usize,
    pane_focused: bool,
    secondary_action: Option<BoundAction>,
) {
    let node = parent.child(tab.view_id.raw());
    let tab_ui = &context.shell.w6.tabs_ui;
    let preview_tab_active =
        context.shell.preview_active && context.view.preview_tab_label.is_some();
    let is_active = tab.active && context.view.diff.is_none() && !preview_tab_active;
    let is_pinned = tab_ui.is_pinned(tab.view_id.raw());
    let is_preview = tab_ui.is_preview(tab.view_id.raw());
    let is_hovered = tab_ui.hovered_tab == Some(tab.view_id.raw());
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
    window::apply_locked_tab_width(writer, tab_ui.scroll.locked_tab_width_px);
    writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
    attach_tab_drag_routes(writer, context, tab.view_id.raw());
    writer.a11y(SemanticRole::TabItem, &localized_label);
    if let Some(action) = secondary_action {
        writer.on_secondary_click(action);
    }
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
                context.shell.settings.v5.icon_theme.as_str(),
                context.styles,
                &tab.label,
                crate::icons::file_icons::EntryKind::File,
            );
            writer.icon_source(node.child(3), icon_src, icon_style);
            if let Some(rename) = renaming {
                writer.begin_container(node.child(4), context.styles.shell.editor.rename_input);
                writer.text_styled(node.child(4).child(1), context.styles.text.body, &rename.draft);
                writer.end();
            } else {
                let label_style = if is_preview {
                    context.styles.shell.editor.tab_label_italic
                } else {
                    context.styles.shell.editor.tab_label
                };
                writer.text_styled(node.child(4), label_style, &display_label);
            }
            emit_right_slot(
                writer,
                context,
                node.child(5),
                tab,
                (is_pinned, is_hovered),
            );
        },
    );
    // Bottom 2.0px tab_underline: 100% accent when pane focused, 50% dimmed when inactive.
    let underline = if is_active && pane_focused {
        context.styles.shell.editor.tab_accent
    } else if is_active {
        context.styles.shell.editor.tab_accent_inactive
    } else {
        context.styles.shell.editor.tab_accent_idle
    };
    writer.begin_container(node.child(TAB_UNDERLINE_CHILD), underline);
    writer.end();
    writer.end();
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
            writer.begin_container(slot_node.child(1), context.styles.shell.editor.tab_dirty_dot);
            writer.end();
            writer.end();
        } else {
            let localized_label = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
            let pinned_lbl = tr_args("editor-tab-pinned", &[("name", kode_core::i18n::ArgValue::Str(&localized_label))]);
            icon_button_a11y(
                writer,
                slot_node,
                context.styles.shell.editor.tab_close,
                IconId::Tag,
                context.styles.text.accent,
                context.routes.activate_tab.bind(tab.view_id.raw()),
                (SemanticRole::Button, &pinned_lbl),
            );
        }
        return;
    }
    let localized_label = crate::workbench_app::i18n::display_tab_label(&tab.path, &tab.label);
    let close_lbl = tr_args("editor-tab-close", &[("name", kode_core::i18n::ArgValue::Str(&localized_label))]);
    if tab.dirty && !is_hovered {
        writer.begin_container(slot_node, context.styles.shell.editor.tab_close);
        writer.on_click(context.routes.close_tab.bind(tab.view_id.raw()));
        writer.a11y(SemanticRole::Button, &close_lbl);
        writer.begin_container(slot_node.child(1), context.styles.shell.editor.tab_dirty_dot);
        writer.end();
        writer.end();
    } else {
        icon_button_a11y(
            writer,
            slot_node,
            context.styles.shell.editor.tab_close,
            IconId::Close,
            context.styles.text.inherit_sm,
            context.routes.close_tab.bind(tab.view_id.raw()),
            (SemanticRole::Button, &close_lbl),
        );
    }
}

/// Emits the active Diff tab with its `2.0px` bottom `tab_underline`.
pub(super) fn emit_diff_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    node: NodeKey,
) {
    let file_name = diff.path.rsplit(['/', '\\']).next().unwrap_or(&diff.path);
    let raw_diff_lbl = tr_args("editor-diff-tab-label", &[("name", kode_core::i18n::ArgValue::Str(file_name))]);
    let label = truncate_tab_label(&raw_diff_lbl, 28);
    writer.begin_container(node, context.styles.shell.editor.tab_active);
    writer.a11y(SemanticRole::TabItem, &label);
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon_source(
                node.child(3),
                KodeIcon::DiffSideBySide.source(),
                context.styles.text.accent,
            );
            writer.text_styled(node.child(4), context.styles.shell.editor.tab_label, &label);
            let close_lbl = tr_args("editor-tab-close", &[("name", kode_core::i18n::ArgValue::Str(&label))]);
            icon_button_a11y(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                IconId::Close,
                context.styles.text.inherit_sm,
                super::super::common::g3_action(
                    context,
                    crate::workbench_app::messages::G3Command::DiffClose,
                ),
                (SemanticRole::Button, &close_lbl),
            );
        },
    );
    writer.begin_container(node.child(TAB_UNDERLINE_CHILD), context.styles.shell.editor.tab_accent);
    writer.end();
    writer.end();
}

/// Emits an active tab for non-buffer previews (image, SVG, CSV, binary) with close button.
pub(super) fn emit_preview_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    raw_name: &str,
    node: NodeKey,
) {
    let label = truncate_tab_label(raw_name, 28);
    writer.begin_container(node, context.styles.shell.editor.tab_active);
    writer.a11y(SemanticRole::TabItem, &label);
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon(node.child(3), IconId::Preview, context.styles.text.accent);
            writer.text_styled(node.child(4), context.styles.shell.editor.tab_label, &label);
            let close_lbl = tr_args("editor-tab-close", &[("name", kode_core::i18n::ArgValue::Str(&label))]);
            icon_button_a11y(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                IconId::Close,
                context.styles.text.inherit_sm,
                command_action(context, Command::ClosePreview),
                (SemanticRole::Button, &close_lbl),
            );
        },
    );
    writer.begin_container(node.child(TAB_UNDERLINE_CHILD), context.styles.shell.editor.tab_accent);
    writer.end();
    writer.end();
}
