// @author kongweiguang

//! Foreground, status, Git, and syntax paint styles for both v7 appearances.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, PaintStyle, Px, StyleEntry, StyleId, ValueState};
use kpui::types::Color;

use super::tokens::{self, FONT_STATUS, FONT_TITLE};
use super::{intern, mono_bold_text, mono_italic_text, mono_text, text, text_bold};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::model::SyntaxKind;
use crate::workbench_app::theme::ThemeColors;

/// General UI and status foreground styles.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextStyles {
    pub(crate) body: StyleId,
    pub(crate) muted: StyleId,
    pub(crate) dim: StyleId,
    /// Single-line dim subtitle that clips cleanly with an ellipsis inside narrow sidebars.
    pub(crate) dim_ellipsis: StyleId,
    pub(crate) accent: StyleId,
    /// On-accent ink for filled primary buttons and active pills (literal white by design).
    pub(crate) white: StyleId,
    /// Emphasized document heading ink derived from the theme body color, never literal white.
    /// Bold weight plus the larger `xl` size expresses Markdown H1 hierarchy without hue.
    pub(crate) heading: StyleId,
    /// Shared chrome title style (panel, dock, dialog, and drawer headers); unchanged from B1.
    pub(crate) title: StyleId,
    pub(crate) status: StyleId,
    pub(crate) gutter_dim: StyleId,
    pub(crate) error: StyleId,
    pub(crate) warn: StyleId,
    pub(crate) git_a: StyleId,
    pub(crate) git_m: StyleId,
    pub(crate) git_d: StyleId,
    /// Explorer filename styles pinned to `base` font size so Git status never shrinks rows.
    pub(crate) explorer_git_added: StyleId,
    pub(crate) explorer_git_modified: StyleId,
    pub(crate) explorer_git_deleted: StyleId,
    pub(crate) explorer_git_untracked: StyleId,
    pub(crate) explorer_git_ignored: StyleId,
    pub(crate) explorer_git_conflict: StyleId,
    pub(crate) inherit: StyleId,
    pub(crate) inherit_sm: StyleId,
}

/// Semantic editor token styles mapped one-to-one to the v7 `--syn-*` tokens.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SyntaxStyles {
    pub(crate) body: StyleId,
    pub(crate) comment: StyleId,
    pub(crate) comment_normal: StyleId,
    pub(crate) comment_selected: StyleId,
    pub(crate) comment_selected_normal: StyleId,
    pub(crate) keyword: StyleId,
    pub(crate) type_: StyleId,
    pub(crate) function: StyleId,
    pub(crate) string: StyleId,
    pub(crate) number: StyleId,
    pub(crate) attribute: StyleId,
    pub(crate) tag: StyleId,
    pub(crate) markdown_code: StyleId,
    /// Accent-blue ink for Markdown link spans; kept separate from `attribute` icon ink.
    pub(crate) markdown_link: StyleId,
}

impl SyntaxStyles {
    /// Returns a copy whose comment slot honors the `editor.italicComments` setting.
    pub(crate) const fn with_italic_comments(mut self, italic: bool) -> Self {
        if !italic {
            self.comment = self.comment_normal;
            self.comment_selected = self.comment_selected_normal;
        }
        self
    }

    /// Resolves a semantic syntax role without exposing token numbers to emission code.
    ///
    /// `Attribute` intentionally resolves to body ink so annotations and unknown consumers
    /// stay calm; editor emission routes Markdown link spans through `markdown_link` instead.
    pub(crate) const fn get(&self, kind: SyntaxKind) -> StyleId {
        match kind {
            SyntaxKind::Body => self.body,
            SyntaxKind::Comment => self.comment,
            SyntaxKind::Keyword => self.keyword,
            SyntaxKind::Type => self.type_,
            SyntaxKind::Function => self.function,
            SyntaxKind::String => self.string,
            SyntaxKind::Number => self.number,
            SyntaxKind::Attribute => self.body,
            SyntaxKind::Tag => self.tag,
            SyntaxKind::MarkdownCode => self.markdown_code,
        }
    }

    /// Returns the accent-blue style reserved for Markdown link spans.
    pub(crate) const fn markdown_link(&self) -> StyleId {
        self.markdown_link
    }
}

/// Registers general UI colors at their exact v7 font sizes.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
) -> Result<TextStyles, RegisterError> {
    register_for_ui_size(setup, colors, font_size, 13)
}

