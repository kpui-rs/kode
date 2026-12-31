// @author kongweiguang
#![deny(unsafe_code)]

//! Dynamic, bounded, scrollable language picker backed by `Plain Text` + `Language::ALL`.

use kode_editor::{Language, LanguageResolution};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use super::actions::StatusbarMsg;
use super::pickers::StatusbarPickerState;
use super::styles::StatusbarStyles;
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::chrome::tokens::STATUS_PICKER_ROW_H_PX as PICKER_ROW_HEIGHT_PX;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::scrollbar;

/// One dynamically enumerated language choice in the statusbar picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LanguageOption {
    pub(crate) resolution: LanguageResolution,
    pub(crate) label: &'static str,
    pub(crate) sample_filename: &'static str,
}

/// Maximum visible rows inside the bounded scrollable language popover (`<= 320px` tall).
pub(crate) const LANGUAGE_PICKER_VISIBLE_ROWS: usize = 12;
/// Vertical gap between rows matching `intern_picker_card`.
pub(super) const LANGUAGE_ROW_GAP_PX: f32 = 2.0;
const LANGUAGE_ICON_PX: f32 = 14.0;
const LANGUAGE_SCROLLBAR_GUTTER_PX: f32 = 10.0;

/// Builds the live language catalog from `Plain Text` plus all built-in `Language::ALL`.
#[must_use]
pub(crate) fn language_options() -> Vec<LanguageOption> {
    let mut out = Vec::with_capacity(1 + Language::ALL.len());
    out.push(LanguageOption {
        resolution: LanguageResolution::PlainText,
        label: "Plain Text",
        sample_filename: "file.txt",
    });
    for lang in Language::ALL {
        out.push(LanguageOption {
            resolution: LanguageResolution::Highlighted(lang),
            label: lang.display_name(),
            sample_filename: language_sample_filename(lang),
        });
    }
    out
}

/// Returns a canonical representative filename so `resolve_entry_icon` picks a matching icon.
const fn language_sample_filename(lang: Language) -> &'static str {
    match lang {
        Language::Rust => "file.rs",
        Language::C => "file.c",
        Language::Cpp => "file.cpp",
        Language::CSharp => "file.cs",
        Language::Hlsl => "file.hlsl",
        Language::Glsl => "file.glsl",
        Language::Wgsl => "file.wgsl",
        Language::JavaScript => "file.js",
        Language::TypeScript => "file.ts",
        Language::Jsx => "file.jsx",
        Language::Tsx => "file.tsx",
        Language::Python => "file.py",
        Language::Go => "file.go",
        Language::Java => "file.java",
        Language::Kotlin => "file.kt",
        Language::Lua => "file.lua",
        Language::Ruby => "file.rb",
        Language::Php => "file.php",
        Language::Swift => "file.swift",
        Language::Zig => "file.zig",
        Language::Json => "file.json",
        Language::Toml => "file.toml",
        Language::Yaml => "file.yaml",
        Language::Ini => "file.ini",
        Language::Markdown => "file.md",
        Language::Shell => "file.sh",
        Language::PowerShell => "file.ps1",
        Language::Sql => "file.sql",
        Language::Css => "file.css",
        Language::Html => "file.html",
        Language::Xml => "file.xml",
        Language::GitIgnore => ".gitignore",
        Language::Dockerfile => "Dockerfile",
        Language::Makefile => "Makefile",
        Language::CMake => "CMakeLists.txt",
        _ => "file.txt",
    }
}

/// Emits a bounded scrollable language picker over `Plain Text` + all `Language::ALL`.
pub(super) fn emit_language_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
    root: NodeKey,
    card_w: f32,
) {
    let options = language_options();
    let total = options.len();
    let visible = LANGUAGE_PICKER_VISIBLE_ROWS.min(total);
    let offset = state.language_scroll.min(total.saturating_sub(visible));
    let overflow = total > visible;
    let list_node = root.child(1);
    let inner_w = (card_w - super::pickers::PICKER_CARD_CHROME_X_PX).max(120.0);
    let track_h = visible as f32 * PICKER_ROW_HEIGHT_PX
        + visible.saturating_sub(1) as f32 * LANGUAGE_ROW_GAP_PX;
    writer.begin_container(list_node, context.styles.shell.controls.project_text);
    set_fixed_size(writer, inner_w, track_h);
    let icon_theme = context.shell.settings.v5.icon_theme.as_str();
    for (idx, option) in options.iter().enumerate().skip(offset).take(visible) {
        let row = list_node.child(1 + idx as u64);
        emit_language_row(writer, context, styles, row, idx, *option, icon_theme, overflow);
    }
    if overflow && let Some(thumb) = scrollbar::compute_thumb(offset, visible, total, track_h) {
        let track_x = (inner_w - scrollbar::SCROLLBAR_TRACK_WIDTH_PX).max(0.0);
        scrollbar::emit_overlay_scrollbar(
            writer,
            &context.styles.scrollbar,
            list_node.child(900),
            thumb,
            track_x,
            track_h,
        );
    }
    writer.end();
}

/// Emits one selectable language row with active checkmark, file icon, and label.
#[allow(
    clippy::too_many_arguments,
    reason = "Row emitter keeps index, icon theme, and scrollbar gutter explicit"
)]
fn emit_language_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    row: NodeKey,
    idx: usize,
    option: LanguageOption,
    icon_theme: &str,
    overflow: bool,
) {
    let active = context.view.language.eq_ignore_ascii_case(option.label);
    let shown = crate::workbench_app::i18n::display_language_name(option.label);
    let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
        icon_theme,
        context.styles,
        option.sample_filename,
        EntryKind::File,
    );
    let (mark_style, text_style, mark) = if active {
        (styles.text_tnum_accent, styles.text_tnum_accent, "✓")
    } else {
        (styles.text_tnum_dim, styles.text_tnum, " ")
    };
    writer.begin_container(row, styles.picker_row);
    writer.on_click(
        context
            .routes
            .statusbar
            .bind(StatusbarMsg::SetLanguage(idx as u8).encode()),
    );
    writer.a11y(SemanticRole::MenuItem, &shown);
    writer.text_styled(row.child(1), mark_style, mark);
    writer.icon_source(row.child(2), icon_src, icon_style);
    set_fixed_size(writer, LANGUAGE_ICON_PX, LANGUAGE_ICON_PX);
    writer.text_styled(row.child(3), text_style, &shown);
    if overflow {
        writer.begin_container(row.child(4), context.styles.shell.frame.spacer);
        if let Ok(over) = LayoutOverride::new_checked(
            LANGUAGE_SCROLLBAR_GUTTER_PX,
            0.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W,
        ) {
            writer.set_layout_override(over);
        }
        writer.end();
    }
    writer.end();
}

/// Applies an exact width/height override to the most recently emitted node.
fn set_fixed_size(writer: &mut SlotWriter, width: f32, height: f32) {
    if let Ok(over) = LayoutOverride::new_checked(
        width,
        height,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}
