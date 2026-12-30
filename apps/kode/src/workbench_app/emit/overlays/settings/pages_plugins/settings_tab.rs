// @author kongweiguang
#![deny(unsafe_code)]

//! Plugin-contributed settings form tab inside `Settings -> Plugins`.

use kode_core::i18n::ArgValue;
use kode_core::plugins::{
    PluginContribution, PluginDescriptor, PluginSettingField, PluginSettingFieldKind,
};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::RenderContext;
use super::super::route;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::ui_scale_metrics;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::shell_state::plugins_config::{PluginSettingValue, PluginSettingsValues};

/// Returns whether an enabled plugin declares at least one configurable setting field.
#[must_use]
pub(crate) fn has_plugin_settings(desc: &PluginDescriptor) -> bool {
    desc.enabled
        && desc.manifest.contributions.iter().any(|contrib| {
            matches!(contrib, PluginContribution::SettingsSection { fields, .. } if !fields.is_empty())
        })
}

/// Returns every declared setting field in deterministic section/declaration order.
#[must_use]
pub(crate) fn flatten_plugin_fields(desc: &PluginDescriptor) -> Vec<&PluginSettingField> {
    let mut out = Vec::new();
    for contrib in &desc.manifest.contributions {
        if let PluginContribution::SettingsSection { fields, .. } = contrib {
            out.extend(fields.iter());
        }
    }
    out
}

/// Emits the live `Settings` tab form controls for the selected enabled plugin.
pub(super) fn emit_settings_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: &PluginDescriptor,
) {
    let s = &context.styles.shell.settings;
    let f = &s.form;
    let plugin_id = desc.manifest.id.as_str();
    let view = context.shell.settings.settings_view();
    let values = PluginSettingsValues::hydrate_from_jsonc(&view.jsonc_source);
    let mut flat_idx = 0_usize;
    let mut any_modified = false;

    for (sec_idx, contrib) in desc.manifest.contributions.iter().enumerate() {
        let PluginContribution::SettingsSection { title, fields, .. } = contrib else {
            continue;
        };
        if fields.is_empty() {
            continue;
        }
        let sec_node = node.child(100 + sec_idx as u64);
        writer.container(sec_node, s.grid_col, |writer| {
            writer.container(sec_node.child(1), f.section_header_row, |writer| {
                writer.text_styled(sec_node.child(1).child(1), f.section_title, title);
                writer.container(sec_node.child(1).child(2), f.section_rule, |_| {});
            });
            for field in fields {
                if values.is_modified(plugin_id, field) {
                    any_modified = true;
                }
                emit_field_row(
                    writer,
                    context,
                    node.child(200 + flat_idx as u64),
                    plugin_id,
                    field,
                    flat_idx,
                    &values,
                );
                flat_idx += 1;
            }
        });
    }

    if any_modified {
        let reset_all = node.child(90);
        let label = tr("settings-reset-key");
        writer.container(reset_all, s.header_group, |writer| {
            let btn = reset_all.child(1);
            writer.begin_container(btn, s.action_btn);
            writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_RESET_ALL));
            writer.a11y(
                SemanticRole::Button,
                &tr_args("settings-reset-key-a11y", &[("key", ArgValue::Str(plugin_id))]),
            );
            writer.text_styled(btn.child(1), context.styles.text.body, &label);
            writer.end();
        });
    }
}

fn emit_field_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    plugin_id: &str,
    field: &PluginSettingField,
    flat_idx: usize,
    values: &PluginSettingsValues,
) {
    let idx = (flat_idx as u64).min(63);
    let current = values.resolve(plugin_id, field);
    let modified = values.is_modified(plugin_id, field);

    match &field.kind {
        PluginSettingFieldKind::Bool => {
            emit_bool_field(writer, context, node, field, &current, modified, idx);
        }
        PluginSettingFieldKind::Choice(options) => {
            emit_choice_field(writer, context, node, field, options, &current, modified, idx);
        }
        PluginSettingFieldKind::Int => {
            emit_int_field(writer, context, node, field, &current, modified, idx);
        }
        PluginSettingFieldKind::String => {
            emit_string_field(writer, context, node, plugin_id, field, &current, modified, idx);
        }
    }
}

#[allow(clippy::too_many_arguments, reason = "Cohesive bool-field render helper")]
fn emit_bool_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    field: &PluginSettingField,
    current: &PluginSettingValue,
    modified: bool,
    idx: u64,
) {
    let f = &context.styles.shell.settings.form;
    let checked = current.as_bool().unwrap_or(false);
    writer.container(node, context.styles.shell.settings.grid_col, |writer| {
        writer.container(node.child(1), f.form_row, |writer| {
            let toggle = node.child(1).child(1);
            writer.begin_container(toggle, f.checkbox_row);
            writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_EDIT_BASE + idx));
            writer.a11y(SemanticRole::CheckBox, &field.title);
            writer.a11y_value(if checked { "ON" } else { "OFF" });
            writer.container(
                toggle.child(1),
                if checked { f.checkbox_box_on } else { f.checkbox_box_off },
                |writer| {
                    if checked {
                        writer.icon_source(
                            toggle.child(1).child(1),
                            KodeIcon::Check.source(),
                            context.styles.text.white,
                        );
                    }
                },
            );
            writer.text_styled(toggle.child(2), f.checkbox_label, &field.title);
            writer.end();
            if modified {
                emit_reset_btn(writer, context, node.child(1).child(2), &field.key, idx);
            }
        });
        if !field.description.is_empty() {
            writer.container(node.child(2), f.form_desc_indent, |writer| {
                writer.text_styled(node.child(2).child(1), f.form_desc, &field.description);
            });
        }
    });
}