/// Pre-registers five UI text tiers (`12..=16 px`) so `workbench.uiFontSize` applies live.
pub(crate) fn register_ui_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
) -> Result<[TextStyles; 5], RegisterError> {
    let mut tiers = Vec::with_capacity(5);
    for ui_px in crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS {
        tiers.push(register_for_ui_size(setup, colors, font_size, ui_px)?);
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

/// Registers UI text styles scaled around `ui_font_px` while leaving code fonts independent.
///
/// At the default `13px`, every slot matches `FontScale::default()` bit-for-bit.
fn register_for_ui_size(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
    ui_font_px: u8,
) -> Result<TextStyles, RegisterError> {
    let fs = tokens::font_scale();
    let base = Px(f32::from(ui_font_px));
    let sm = if ui_font_px == 13 {
        fs.sm()
    } else {
        Px((f32::from(ui_font_px) - 1.0).max(10.0))
    };
    let xs = if ui_font_px == 13 {
        fs.xs()
    } else {
        Px((f32::from(ui_font_px) - 2.0).max(10.0))
    };
    let xl = if ui_font_px == 13 {
        fs.xl()
    } else {
        Px(f32::from(ui_font_px) + 3.0)
    };
    let title = if ui_font_px == 13 { FONT_TITLE } else { base };
    let status = if ui_font_px == 13 { FONT_STATUS } else { sm };
    Ok(TextStyles {
        body: text(setup, colors.text_body, base)?,
        muted: text(setup, colors.text_muted, base)?,
        dim: text(setup, colors.text_dim, sm)?,
        dim_ellipsis: intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    kpui::prelude::LayoutStyle::new()
                        .with_width(super::grow_min_zero())
                        .with_height(kpui::prelude::Sizing::FitContent)
                        .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip))
                        .with_text_overflow(kpui::style::TextOverflow::Ellipsis),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::literal(colors.text_dim))
                        .with_font_size(sm)
                        .with_white_space(kpui::style::WhiteSpace::NoWrap),
                ),
        )?,
        accent: text(setup, colors.accent, base)?,
        white: text(setup, Color::WHITE, base)?,
        heading: text_bold(setup, colors.text_body, xl)?,
        title: text(setup, colors.text_body, title)?,
        status: text(setup, colors.text_muted, status)?,
        gutter_dim: mono_text(setup, colors.gutter_dim, font_size)?,
        error: intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.err))
                    .with_font_size(sm)
                    .with_white_space(kpui::style::WhiteSpace::Normal),
            ),
        )?,
        warn: text(setup, colors.warn, sm)?,
        git_a: text(setup, colors.git_a, xs)?,
        git_m: text(setup, colors.git_m, xs)?,
        git_d: text(setup, colors.git_d, xs)?,
        explorer_git_added: text(setup, colors.git_a, base)?,
        explorer_git_modified: text(setup, colors.git_m, base)?,
        explorer_git_deleted: text(setup, colors.git_d, base)?,
        explorer_git_untracked: text(setup, colors.git_a, base)?,
        explorer_git_ignored: text(setup, colors.text_dim, base)?,
        explorer_git_conflict: text(setup, colors.err, base)?,
        inherit: inherit_text(setup, base)?,
        inherit_sm: inherit_text(setup, sm)?,
    })
}

/// Registers a foreground-inheriting text/icon style so controls animate child ink in lockstep.
fn inherit_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::INHERIT)
                .with_font_size(font_size),
        ),
    )
}

/// Computes high-contrast comment ink for selected code ranges over active selection fills.
pub(crate) fn selected_comment_color(text_body: Color) -> Color {
    let [r8, g8, b8, _] = text_body.to_rgba8_premul();
    let luma = 0.2126 * (f32::from(r8) / 255.0)
        + 0.7152 * (f32::from(g8) / 255.0)
        + 0.0722 * (f32::from(b8) / 255.0);
    if luma > 0.5 {
        // Dark themes render light comment text over `#4F7FBB` selection (`>= 4.1:1` WCAG).
        Color::WHITE
    } else {
        text_body
    }
}

