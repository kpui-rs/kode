// @author kongweiguang
#![deny(unsafe_code)]

//! Settings titlebar, breadcrumb history header, and fixed footer action bar.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::RenderContext;
use super::schema::{CATEGORY_KEYS, SettingsPageId};
use super::widgets;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};

/// Emits the `36px` titlebar with the app icon, localized title, and safe Cancel close button.
pub(super) fn titlebar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let title = format!(
        "{} – {}",
        tr("settings-window-title"),
        project_name(context.workspace_root)
    );
    writer.container(node, context.styles.shell.settings.titlebar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.title_group,
            |writer| {
                writer.icon_source(
        node.child(1).child(1),
        KodeIcon::Settings.source(),
        context.styles.text.muted,
    );
                writer.text_styled(
                    node.child(1).child(2),
                    context.styles.shell.settings.title_text,
                    &title,
                );
            },
        );
        let close = node.child(2);
        writer.begin_container(close, context.styles.shell.settings.title_close);
        writer.on_click(route(context, actions::CANCEL));
        writer.a11y(SemanticRole::Button, &tr("settings-close"));
        writer.icon_source(close.child(1), KodeIcon::Close.source(), context.styles.text.body);
        writer.end();
    });
}

/// Emits a bold left breadcrumb and right-aligned Back/Forward history controls.
pub(super) fn breadcrumb(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
) {
    let nav = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .map(|session| &session.navigation);
    writer.container(node, context.styles.shell.settings.breadcrumb, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.breadcrumb_left,
            |writer| {
                let category_label = tr(CATEGORY_KEYS[page.category()]);
                let page_label = tr(page.label_key());
                if category_label != page_label {
                    writer.text_styled(
                        node.child(1).child(1),
                        context.styles.text.muted,
                        &category_label,
                    );
                    writer.text_styled(node.child(1).child(2), context.styles.text.dim, ">");
                }
                writer.text_styled(
                    node.child(1).child(3),
                    context.styles.shell.settings.breadcrumb_page,
                    &page_label,
                );
            },
        );
        writer.container(
            node.child(2),
            context.styles.shell.settings.header_group,
            |writer| {
                history_button(
                    writer,
                    context,
                    node.child(2).child(1),
                    KodeIcon::ArrowLeft,
                    &tr("settings-history-back"),
                    nav.is_some_and(|n| n.cursor > 0),
                    actions::BACK,
                );
                history_button(
                    writer,
                    context,
                    node.child(2).child(2),
                    KodeIcon::ArrowRight,
                    &tr("settings-history-forward"),
                    nav.is_some_and(|n| n.cursor + 1 < n.history.len()),
                    actions::FORWARD,
                );
            },
        );
    });
}

/// Emits the fixed footer with Open JSON on the left and dialog action buttons on the right.
pub(super) fn footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let dirty = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .is_some_and(|session| session.is_dirty());
    let open_json_label = tr("settings-footer-open-json");
    let font_px = crate::workbench_app::chrome::tokens::font_scale().base().0;
    let open_json_w =
        (crate::workbench_app::font_metrics::text_width_px(&open_json_label, font_px) + 32.0)
            .ceil()
            .max(96.0);
    writer.container(node, context.styles.shell.settings.footer, |writer| {
        let link = node.child(1);
        writer.begin_container(link, context.styles.shell.settings.footer_link);
        if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
            open_json_w,
            0.0,
            0.0,
            0.0,
            kpui::prelude::LayoutOverrideFlags::FIXED_W,
        ) {
            writer.set_layout_override(ov);
        }
        writer.on_click(widgets::h3_action(context, SettingsH3Action::OpenJson));
        writer.a11y(SemanticRole::Button, &open_json_label);
        writer.text_styled(link.child(1), context.styles.text.muted, &open_json_label);
        writer.end();
        writer.container(
            node.child(2),
            context.styles.shell.settings.header_group,
            |writer| {
                button(
                    writer,
                    context,
                    node.child(3),
                    &tr("settings-footer-ok"),
                    ButtonKind::Primary,
                    actions::OK,
                );
                button(
                    writer,
                    context,
                    node.child(4),
                    &tr("settings-footer-cancel"),
                    ButtonKind::Normal,
                    actions::CANCEL,
                );
                button(
                    writer,
                    context,
                    node.child(5),
                    &tr("settings-footer-apply"),
                    ButtonKind::normal(dirty),
                    actions::APPLY,
                );
            },
        );
    });
}

/// Emits one `FitContent` action/banner button bound to a settings route.
pub(super) fn action_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    kind: ButtonKind,
    action: u64,
) {
    button(writer, context, node, label, kind, action);
}

/// Describes button emphasis and interaction as one valid state.
#[derive(Clone, Copy)]
pub(super) enum ButtonKind {
    Disabled,
    Normal,
    Primary,
}

impl ButtonKind {
    /// Derives a neutral button state from the availability of its action.
    pub(super) fn normal(enabled: bool) -> Self {
        if enabled {
            Self::Normal
        } else {
            Self::Disabled
        }
    }
}

/// Disabled buttons expose no action and use muted text so an unchanged draft cannot be applied.
fn button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    kind: ButtonKind,
    action: u64,
) {
    let enabled = !matches!(kind, ButtonKind::Disabled);
    let primary = matches!(kind, ButtonKind::Primary);
    let style = if !enabled {
        context.styles.shell.settings.footer_secondary_disabled
    } else if primary {
        context.styles.shell.settings.footer_primary
    } else {
        context.styles.shell.settings.footer_secondary
    };
    writer.begin_container(node, style);
    if enabled {
        writer.on_click(route(context, action));
    }
    writer.a11y(SemanticRole::Button, label);
    let color = if !enabled {
        context.styles.text.dim
    } else if primary {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(1), color, label);
    writer.end();
}

/// Emits one fixed-size 16px vector history arrow while preserving its disabled affordance.
pub(super) fn history_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    enabled: bool,
    action: u64,
) {
    writer.begin_container(node, context.styles.shell.settings.history_btn);
    if enabled {
        writer.on_click(route(context, action));
    }
    writer.a11y(SemanticRole::Button, label);
    let color = if enabled {
        context.styles.text.body
    } else {
        context.styles.text.dim
    };
    writer.icon_source(node.child(1), icon.source(), color);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        16.0,
        16.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

/// Derives the project display name from the active workspace root without allocations upstream.
fn project_name(root: &str) -> String {
    let cleaned = kode_core::strip_verbatim_prefix(root);
    let trimmed = cleaned.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("Kode")
        .to_owned()
}

/// Shares the existing compact route instead of creating another registry domain.
fn route(context: &RenderContext<'_>, raw: u64) -> BoundAction {
    context.routes.settings_h3.bind(raw)
}