#[allow(clippy::too_many_arguments, reason = "Cohesive enum-field render helper")]
fn emit_choice_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    field: &PluginSettingField,
    options: &[String],
    current: &PluginSettingValue,
    modified: bool,
    idx: u64,
) {
    let current_text = current.to_display_string();
    emit_labeled_control(writer, context, node, field, modified, idx, |writer, slot| {
        let dd = &context.styles.shell.settings.dropdown;
        writer.begin_container(slot, dd.trigger);
        writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_EDIT_BASE + idx));
        writer.a11y(SemanticRole::Button, &field.title);
        writer.a11y_value(&current_text);
        writer.container(slot.child(1), dd.trigger_label, |writer| {
            let display = if options.is_empty() && current_text.is_empty() {
                "—"
            } else {
                current_text.as_str()
            };
            writer.text_styled(slot.child(1).child(1), context.styles.text.body, display);
        });
        writer.container(slot.child(2), dd.trigger_chevron, |writer| {
            writer.icon_source(
                slot.child(2).child(1),
                KodeIcon::ChevronDown.source(),
                context.styles.text.muted,
            );
        });
        writer.end();
    });
}

#[allow(clippy::too_many_arguments, reason = "Cohesive int-field render helper")]
fn emit_int_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    field: &PluginSettingField,
    current: &PluginSettingValue,
    modified: bool,
    idx: u64,
) {
    let val_text = current.to_display_string();
    emit_labeled_control(writer, context, node, field, modified, idx, |writer, slot| {
        let stepper = &context.styles.shell.settings.stepper;
        writer.container(slot, stepper.row, |writer| {
            let dec = slot.child(1);
            writer.begin_container(dec, stepper.btn);
            writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_DEC_BASE + idx));
            writer.a11y(SemanticRole::Button, &format!("Decrease {}", field.title));
            writer.text_styled(dec.child(1), context.styles.text.body, "-");
            writer.end();
            writer.container(slot.child(2), stepper.input, |writer| {
                writer.text_styled(slot.child(2).child(1), context.styles.text.body, &val_text);
            });
            let inc = slot.child(3);
            writer.begin_container(inc, stepper.btn);
            writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_EDIT_BASE + idx));
            writer.a11y(SemanticRole::Button, &format!("Increase {}", field.title));
            writer.text_styled(inc.child(1), context.styles.text.body, "+");
            writer.end();
        });
    });
}

#[allow(clippy::too_many_arguments, reason = "Cohesive string-field render helper")]
fn emit_string_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    plugin_id: &str,
    field: &PluginSettingField,
    current: &PluginSettingValue,
    modified: bool,
    idx: u64,
) {
    let editing = plugin_actions::is_plugin_setting_editing(
        &context.shell.settings,
        plugin_id,
        &field.key,
    );
    let shown = if editing {
        context.shell.settings.search_query.as_str()
    } else {
        current.as_str().unwrap_or("")
    };
    let ui_px = context.shell.settings.settings_view().v5.ui_font_size;
    let width_px = ui_scale_metrics(ui_px).dropdown_width_px;
    let s = &context.styles.shell.settings;

    emit_labeled_control(writer, context, node, field, modified, idx, |writer, slot| {
        writer.begin_container(slot, if editing { s.search_box_active } else { s.search_box });
        if let Ok(ov) = LayoutOverride::new_checked(
            width_px,
            0.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W,
        ) {
            writer.set_layout_override(ov);
        }
        writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_EDIT_BASE + idx));
        writer.a11y(SemanticRole::TextBox, &field.title);
        writer.a11y_value(shown);
        let (fg, text) = if shown.is_empty() {
            (context.styles.text.dim, field.default_value.as_str())
        } else {
            (context.styles.text.body, shown)
        };
        writer.text_styled(slot.child(1), fg, text);
        writer.end();
    });
}

fn emit_labeled_control(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    field: &PluginSettingField,
    modified: bool,
    idx: u64,
    control: impl FnOnce(&mut SlotWriter, NodeKey),
) {
    let f = &context.styles.shell.settings.form;
    writer.container(node, f.form_row, |writer| {
        writer.container(node.child(1), f.form_label_col, |writer| {
            writer.text_styled(node.child(1).child(1), f.form_label, &format!("{}:", field.title));
        });
        writer.container(node.child(2), f.form_control_col, |writer| {
            writer.container(node.child(2).child(1), context.styles.shell.settings.header_group, |writer| {
                control(writer, node.child(2).child(1).child(1));
                if modified {
                    emit_reset_btn(writer, context, node.child(2).child(1).child(2), &field.key, idx);
                }
            });
            if !field.description.is_empty() {
                writer.text_styled(node.child(2).child(2), f.form_desc, &field.description);
            }
        });
    });
}

fn emit_reset_btn(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    field_key: &str,
    idx: u64,
) {
    let label = tr("settings-reset-key");
    let a11y = tr_args("settings-reset-key-a11y", &[("key", ArgValue::Str(field_key))]);
    writer.begin_container(node, context.styles.shell.settings.action_btn);
    writer.on_click(route(context, plugin_actions::PLUGIN_SETTING_RESET_BASE + idx));
    writer.a11y(SemanticRole::Button, &a11y);
    writer.text_styled(node.child(1), context.styles.text.muted, &label);
    writer.end();
}