/// Registers every syntax role in monospace (`FontFamily::Mono`) with italic comments.
pub(crate) fn register_syntax(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
) -> Result<SyntaxStyles, RegisterError> {
    let comment_sel = selected_comment_color(colors.text_body);
    Ok(SyntaxStyles {
        body: mono_text(setup, colors.text_body, font_size)?,
        comment: mono_italic_text(setup, colors.syn_comment, font_size)?,
        comment_normal: mono_text(setup, colors.syn_comment, font_size)?,
        comment_selected: mono_italic_text(setup, comment_sel, font_size)?,
        comment_selected_normal: mono_text(setup, comment_sel, font_size)?,
        keyword: mono_bold_text(setup, colors.syn_keyword, font_size)?,
        type_: mono_text(setup, colors.syn_type, font_size)?,
        function: mono_text(setup, colors.syn_fn, font_size)?,
        string: mono_text(setup, colors.syn_string, font_size)?,
        number: mono_text(setup, colors.syn_num, font_size)?,
        attribute: mono_text(setup, colors.syn_tag, font_size)?,
        tag: mono_text(setup, colors.syn_tag, font_size)?,
        // Markdown headings use bold teal accent ink (`>= 5.3:1` in Dark and Light themes).
        markdown_code: mono_bold_text(setup, colors.syn_fn, font_size)?,
        markdown_link: mono_text(setup, colors.accent, font_size)?,
    })
}

/// Registers every syntax role for an explicit font family so live font-family swaps work.
pub(crate) fn register_syntax_for_family(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
    family: kpui::types::FontFamily,
) -> Result<SyntaxStyles, RegisterError> {
    let comment_sel = selected_comment_color(colors.text_body);
    let mono = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
                fg: Color,
                weight: kpui::types::FontWeight,
                style: kpui::style::FontStyle| {
        intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(fg))
                    .with_font_size(font_size)
                    .with_font_family(family)
                    .with_font_weight(weight)
                    .with_font_style(style),
            ),
        )
    };
    let n = kpui::types::FontWeight::NORMAL;
    let b = kpui::types::FontWeight::BOLD;
    let norm = kpui::style::FontStyle::Normal;
    let ital = kpui::style::FontStyle::Italic;
    Ok(SyntaxStyles {
        body: mono(setup, colors.text_body, n, norm)?,
        comment: mono(setup, colors.syn_comment, n, ital)?,
        comment_normal: mono(setup, colors.syn_comment, n, norm)?,
        comment_selected: mono(setup, comment_sel, n, ital)?,
        comment_selected_normal: mono(setup, comment_sel, n, norm)?,
        keyword: mono(setup, colors.syn_keyword, b, norm)?,
        type_: mono(setup, colors.syn_type, n, norm)?,
        function: mono(setup, colors.syn_fn, n, norm)?,
        string: mono(setup, colors.syn_string, n, norm)?,
        number: mono(setup, colors.syn_num, n, norm)?,
        attribute: mono(setup, colors.syn_tag, n, norm)?,
        tag: mono(setup, colors.syn_tag, n, norm)?,
        markdown_code: mono(setup, colors.syn_fn, b, norm)?,
        markdown_link: mono(setup, colors.accent, n, norm)?,
    })
}

/// Registers a single monospace foreground-only style using an explicit font family.
pub(crate) fn mono_text_for_family(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
    family: kpui::types::FontFamily,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size)
                .with_font_family(family),
        ),
    )
}

