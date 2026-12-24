// @author kongweiguang

//! Git log filter model with safe CLI argument emission and bounded regex matching.

use std::ffi::OsString;

use super::RawCommitRecord;

/// Complete filter specification for the 3-pane bottom Git Log panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitLogFilter {
    /// Free-text or regex query matched against commit subject and OID.
    pub query: String,
    /// When `true`, interpret `query` with the bounded pure-Rust regex matcher (`.*`).
    pub regex: bool,
    /// When `true`, match text filters case-sensitively (`Cc`).
    pub case_sensitive: bool,
    /// Optional branch or ref name (`None` includes `--all`).
    pub branch: Option<String>,
    /// Optional author substring filter.
    pub author: Option<String>,
    /// Optional inclusive start date (`YYYY-MM-DD`).
    pub date_from: Option<String>,
    /// Optional inclusive end date (`YYYY-MM-DD`).
    pub date_to: Option<String>,
    /// Optional literal repository path filter.
    pub path: Option<String>,
}

impl GitLogFilter {
    /// Returns `true` when no filtering constraints are active.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.query.trim().is_empty()
            && self.branch.as_deref().is_none_or(str::is_empty)
            && self.author.as_deref().is_none_or(str::is_empty)
            && self.date_from.as_deref().is_none_or(str::is_empty)
            && self.date_to.as_deref().is_none_or(str::is_empty)
            && self.path.as_deref().is_none_or(str::is_empty)
    }

    /// Appends literal, shell-free `git log` filter arguments using pinned tip OIDs when provided.
    pub(super) fn append_git_log_args_with_tips(
        &self,
        args: &mut Vec<OsString>,
        pinned_tips: Option<&[super::GitOid]>,
    ) {
        if let Some(author) = self.author.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(OsString::from(format!("--author={}", author.trim())));
            if !self.case_sensitive {
                args.push(OsString::from("--regexp-ignore-case"));
            }
        }
        if let Some(from) = self.date_from.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(OsString::from(format!("--since={}", from.trim())));
        }
        if let Some(to) = self.date_to.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(OsString::from(format!("--until={}", to.trim())));
        }
        if let Some(tips) = pinned_tips.filter(|tips| !tips.is_empty()) {
            for tip in tips {
                args.push(OsString::from(tip.as_str()));
            }
        } else if let Some(branch) = self.branch.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(OsString::from(branch.trim()));
        } else {
            args.push(OsString::from("--all"));
        }
        if let Some(path) = self.path.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push(OsString::from("--"));
            args.push(OsString::from(path.trim()));
        }
    }

    /// Applies query, regex, and case-sensitivity filters against one parsed commit record.
    #[must_use]
    pub fn matches_record(&self, record: &RawCommitRecord) -> bool {
        let query = self.query.trim();
        if !query.is_empty() {
            let matched = if self.regex {
                matches_regex(query, &record.subject, self.case_sensitive)
                    || matches_regex(query, record.oid.as_str(), self.case_sensitive)
            } else if self.case_sensitive {
                record.subject.contains(query) || record.oid.as_str().contains(query)
            } else {
                let needle = query.to_lowercase();
                record.subject.to_lowercase().contains(&needle)
                    || record.oid.as_str().to_lowercase().contains(&needle)
            };
            if !matched {
                return false;
            }
        }
        if let Some(author) = self.author.as_deref().filter(|s| !s.trim().is_empty()) {
            let ok = if self.case_sensitive {
                record.author.contains(author.trim()) || record.author_email.contains(author.trim())
            } else {
                let needle = author.trim().to_lowercase();
                record.author.to_lowercase().contains(&needle)
                    || record.author_email.to_lowercase().contains(&needle)
            };
            if !ok {
                return false;
            }
        }
        true
    }
}

/// Bounded Thompson-style regex matcher supporting `.`, `*`, `+`, `?`, `^`, `$`, `|`, and `[]`.
fn matches_regex(pattern: &str, text: &str, case_sensitive: bool) -> bool {
    let pat = if case_sensitive {
        pattern.to_owned()
    } else {
        pattern.to_lowercase()
    };
    let hay = if case_sensitive {
        text.to_owned()
    } else {
        text.to_lowercase()
    };
    let chars: Vec<char> = hay.chars().collect();
    for branch in split_top_level_alternation(&pat) {
        let anchored_start = branch.starts_with('^');
        let anchored_end = branch.ends_with('$') && !branch.ends_with("\\$");
        let core = branch
            .strip_prefix('^')
            .unwrap_or(branch)
            .strip_suffix('$')
            .filter(|_| anchored_end)
            .unwrap_or_else(|| branch.strip_prefix('^').unwrap_or(branch));
        let tokens = compile_tokens(core);
        let starts = if anchored_start {
            0..=0
        } else {
            0..=chars.len()
        };
        for start in starts {
            if match_tokens(&tokens, &chars, start, anchored_end, 0) {
                return true;
            }
        }
    }
    false
}

