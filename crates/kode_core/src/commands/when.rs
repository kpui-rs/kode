// @author kongweiguang
#![deny(unsafe_code)]

//! Context key container and zero-allocation `WhenExpr` parser/evaluator supporting
//! `&&`, `||`, `!`, `==`, `!=`, and parentheses.

use core::fmt;

/// Zero-allocation context key snapshot evaluated against keybinding `WhenExpr` guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WhenContext<'a> {
    true_keys: &'a [&'static str],
    values: &'a [(&'static str, &'static str)],
}

impl<'a> WhenContext<'a> {
    /// Builds a context from active boolean flags (`true_keys`) and string key-value pairs.
    #[must_use]
    pub const fn new(
        true_keys: &'a [&'static str],
        values: &'a [(&'static str, &'static str)],
    ) -> Self {
        Self { true_keys, values }
    }

    /// Creates a context containing only boolean true keys.
    #[must_use]
    pub const fn flags(true_keys: &'a [&'static str]) -> Self {
        Self {
            true_keys,
            values: &[],
        }
    }

    /// Returns `true` when `key` is set to true in this context.
    #[must_use]
    pub fn is_true(&self, key: &str) -> bool {
        self.true_keys.contains(&key)
    }

    /// Returns the string value associated with `key`, if present.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }
}

/// Error returned when parsing a malformed `WhenExpr` source string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhenParseError {
    pub message: String,
    pub offset: usize,
}

impl fmt::Display for WhenParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid when expression at {}: {}", self.offset, self.message)
    }
}

impl core::error::Error for WhenParseError {}

/// Compiled boolean predicate tree guarding keybindings and action availability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhenExpr {
    /// Bare context flag (`editorTextFocus`).
    Flag(String),
    /// Equality comparison (`editorLangId == 'rust'`).
    Eq(String, String),
    /// Inequality comparison (`mode != 'insert'`).
    Neq(String, String),
    /// Logical negation (`!inDiffView`).
    Not(Box<Self>),
    /// Logical conjunction (`a && b`).
    And(Box<Self>, Box<Self>),
    /// Logical disjunction (`a || b`).
    Or(Box<Self>, Box<Self>),
}

impl WhenExpr {
    /// Parses a `WhenExpr` string honoring precedence: `()` > `!` > `&&` > `||`.
    pub fn parse(input: &str) -> Result<Self, WhenParseError> {
        let mut parser = Parser { src: input, pos: 0 };
        let expr = parser.parse_or()?;
        parser.skip_ws();
        if parser.pos < parser.src.len() {
            return Err(WhenParseError {
                message: format!("unexpected trailing token '{}'", &parser.src[parser.pos..]),
                offset: parser.pos,
            });
        }
        Ok(expr)
    }

    /// Evaluates this predicate against `ctx` with zero heap allocations.
    #[must_use]
    pub fn eval(&self, ctx: &WhenContext<'_>) -> bool {
        match self {
            Self::Flag(key) => ctx.is_true(key),
            Self::Eq(key, expected) => ctx.value(key) == Some(expected.as_str()),
            Self::Neq(key, expected) => ctx.value(key) != Some(expected.as_str()),
            Self::Not(inner) => !inner.eval(ctx),
            Self::And(left, right) => left.eval(ctx) && right.eval(ctx),
            Self::Or(left, right) => left.eval(ctx) || right.eval(ctx),
        }
    }

    /// Renders this expression back into canonical infix syntax.
    #[must_use]
    pub fn format_canonical(&self) -> String {
        match self {
            Self::Flag(k) => k.clone(),
            Self::Eq(k, v) => format!("{k} == '{v}'"),
            Self::Neq(k, v) => format!("{k} != '{v}'"),
            Self::Not(inner) => match inner.as_ref() {
                Self::Flag(_) | Self::Eq(_, _) | Self::Neq(_, _) => {
                    format!("!{}", inner.format_canonical())
                }
                _ => format!("!({})", inner.format_canonical()),
            },
            Self::And(a, b) => format!("{} && {}", a.format_canonical(), b.format_canonical()),
            Self::Or(a, b) => format!("{} || {}", a.format_canonical(), b.format_canonical()),
        }
    }
}

