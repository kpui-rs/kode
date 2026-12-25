// @author kongweiguang
#![deny(unsafe_code)]

//! Runtime evaluator for parsed Fluent message patterns.
//!
//! Handles named variable interpolation, exact numeric plus CLDR cardinal plural
//! matching, `$platform` selection, bounded message references with cycle
//! detection, fallback catalog resolution, and debug missing-key markers.

use super::ast::{MessagePattern, ParsedCatalog, PatternPart, SelectVariant};

/// Maximum nesting depth permitted for `{ other-key }` message references.
pub const MAX_MESSAGE_REF_DEPTH: usize = 8;

/// Built-in supported UI locales for the Kode workbench.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LocaleId {
    /// Source and fallback locale (`en-US`).
    #[default]
    EnUs,
    /// Simplified Chinese locale (`zh-CN`).
    ZhCn,
}

impl LocaleId {
    /// All built-in locales in stable order.
    pub const ALL: [Self; 2] = [Self::EnUs, Self::ZhCn];

    /// Returns the BCP-47 locale tag string.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::ZhCn => "zh-CN",
        }
    }

    /// Returns the native-script label shown in language pickers.
    #[must_use]
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::EnUs => "English (US)",
            Self::ZhCn => "简体中文", // I18N-ALLOW: locale endonym
        }
    }

    /// Returns the dense atomic storage index for this locale.
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::EnUs => 0,
            Self::ZhCn => 1,
        }
    }

    /// Decodes a stored atomic index, falling back to `EnUs` for unknown values.
    #[must_use]
    pub const fn from_index(index: u8) -> Self {
        match index {
            1 => Self::ZhCn,
            _ => Self::EnUs,
        }
    }
}

/// Typed argument passed into Fluent message formatting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgValue<'a> {
    /// Borrowed UTF-8 string value.
    Str(&'a str),
    /// Signed integer used for both interpolation and plural/exact selection.
    Int(i64),
}

impl<'a> ArgValue<'a> {
    /// Writes the formatted representation into `out`.
    fn write_into(self, out: &mut String) {
        match self {
            Self::Str(s) => out.push_str(s),
            Self::Int(n) => {
                use core::fmt::Write as _;
                let _ = write!(out, "{n}");
            }
        }
    }
}

/// Returns the normalized platform selector key for the current build target.
#[must_use]
pub const fn current_platform() -> &'static str {
    match std::env::consts::OS.as_bytes() {
        b"windows" => "windows",
        b"macos" => "macos",
        b"linux" => "linux",
        _ => std::env::consts::OS,
    }
}

/// Evaluation environment for formatting a Fluent key against primary and fallback catalogs.
#[derive(Clone, Copy, Debug)]
pub struct EvalContext<'a> {
    /// Locale controlling CLDR plural category selection.
    pub locale: LocaleId,
    /// Named interpolation and selector arguments.
    pub args: &'a [(&'a str, ArgValue<'a>)],
    /// Platform selector value used when `$platform` is not explicitly supplied in `args`.
    pub platform: &'a str,
    /// Active locale catalog checked first.
    pub primary: &'a ParsedCatalog,
    /// Source fallback catalog (`en-US`) checked when `primary` lacks the key.
    pub fallback: &'a ParsedCatalog,
    /// When `true`, missing keys format as `[[MISSING:key]]` instead of the raw key.
    pub debug_missing: bool,
}

/// Formats `key` using `ctx`, returning `(rendered_text, was_missing)`.
#[must_use]
pub fn format_message_checked(ctx: &EvalContext<'_>, key: &str) -> (String, bool) {
    let mut visited = Vec::with_capacity(4);
    let mut out = String::new();
    let missing = eval_entry(ctx, key, false, &mut visited, &mut out);
    (out, missing)
}

/// Formats `key` using `ctx`, returning the final rendered string.
#[must_use]
pub fn format_message(ctx: &EvalContext<'_>, key: &str) -> String {
    format_message_checked(ctx, key).0
}

