// @author kongweiguang
#![deny(unsafe_code)]

//! 24 OKLCH iso-lightness semantic token kinds and LSP semantic token overlay merging.

use std::collections::BTreeMap;

use kode_buffer::DocumentRevision;

pub use super::oklch::{
    OklchColor, RgbColor, contrast_ratio, ensure_contrast, oklch_to_srgb, relative_luminance,
    srgb_to_oklch,
};

/// Hard single-line character limit above which syntax and color scanners degrade to plain text.
pub const MAX_MINIFIED_LINE_CHARS: usize = 10_000;
/// Minimum WCAG contrast ratio enforced for comments against the editor card background.
pub const MIN_COMMENT_CONTRAST: f32 = 4.5;
/// Minimum WCAG contrast ratio enforced for non-comment syntax tokens against the card background.
pub const MIN_CODE_CONTRAST: f32 = 6.0;

/// Canonical 24 semantic syntax token kinds covering every code-perception role.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SemanticTokenKind {
    Comment = 0,
    DocComment = 1,
    Keyword = 2,
    KeywordControl = 3,
    KeywordModifier = 4,
    Type = 5,
    TypeBuiltin = 6,
    TypeParam = 7,
    Namespace = 8,
    Function = 9,
    Method = 10,
    Macro = 11,
    Decorator = 12,
    Variable = 13,
    VariableMut = 14,
    Parameter = 15,
    Property = 16,
    Constant = 17,
    EnumMember = 18,
    String = 19,
    Escape = 20,
    Number = 21,
    Boolean = 22,
    Regex = 23,
}

impl SemanticTokenKind {
    /// Complete ordered list of all 24 semantic token kinds.
    pub const ALL: [Self; 24] = [
        Self::Comment,
        Self::DocComment,
        Self::Keyword,
        Self::KeywordControl,
        Self::KeywordModifier,
        Self::Type,
        Self::TypeBuiltin,
        Self::TypeParam,
        Self::Namespace,
        Self::Function,
        Self::Method,
        Self::Macro,
        Self::Decorator,
        Self::Variable,
        Self::VariableMut,
        Self::Parameter,
        Self::Property,
        Self::Constant,
        Self::EnumMember,
        Self::String,
        Self::Escape,
        Self::Number,
        Self::Boolean,
        Self::Regex,
    ];

    /// Returns whether this token should render in italic style by default.
    #[must_use]
    pub const fn default_italic(self) -> bool {
        matches!(self, Self::Comment | Self::DocComment)
    }

    /// Returns whether this token should render with a subtle underline by default.
    #[must_use]
    pub const fn default_underline(self) -> bool {
        matches!(self, Self::VariableMut)
    }

    /// Maps a legacy `FastLexer` `TOKEN_*` constant (`1..=7`) to its semantic kind.
    #[must_use]
    pub const fn from_legacy_token(token_kind: u16) -> Option<Self> {
        match token_kind {
            crate::TOKEN_KEYWORD => Some(Self::Keyword),
            crate::TOKEN_STRING => Some(Self::String),
            crate::TOKEN_COMMENT => Some(Self::Comment),
            crate::TOKEN_NUMBER => Some(Self::Number),
            crate::TOKEN_TYPE => Some(Self::Type),
            crate::TOKEN_TAG => Some(Self::Property),
            crate::TOKEN_MARKDOWN_CODE => Some(Self::Macro),
            crate::TOKEN_FUNCTION => Some(Self::Function),
            crate::TOKEN_ATTRIBUTE => Some(Self::Decorator),
            _ => None,
        }
    }

    /// Returns the compact index (`0..24`) into `SemanticTokenPalette`.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Base syntax color slots sourced strictly from the active theme SSOT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxBaseColors {
    pub text: RgbColor,
    pub comment: RgbColor,
    pub keyword: RgbColor,
    pub ty: RgbColor,
    pub iface: RgbColor,
    pub fn_name: RgbColor,
    pub field: RgbColor,
    pub string: RgbColor,
    pub number: RgbColor,
    pub const_val: RgbColor,
    pub attr: RgbColor,
    pub builtin: RgbColor,
    pub macro_name: RgbColor,
}

/// Complete 24-slot OKLCH iso-lightness semantic token palette with guaranteed WCAG contrast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticTokenPalette {
    colors: [RgbColor; 24],
}