/// Conservatively checks whether two optional `WhenExpr` guards can both be satisfied simultaneously.
///
/// Rationale: static conflict detection flags overlapping bindings without false positives on
/// explicitly mutually exclusive scopes (for example `inDiffView` vs `!inDiffView`, or
/// `editorTextFocus` vs `gitLogFocus` which are distinct focus targets in the workbench).
#[must_use]
pub fn when_may_overlap(a: Option<&WhenExpr>, b: Option<&WhenExpr>) -> bool {
    let (Some(ea), Some(eb)) = (a, b) else {
        return true;
    };
    let mut lits_a = Vec::new();
    let mut lits_b = Vec::new();
    collect_conjunctive_literals(ea, &mut lits_a);
    collect_conjunctive_literals(eb, &mut lits_b);
    for &(key_a, neg_a) in &lits_a {
        for &(key_b, neg_b) in &lits_b {
            if key_a == key_b && neg_a != neg_b {
                return false;
            }
            if !neg_a && !neg_b && is_mutually_exclusive_focus(key_a, key_b) {
                return false;
            }
        }
    }
    // Check disjunctive branches where every branch of `ea` is exclusive with `eb` (and vice versa).
    if let WhenExpr::Or(left, right) = ea {
        return when_may_overlap(Some(left), Some(eb)) || when_may_overlap(Some(right), Some(eb));
    }
    if let WhenExpr::Or(left, right) = eb {
        return when_may_overlap(Some(ea), Some(left)) || when_may_overlap(Some(ea), Some(right));
    }
    true
}

fn collect_conjunctive_literals<'a>(expr: &'a WhenExpr, out: &mut Vec<(&'a str, bool)>) {
    match expr {
        WhenExpr::Flag(k) => out.push((k.as_str(), false)),
        WhenExpr::Not(inner) => {
            if let WhenExpr::Flag(k) = inner.as_ref() {
                out.push((k.as_str(), true));
            }
        }
        WhenExpr::And(a, b) => {
            collect_conjunctive_literals(a, out);
            collect_conjunctive_literals(b, out);
        }
        WhenExpr::Or(_, _) | WhenExpr::Eq(_, _) | WhenExpr::Neq(_, _) => {}
    }
}

/// Returns `true` for focus keys that cannot hold keyboard focus at the same instant.
fn is_mutually_exclusive_focus(a: &str, b: &str) -> bool {
    const EXCLUSIVE_FOCUS: &[&str] = &[
        "editorTextFocus",
        "gitLogFocus",
        "commitPanelFocus",
        "projectFocus",
        "terminalFocus",
        "findInputFocus",
        "inHexViewer",
    ];
    a != b && EXCLUSIVE_FOCUS.contains(&a) && EXCLUSIVE_FOCUS.contains(&b)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while let Some(ch) = self.src[self.pos..].chars().next() {
            if ch.is_ascii_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn consume_str(&mut self, token: &str) -> bool {
        self.skip_ws();
        if self.src[self.pos..].starts_with(token) {
            self.pos += token.len();
            true
        } else {
            false
        }
    }

    fn parse_or(&mut self) -> Result<WhenExpr, WhenParseError> {
        let mut expr = self.parse_and()?;
        while self.consume_str("||") {
            let rhs = self.parse_and()?;
            expr = WhenExpr::Or(Box::new(expr), Box::new(rhs));
        }
        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<WhenExpr, WhenParseError> {
        let mut expr = self.parse_unary()?;
        while self.consume_str("&&") {
            let rhs = self.parse_unary()?;
            expr = WhenExpr::And(Box::new(expr), Box::new(rhs));
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<WhenExpr, WhenParseError> {
        self.skip_ws();
        if self.src[self.pos..].starts_with('!')
            && !self.src[self.pos..].starts_with("!=")
        {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Ok(WhenExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<WhenExpr, WhenParseError> {
        self.skip_ws();
        if self.consume_str("(") {
            let inner = self.parse_or()?;
            if !self.consume_str(")") {
                return Err(WhenParseError {
                    message: "expected closing ')'".to_owned(),
                    offset: self.pos,
                });
            }
            return Ok(inner);
        }
        let ident = self.parse_ident()?;
        if self.consume_str("==") {
            let value = self.parse_value()?;
            return Ok(WhenExpr::Eq(ident, value));
        }
        if self.consume_str("!=") {
            let value = self.parse_value()?;
            return Ok(WhenExpr::Neq(ident, value));
        }
        Ok(WhenExpr::Flag(ident))
    }

    fn parse_ident(&mut self) -> Result<String, WhenParseError> {
        self.skip_ws();
        let start = self.pos;
        for (rel, ch) in self.src[start..].char_indices() {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
                self.pos = start + rel + ch.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(WhenParseError {
                message: "expected context identifier".to_owned(),
                offset: self.pos,
            });
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn parse_value(&mut self) -> Result<String, WhenParseError> {
        self.skip_ws();
        if let Some(quote) = self.src[self.pos..].chars().next()
            && (quote == '\'' || quote == '"')
        {
            self.pos += quote.len_utf8();
            let start = self.pos;
            while let Some(ch) = self.src[self.pos..].chars().next() {
                if ch == quote {
                    let value = self.src[start..self.pos].to_owned();
                    self.pos += quote.len_utf8();
                    return Ok(value);
                }
                self.pos += ch.len_utf8();
            }
            return Err(WhenParseError {
                message: "unterminated string literal".to_owned(),
                offset: start,
            });
        }
        self.parse_ident()
    }
}