/// Pre-registers five adaptive Settings style sets (`12..=16 px`) for one theme preset.
pub(crate) fn register_settings_ui_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[super::layout::settings_styles::SettingsStyles; 5], RegisterError> {
    let mut tiers = Vec::with_capacity(5);
    for ui_px in crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS {
        tiers.push(super::layout::settings_styles::register_for_ui_font(
            setup, colors, ui_px,
        )?);
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

/// Pre-registers five adaptive dock style sets (`12..=16 px`) for one theme preset.
pub(crate) fn register_dock_ui_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[super::layout::DockStyles; 5], RegisterError> {
    let mut tiers = Vec::with_capacity(5);
    for ui_px in crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS {
        tiers.push(super::layout::docks::register_for_ui_font(
            setup, colors, ui_px,
        )?);
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

/// Pre-registers five adaptive statusbar style sets (`12..=16 px`) for one theme preset.
pub(crate) fn register_statusbar_ui_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[crate::workbench_app::emit::statusbar::styles::StatusbarStyles; 5], RegisterError> {
    let mut tiers = Vec::with_capacity(5);
    for ui_px in crate::workbench_app::shell_state::UI_FONT_SIZE_PRESETS {
        tiers.push(
            crate::workbench_app::emit::statusbar::styles::StatusbarStyles::register_for_ui_font(
                setup, colors, ui_px,
            )?,
        );
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

/// Pre-registers syntax and gutter tiers for every built-in `MONO_FONT_PRESETS` family.
///
/// Boxes the outer table directly from its `Vec` allocation so Debug builds never materialize
/// the multi-kilobyte `[EditorFontTier; 15]; 6` matrix on the main-thread stack.
pub(crate) fn register_family_font_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    preset: crate::theme::KodeThemeId,
) -> Result<Box<[[super::EditorFontTier; super::EDITOR_FONT_TIER_COUNT]; 6]>, RegisterError> {
    let mut by_family = Vec::with_capacity(6);
    for family in kode_core::workbench::MONO_FONT_PRESETS {
        by_family.push(register_font_tiers(setup, preset, family)?);
    }
    super::box_array(by_family)
}

/// Pre-registers syntax and gutter styles for `10..=24` px so size and family swap live.
fn register_font_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    preset: crate::theme::KodeThemeId,
    family_name: &str,
) -> Result<[super::EditorFontTier; super::EDITOR_FONT_TIER_COUNT], RegisterError> {
    let colors = crate::workbench_app::theme::theme_colors_for_preset(preset);
    let family = crate::workbench_app::typography::family_spec_for(family_name);
    let mut tiers = Vec::with_capacity(super::EDITOR_FONT_TIER_COUNT);
    for size in super::MIN_EDITOR_FONT_PX..=super::MAX_EDITOR_FONT_PX {
        let px = Px(f32::from(size));
        let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(size));
        let rows = super::layout::register_row_tier(setup, colors, row_h, px)?;
        tiers.push(super::EditorFontTier {
            row_height_px: row_h,
            syntax: register_syntax_for_family(setup, colors, px, family)?,
            gutter_dim: mono_text_for_family(setup, colors.gutter_dim, px, family)?,
            gutter_active: mono_text_for_family(setup, colors.gutter_active, px, family)?,
            row: rows.row,
            row_active: rows.row_active,
            gutter: rows.gutter,
            code_layer: rows.code_layer,
            code_layer_link: rows.code_layer_link,
            fold_slot: rows.fold_slot,
            caret: rows.caret,
            sticky_root: rows.sticky_root,
            sticky_row: rows.sticky_row,
            sticky_gutter: rows.sticky_gutter,
            sticky_code_layer: rows.sticky_code_layer,
        });
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

#[cfg(test)]
mod tests {
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    /// Verifies live Explorer row filenames (including `.gitignore` and Git-status rows)
    /// render at the exact same `base` (`13px`) font size as normal clean filenames, while
    /// compact trailing Git badges (`M`/`U`/`A`/`D`) remain smaller (`xs`).
    #[test]
    fn explorer_git_filename_styles_match_body_font_size() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "kode-explorer-git-fs-{}-{nonce}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&root);
        let _ = std::fs::write(root.join("clean.rs"), "fn main() {}\n");
        let _ = std::fs::write(root.join(".gitignore"), "*.log\n");
        let _ = std::fs::write(root.join("ignored.log"), "ignored\n");
        let _ = std::fs::write(root.join("untracked.rs"), "pub fn u() {}\n");
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &root,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("headless runtime creation failed: {e}"));
        let table = session.runtime.style_table();
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.left)
            .unwrap_or_else(|| panic!("missing left dock scope"));
        let rows = session
            .controller
            .borrow()
            .explorer_projected_rows("");
        let mut checked = 0_usize;
        for row in &rows {
            let label_key = kpui::prelude::NodeKey::from_row(row.key).child(4);
            let Some(slot) = slots.iter().find(|s| s.key == label_key) else {
                continue;
            };
            let entry = table
                .get(slot.style)
                .unwrap_or_else(|e| panic!("missing style for {}: {e}", row.label));
            let px = entry.paint().font_size().0;
            assert!(
                (px - 13.0).abs() < f32::EPSILON,
                "explorer row {:?} ({:?}) rendered at {px}px instead of 13.0px",
                row.label,
                row.status
            );
            checked += 1;
        }
        assert!(checked >= 4, "expected at least 4 Explorer row labels, checked {checked}");
        drop(session);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Guards the `register_for_ui_size` source contract so no `explorer_git_*` style can
    /// accidentally revert to `xs` or `sm`.
    #[test]
    fn all_six_explorer_git_styles_are_registered_at_base_font_size() {
        let src = include_str!("text.rs");
        for field in [
            "explorer_git_added: text(setup, colors.git_a, base)?",
            "explorer_git_modified: text(setup, colors.git_m, base)?",
            "explorer_git_deleted: text(setup, colors.git_d, base)?",
            "explorer_git_untracked: text(setup, colors.git_a, base)?",
            "explorer_git_ignored: text(setup, colors.text_dim, base)?",
            "explorer_git_conflict: text(setup, colors.err, base)?",
        ] {
            assert!(src.contains(field), "missing base-sized registration: {field}");
        }
    }
}