impl SemanticTokenPalette {
    /// Deterministically derives all 24 iso-lightness tokens from the theme SSOT slots.
    #[must_use]
    pub fn derive(base: SyntaxBaseColors, card_bg: RgbColor, is_dark: bool) -> Self {
        let mut colors = [base.text; 24];
        let specs: [(SemanticTokenKind, RgbColor, f32, f32, f32); 24] = [
            (SemanticTokenKind::Comment, base.comment, 0.0, 0.0, MIN_COMMENT_CONTRAST),
            (
                SemanticTokenKind::DocComment,
                base.comment,
                4.0,
                if is_dark { 0.04 } else { -0.04 },
                MIN_COMMENT_CONTRAST,
            ),
            (SemanticTokenKind::Keyword, base.keyword, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::KeywordControl, base.keyword, 10.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::KeywordModifier, base.keyword, -10.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Type, base.ty, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::TypeBuiltin, base.builtin, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::TypeParam, base.iface, 12.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Namespace, base.iface, -12.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Function, base.fn_name, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Method, base.fn_name, 10.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Macro, base.macro_name, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Decorator, base.attr, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Variable, base.text, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::VariableMut, base.text, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Parameter, base.field, -10.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Property, base.field, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Constant, base.const_val, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::EnumMember, base.const_val, 12.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::String, base.string, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Escape, base.attr, -8.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Number, base.number, 0.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Boolean, base.keyword, -6.0, 0.0, MIN_CODE_CONTRAST),
            (SemanticTokenKind::Regex, base.string, 14.0, 0.0, MIN_CODE_CONTRAST),
        ];
        for (kind, rgb, hue_shift, l_shift, min_ratio) in specs {
            let mut lch = srgb_to_oklch(rgb);
            lch.h = (lch.h + hue_shift).rem_euclid(360.0);
            lch.l = (lch.l + l_shift).clamp(0.05, 0.96);
            colors[kind.index()] = ensure_contrast(oklch_to_srgb(lch), card_bg, min_ratio, is_dark);
        }
        Self { colors }
    }

    /// Returns the derived sRGB color for one semantic token kind.
    #[must_use]
    pub const fn color(&self, kind: SemanticTokenKind) -> RgbColor {
        self.colors[kind.index()]
    }
}

/// One line-relative LSP semantic token span overriding lower-priority lexical tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticTokenSpan {
    pub start_byte: u32,
    pub end_byte: u32,
    pub kind: SemanticTokenKind,
    pub italic: bool,
    pub underline: bool,
}

/// Revision-gated LSP semantic token overlay that strictly overrides base lexical spans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemanticTokenOverlay {
    revision: Option<DocumentRevision>,
    lines: BTreeMap<u64, Vec<SemanticTokenSpan>>,
}

impl SemanticTokenOverlay {
    /// Creates an empty overlay with no active LSP semantic tokens.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            revision: None,
            lines: BTreeMap::new(),
        }
    }

    /// Replaces tokens for `line` under `revision`, clearing stale entries on revision change.
    pub fn set_line(
        &mut self,
        revision: DocumentRevision,
        line: u64,
        mut spans: Vec<SemanticTokenSpan>,
    ) {
        if self.revision != Some(revision) {
            self.lines.clear();
            self.revision = Some(revision);
        }
        spans.retain(|s| s.start_byte < s.end_byte);
        spans.sort_by_key(|s| (s.start_byte, s.end_byte));
        self.lines.insert(line, spans);
    }

    /// Drops all cached semantic tokens when the document revision advances.
    pub fn clear_if_stale(&mut self, active_revision: DocumentRevision) {
        if self.revision != Some(active_revision) {
            self.lines.clear();
            self.revision = None;
        }
    }

    /// Returns LSP override spans for `line` only when the revision matches exactly.
    #[must_use]
    pub fn get_line(
        &self,
        active_revision: DocumentRevision,
        line: u64,
    ) -> Option<&[SemanticTokenSpan]> {
        if self.revision != Some(active_revision) {
            return None;
        }
        self.lines.get(&line).map(Vec::as_slice)
    }

    /// Merges base lexical spans with LSP semantic tokens, letting LSP strictly win on overlaps.
    #[must_use]
    pub fn merge_line(
        &self,
        active_revision: DocumentRevision,
        line: u64,
        base: &[SemanticTokenSpan],
    ) -> Vec<SemanticTokenSpan> {
        let Some(overrides) = self.get_line(active_revision, line) else {
            return base.to_vec();
        };
        if overrides.is_empty() {
            return base.to_vec();
        }
        let mut merged = Vec::with_capacity(base.len() + overrides.len());
        for &b in base {
            let mut cursor = b.start_byte;
            for &ov in overrides {
                if ov.end_byte <= cursor {
                    continue;
                }
                if ov.start_byte >= b.end_byte {
                    break;
                }
                if ov.start_byte > cursor {
                    merged.push(SemanticTokenSpan {
                        start_byte: cursor,
                        end_byte: ov.start_byte,
                        ..b
                    });
                }
                cursor = cursor.max(ov.end_byte);
                if cursor >= b.end_byte {
                    break;
                }
            }
            if cursor < b.end_byte {
                merged.push(SemanticTokenSpan {
                    start_byte: cursor,
                    end_byte: b.end_byte,
                    ..b
                });
            }
        }
        merged.extend_from_slice(overrides);
        merged.sort_by_key(|s| (s.start_byte, s.end_byte));
        merged
    }
}