fn eval_entry(
    ctx: &EvalContext<'_>,
    key: &str,
    is_term: bool,
    visited: &mut Vec<String>,
    out: &mut String,
) -> bool {
    let visit_id = if is_term {
        format!("-{key}")
    } else {
        key.to_owned()
    };
    if visited.iter().any(|seen| seen == &visit_id) {
        out.push_str("[[CYCLE:");
        out.push_str(&visit_id);
        out.push_str("]]");
        return false;
    }
    if visited.len() >= MAX_MESSAGE_REF_DEPTH {
        out.push_str("[[DEPTH:");
        out.push_str(&visit_id);
        out.push_str("]]");
        return false;
    }

    let pattern = if is_term {
        ctx.primary
            .get_term(key)
            .or_else(|| ctx.fallback.get_term(key))
    } else {
        ctx.primary.get(key).or_else(|| ctx.fallback.get(key))
    };
    let Some(pattern) = pattern else {
        if ctx.debug_missing {
            out.push_str("[[MISSING:");
            out.push_str(&visit_id);
            out.push_str("]]");
        } else {
            out.push_str(&visit_id);
        }
        return true;
    };

    visited.push(visit_id);
    eval_pattern(ctx, pattern, visited, out);
    visited.pop();
    false
}

fn eval_pattern(
    ctx: &EvalContext<'_>,
    pattern: &MessagePattern,
    visited: &mut Vec<String>,
    out: &mut String,
) {
    for part in pattern.parts() {
        match part {
            PatternPart::Text(span) => out.push_str(span),
            PatternPart::Var(name) => match lookup_arg(ctx, name) {
                Some(value) => value.write_into(out),
                None => {
                    out.push_str("{$");
                    out.push_str(name);
                    out.push('}');
                }
            },
            PatternPart::MessageRef(target_key) => {
                let _ = eval_entry(ctx, target_key, false, visited, out);
            }
            PatternPart::TermRef(term_name) => {
                let _ = eval_entry(ctx, term_name, true, visited, out);
            }
            PatternPart::Select { var, variants } => {
                let chosen = select_variant(ctx, var, variants);
                eval_pattern(ctx, &chosen.pattern, visited, out);
            }
        }
    }
}

fn lookup_arg<'a>(ctx: &'a EvalContext<'a>, name: &str) -> Option<ArgValue<'a>> {
    if let Some((_, value)) = ctx.args.iter().find(|(arg_name, _)| *arg_name == name) {
        return Some(*value);
    }
    if name == "platform" {
        return Some(ArgValue::Str(ctx.platform));
    }
    None
}

fn select_variant<'a>(
    ctx: &EvalContext<'_>,
    var: &str,
    variants: &'a [SelectVariant],
) -> &'a SelectVariant {
    let default_variant = variants
        .iter()
        .find(|variant| variant.is_default)
        .unwrap_or(&variants[0]);

    let Some(value) = lookup_arg(ctx, var) else {
        return default_variant;
    };

    match value {
        ArgValue::Str(text) => variants
            .iter()
            .find(|variant| variant.key == text)
            .unwrap_or(default_variant),
        ArgValue::Int(num) => {
            let exact = num.to_string();
            if let Some(hit) = variants.iter().find(|variant| variant.key == exact) {
                return hit;
            }
            let category = plural_category(ctx.locale, num);
            variants
                .iter()
                .find(|variant| variant.key == category)
                .unwrap_or(default_variant)
        }
    }
}

/// Returns the CLDR cardinal plural keyword for supported locales.
#[must_use]
pub const fn plural_category(locale: LocaleId, count: i64) -> &'static str {
    match locale {
        LocaleId::EnUs => {
            if count == 1 {
                "one"
            } else {
                "other"
            }
        }
        // Simplified Chinese has a single cardinal plural category (`other`).
        LocaleId::ZhCn => "other",
    }
}
