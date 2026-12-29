// @author kongweiguang
#![deny(unsafe_code)]

//! Wave P7-6A Editor Settings reducers for `editor.renderWhitespace` and `editor.cursorStyle`.

use super::WorkbenchState;

/// Applies `editor.renderWhitespace` (`0 = none`, `1 = selection`, `2 = all`) and persists JSONC.
pub(super) fn apply_render_whitespace(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let mode = match idx {
        0 => "none",
        2 => "all",
        _ => "selection",
    };
    let lit = format!("\"{mode}\"");
    state
        .shell
        .settings
        .apply_jsonc_update("editor.renderWhitespace", &lit)?;
    state.shell.settings.v5.render_whitespace = mode.to_owned();
    Ok(())
}

/// Applies `editor.cursorStyle` (`0 = line`, `1 = block`, `2 = underline`) and persists JSONC.
pub(super) fn apply_cursor_style(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let mode = match idx {
        1 => "block",
        2 => "underline",
        _ => "line",
    };
    let lit = format!("\"{mode}\"");
    state
        .shell
        .settings
        .apply_jsonc_update("editor.cursorStyle", &lit)?;
    state.shell.settings.v5.cursor_style = mode.to_owned();
    Ok(())
}

/// Applies `workbench.uiScale` from an `EXTENDED_UI_ZOOM_PRESETS` index and persists JSONC.
pub(super) fn apply_ui_zoom(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let _legacy = crate::workbench_app::shell_state::UI_ZOOM_PRESETS;
    let pct = crate::workbench_app::chrome::tokens::EXTENDED_UI_ZOOM_PRESETS
        .get(idx as usize)
        .copied()
        .unwrap_or(100);
    let lit = pct.to_string();
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.uiScale", &lit)?;
    state.shell.settings.v5.ui_scale_pct = pct;
    Ok(())
}

/// Applies `workbench.uiFontSize` from a `UI_FONT_SIZE_PRESETS` index and persists JSONC.
pub(super) fn apply_ui_font_size(state: &mut WorkbenchState, idx: u8) -> Result<(), String> {
    let px = crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS
        .get(idx as usize)
        .copied()
        .unwrap_or(crate::workbench_app::shell_state::DEFAULT_UI_FONT_SIZE_PX);
    let lit = px.to_string();
    state
        .shell
        .settings
        .apply_jsonc_update("workbench.uiFontSize", &lit)?;
    state.shell.settings.v5.ui_font_size = px;
    Ok(())
}

/// Writes the active JSONC configuration snapshot to `settings.export.jsonc` beside the config file.
pub(super) fn export_settings_snapshot(state: &mut WorkbenchState) -> Result<(), String> {
    let bytes = state.shell.settings.jsonc_source.as_bytes();
    if let Some(path) = state.shell.settings.file_path.clone() {
        let export_path = path.with_file_name("settings.export.jsonc");
        std::fs::write(&export_path, bytes)
            .map_err(|err| format!("settings export failed: {err}"))?;
        let path_s = kode_core::format_display_path(&export_path);
        state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
            "common-settings-exported-path",
            &[("path", kode_core::i18n::ArgValue::Str(&path_s))],
        ));
    } else {
        state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
            "common-settings-exported-mem",
            &[("bytes", kode_core::i18n::ArgValue::Int(bytes.len() as i64))],
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::settings_h3::SettingsH3Action;

    #[test]
    fn editor_visual_settings_actions_round_trip() {
        for idx in 0..3 {
            let ws = SettingsH3Action::SetRenderWhitespace(idx);
            assert_eq!(SettingsH3Action::decode(ws.encode()), Some(ws));
            let cs = SettingsH3Action::SetCursorStyle(idx);
            assert_eq!(SettingsH3Action::decode(cs.encode()), Some(cs));
        }
        assert_eq!(SettingsH3Action::decode(0x1503), None);
        assert_eq!(SettingsH3Action::decode(0x1513), None);
    }
}
