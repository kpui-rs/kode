// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic two-letter workspace identity badges used by the IDEA-style topbar.

/// Stable project initials and an eight-color palette slot derived from the project name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectBadge {
    pub initials: String,
    pub color_slot: u8,
}

/// Derives initials and a stable FNV-1a color slot without depending on process-random hashing.
///
/// Explicit delimiters define project tokens first; camel-case boundaries are used for a single
/// undelimited token so names such as `camelCase` remain recognizable as `CC`.
#[must_use]
pub fn derive_project_badge(project_name: &str) -> ProjectBadge {
    let tokens: Vec<&str> = project_name
        .trim()
        .split(|ch: char| is_delimiter(ch))
        .filter(|token| !token.is_empty())
        .collect();

    let initials = match tokens.as_slice() {
        [] => String::from("KO"),
        [single] => initials_for_single_token(single),
        many => initials_for_delimited_tokens(many),
    };
    let normalized = project_name.trim().to_lowercase();
    let hash = normalized
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });

    ProjectBadge {
        initials,
        color_slot: (hash % 8) as u8,
    }
}

/// Treats the agreed ASCII punctuation and all Unicode whitespace as token separators.
fn is_delimiter(ch: char) -> bool {
    matches!(ch, '-' | '_' | '.' | '/' | '\\') || ch.is_whitespace()
}

/// Uses the first character of the first two explicit project tokens.
fn initials_for_delimited_tokens(tokens: &[&str]) -> String {
    let mut initials = String::new();
    for token in tokens.iter().take(2) {
        if let Some(ch) = token.chars().next() {
            push_initial(&mut initials, ch);
        }
    }
    initials
}

/// Extracts two initials from one token, preferring camel-case boundaries before scalar fallback.
fn initials_for_single_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    let mut initials = String::new();
    for (index, ch) in chars.iter().copied().enumerate() {
        if index == 0 || is_camel_boundary(&chars, index) {
            push_initial(&mut initials, ch);
            if initials.chars().count() == 2 {
                return initials;
            }
        }
    }
    for ch in chars.into_iter().skip(1) {
        push_initial(&mut initials, ch);
        if initials.chars().count() == 2 {
            break;
        }
    }
    initials
}

/// Recognizes lower-to-upper and acronym-to-word transitions without splitting CJK scalars.
fn is_camel_boundary(chars: &[char], index: usize) -> bool {
    let current = chars[index];
    let previous = chars[index - 1];
    (current.is_ascii_uppercase() && (previous.is_ascii_lowercase() || previous.is_ascii_digit()))
        || (previous.is_ascii_uppercase()
            && current.is_ascii_uppercase()
            && chars
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_lowercase()))
}

/// Uppercases only ASCII initials and preserves non-ASCII letters as supplied.
fn push_initial(initials: &mut String, ch: char) {
    initials.push(if ch.is_ascii_alphabetic() {
        ch.to_ascii_uppercase()
    } else {
        ch
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Covers the two common explicit ASCII token conventions.
    #[test]
    fn derives_kebab_and_snake_case_initials() {
        assert_eq!(derive_project_badge("agent-gateway").initials, "AG");
        assert_eq!(derive_project_badge("agent_gateway").initials, "AG");
        assert_eq!(derive_project_badge("RuoYi-Vue-Plus").initials, "RV");
    }

    /// Uses camel-case transitions when the name contains no explicit delimiter.
    #[test]
    fn derives_camel_case_and_single_word_initials() {
        assert_eq!(derive_project_badge("camelCase").initials, "CC");
        assert_eq!(derive_project_badge("kode").initials, "KO");
        assert_eq!(derive_project_badge("Ja").initials, "JA");
    }

    /// Preserves one-character names and CJK scalars without lossy byte slicing.
    #[test]
    fn derives_single_character_and_cjk_initials() {
        assert_eq!(derive_project_badge("q").initials, "Q");
        assert_eq!(derive_project_badge("我的项目").initials, "我的");
        assert_eq!(derive_project_badge("ai-agent平台").initials, "AA");
    }

    /// Gives empty names a stable fallback and keeps the hash deterministic across calls.
    #[test]
    fn empty_names_and_color_slots_are_stable() {
        assert_eq!(derive_project_badge("").initials, "KO");
        let first = derive_project_badge("  Agent-Gateway  ");
        let second = derive_project_badge("  Agent-Gateway  ");
        assert_eq!(first, second);
        assert_eq!(
            first.color_slot,
            derive_project_badge("agent-gateway").color_slot
        );
        assert!(first.color_slot < 8);
    }
}