const MAX_REGEX_STEPS: usize = 20_000;

#[derive(Clone, Debug)]
enum Atom {
    Any,
    Literal(char),
    Digit,
    Word,
    Space,
    Class { negated: bool, chars: Vec<char> },
}

#[derive(Clone, Copy, Debug)]
enum Quantifier {
    Once,
    ZeroOrMore,
    OneOrMore,
    Optional,
}

#[derive(Clone, Debug)]
struct Token {
    atom: Atom,
    quant: Quantifier,
}

fn split_top_level_alternation(pattern: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_class = false;
    let mut escaped = false;
    let mut start = 0_usize;
    for (idx, ch) in pattern.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '|' if !in_class => {
                parts.push(&pattern[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&pattern[start..]);
    parts
}

fn compile_tokens(pattern: &str) -> Vec<Token> {
    let mut chars = pattern.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(ch) = chars.next() {
        let atom = match ch {
            '.' => Atom::Any,
            '\\' => match chars.next() {
                Some('d') => Atom::Digit,
                Some('w') => Atom::Word,
                Some('s') => Atom::Space,
                Some(esc) => Atom::Literal(esc),
                None => Atom::Literal('\\'),
            },
            '[' => {
                let negated = chars.peek() == Some(&'^');
                if negated {
                    let _ = chars.next();
                }
                let mut list = Vec::new();
                while let Some(c) = chars.next() {
                    if c == ']' {
                        break;
                    }
                    if chars.peek() == Some(&'-') {
                        let _ = chars.next();
                        if let Some(end) = chars.next() {
                            for code in (c as u32)..=(end as u32) {
                                if let Some(expanded) = char::from_u32(code) {
                                    list.push(expanded);
                                }
                            }
                            continue;
                        }
                    }
                    list.push(c);
                }
                Atom::Class {
                    negated,
                    chars: list,
                }
            }
            other => Atom::Literal(other),
        };
        let quant = match chars.peek() {
            Some('*') => {
                let _ = chars.next();
                Quantifier::ZeroOrMore
            }
            Some('+') => {
                let _ = chars.next();
                Quantifier::OneOrMore
            }
            Some('?') => {
                let _ = chars.next();
                Quantifier::Optional
            }
            _ => Quantifier::Once,
        };
        tokens.push(Token { atom, quant });
    }
    tokens
}

fn match_tokens(
    tokens: &[Token],
    hay: &[char],
    pos: usize,
    anchored_end: bool,
    depth: usize,
) -> bool {
    if depth > MAX_REGEX_STEPS {
        return false;
    }
    let Some(token) = tokens.first() else {
        return !anchored_end || pos == hay.len();
    };
    let rest = &tokens[1..];
    match token.quant {
        Quantifier::Once => {
            hay.get(pos)
                .is_some_and(|ch| atom_matches(&token.atom, *ch))
                && match_tokens(rest, hay, pos + 1, anchored_end, depth + 1)
        }
        Quantifier::Optional => {
            let with_one = hay
                .get(pos)
                .is_some_and(|ch| atom_matches(&token.atom, *ch))
                && match_tokens(rest, hay, pos + 1, anchored_end, depth + 1);
            with_one || match_tokens(rest, hay, pos, anchored_end, depth + 1)
        }
        Quantifier::ZeroOrMore => {
            let mut end = pos;
            while end < hay.len() && atom_matches(&token.atom, hay[end]) {
                end += 1;
            }
            (pos..=end)
                .rev()
                .any(|next| match_tokens(rest, hay, next, anchored_end, depth + 1))
        }
        Quantifier::OneOrMore => {
            let mut end = pos;
            while end < hay.len() && atom_matches(&token.atom, hay[end]) {
                end += 1;
            }
            end > pos
                && ((pos + 1)..=end)
                    .rev()
                    .any(|next| match_tokens(rest, hay, next, anchored_end, depth + 1))
        }
    }
}

fn atom_matches(atom: &Atom, ch: char) -> bool {
    match atom {
        Atom::Any => ch != '\n',
        Atom::Literal(expected) => ch == *expected,
        Atom::Digit => ch.is_ascii_digit(),
        Atom::Word => ch.is_alphanumeric() || ch == '_',
        Atom::Space => ch.is_whitespace(),
        Atom::Class { negated, chars } => {
            let found = chars.contains(&ch);
            if *negated { !found } else { found }
        }
    }
}
