// @author kongweiguang

//! Foreground, status, Git, and syntax paint styles for both v7 appearances.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Px, StyleId, ValueState};
use kpui::types::Color;

use super::text;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::model::SyntaxKind;
use crate::workbench_app::theme::ThemeColors;

/// General UI and status foreground styles.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextStyles {
    pub(crate) body: StyleId,
    pub(crate) muted: StyleId,
    pub(crate) dim: StyleId,
    pub(crate) accent: StyleId,
    pub(crate) white: StyleId,
    pub(crate) title: StyleId,
    pub(crate) status: StyleId,
    pub(crate) gutter_dim: StyleId,
    pub(crate) gutter_active: StyleId,
    pub(crate) error: StyleId,
    pub(crate) warn: StyleId,
    pub(crate) git_a: StyleId,
    pub(crate) git_m: StyleId,
    pub(crate) git_d: StyleId,
}

/// Semantic editor token styles mapped one-to-one to the v7 `--syn-*` tokens.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SyntaxStyles {
    pub(crate) body: StyleId,
    pub(crate) comment: StyleId,
    pub(crate) keyword: StyleId,
    pub(crate) type_: StyleId,
    pub(crate) function: StyleId,
    pub(crate) string: StyleId,
    pub(crate) number: StyleId,
    pub(crate) attribute: StyleId,
    pub(crate) tag: StyleId,
    pub(crate) markdown_code: StyleId,
}

impl SyntaxStyles {
    /// Resolves a semantic syntax role without exposing token numbers to emission code.
    pub(crate) const fn get(&self, kind: SyntaxKind) -> StyleId {
        match kind {
            SyntaxKind::Body => self.body,
            SyntaxKind::Comment => self.comment,
            SyntaxKind::Keyword => self.keyword,
            SyntaxKind::Type => self.type_,
            SyntaxKind::Function => self.function,
            SyntaxKind::String => self.string,
            SyntaxKind::Number => self.number,
            SyntaxKind::Attribute => self.attribute,
            SyntaxKind::Tag => self.tag,
            SyntaxKind::MarkdownCode => self.markdown_code,
        }
    }
}

/// Registers general UI colors at their exact v7 font sizes.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
) -> Result<TextStyles, RegisterError> {
    Ok(TextStyles {
        body: text(setup, colors.text_body, Px(13.0))?,
        muted: text(setup, colors.text_muted, Px(13.0))?,
        dim: text(setup, colors.text_dim, Px(12.0))?,
        accent: text(setup, colors.accent, Px(13.0))?,
        white: text(setup, Color::WHITE, Px(13.0))?,
        title: text(setup, colors.text_body, Px(12.5))?,
        status: text(setup, colors.text_muted, Px(11.5))?,
        gutter_dim: text(setup, colors.gutter_dim, font_size)?,
        gutter_active: text(setup, colors.gutter_active, font_size)?,
        error: text(setup, colors.err, Px(12.0))?,
        warn: text(setup, colors.warn, Px(12.0))?,
        git_a: text(setup, colors.git_a, Px(11.0))?,
        git_m: text(setup, colors.git_m, Px(11.0))?,
        git_d: text(setup, colors.git_d, Px(11.0))?,
    })
}

/// Registers every syntax role independently so Dark and Light never share literal colors.
pub(crate) fn register_syntax(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_size: Px,
) -> Result<SyntaxStyles, RegisterError> {
    Ok(SyntaxStyles {
        body: text(setup, colors.text_body, font_size)?,
        comment: text(setup, colors.syn_comment, font_size)?,
        keyword: text(setup, colors.syn_keyword, font_size)?,
        type_: text(setup, colors.syn_type, font_size)?,
        function: text(setup, colors.syn_fn, font_size)?,
        string: text(setup, colors.syn_string, font_size)?,
        number: text(setup, colors.syn_num, font_size)?,
        attribute: text(setup, colors.syn_attr, font_size)?,
        tag: text(setup, colors.syn_attr, font_size)?,
        markdown_code: text(setup, colors.syn_string, font_size)?,
    })
}
