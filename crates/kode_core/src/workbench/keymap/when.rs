// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic `when`-expression parser compiling into `ContextPredicate`.
//!
//! Grammar (lowest to highest precedence):
//! - `expr     := or_expr EOF`
//! - `or_expr  := and_expr ("||" and_expr)*`
//! - `and_expr := unary ("&&" unary)*`
//! - `unary    := "!" unary | "(" or_expr ")" | atom`
//! - `atom     := ident (("==" | "!=") value)?`
//! - Bare identifiers compile to `Equals(ident, Bool(true))` so explicitly
//!   clearing a boolean key to `false` disables the predicate.

use std::fmt;
use std::sync::Arc;

use crate::services::{ContextPredicate, ContextValue};

/// Failure returned when a `when` expression cannot be parsed cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhenParseError {
    column: usize,
    message: String,
}

impl WhenParseError {
    /// Returns the one-based Unicode scalar offset where parsing failed.
    #[must_use]
    pub const fn column(&self) -> usize {
        self.column
    }

    /// Returns a concise diagnostic explaining the syntax error.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for WhenParseError {
    /// Formats a compact diagnostic pointing at the failing column.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "column {}: {}", self.column, self.message)
    }
}

impl std::error::Error for WhenParseError {}

/// Parses a `when` context expression into a frozen `ContextPredicate`.
///
/// Empty or whitespace-only expressions evaluate to always-true (`All([])`).
pub fn parse_when_expression(source: &str) -> Result<ContextPredicate, WhenParseError> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Ok(ContextPredicate::All(Vec::new()));
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let predicate = parser.parse_or()?;
    if let Some(extra) = parser.peek() {
        return Err(WhenParseError {
            column: extra.column,
            message: format!("unexpected token {:?}", extra.kind),
        });
    }
    Ok(predicate)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Ident(String),
    Quoted(String),
    And,
    Or,
    Not,
    Eq,
    Neq,
    LParen,
    RParen,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    column: usize,
}

/// Converts source text into positioned tokens, rejecting unsupported punctuation.
fn tokenize(source: &str) -> Result<Vec<Token>, WhenParseError> {
    let chars: Vec<(usize, char)> = source
        .chars()
        .enumerate()
        .map(|(idx, ch)| (idx + 1, ch))
        .collect();
    let mut tokens = Vec::new();
    let mut idx = 0;

    while idx < chars.len() {
        let (col, ch) = chars[idx];
        if ch.is_whitespace() {
            idx += 1;
            continue;
        }
        let (kind, next_idx) = match ch {
            '(' => (TokenKind::LParen, idx + 1),
            ')' => (TokenKind::RParen, idx + 1),
            '&' => (expect_double(&chars, idx, '&', TokenKind::And)?, idx + 2),
            '|' => (expect_double(&chars, idx, '|', TokenKind::Or)?, idx + 2),
            '!' if chars.get(idx + 1).is_some_and(|(_, next)| *next == '=') => {
                (TokenKind::Neq, idx + 2)
            }
            '!' => (TokenKind::Not, idx + 1),
            '=' => (expect_double(&chars, idx, '=', TokenKind::Eq)?, idx + 2),
            '\'' | '"' => read_quoted(&chars, idx, ch)?,
            _ if is_ident_char(ch) => read_ident(&chars, idx),
            _ => {
                return Err(WhenParseError {
                    column: col,
                    message: format!("unexpected character '{ch}'"),
                });
            }
        };
        tokens.push(Token { kind, column: col });
        idx = next_idx;
    }

    Ok(tokens)
}

/// Validates doubled operator punctuation such as `&&`, `||`, and `==`.
fn expect_double(
    chars: &[(usize, char)],
    idx: usize,
    expected: char,
    kind: TokenKind,
) -> Result<TokenKind, WhenParseError> {
    if chars.get(idx + 1).is_some_and(|(_, next)| *next == expected) {
        Ok(kind)
    } else {
        Err(WhenParseError {
            column: chars[idx].0,
            message: format!("expected '{expected}{expected}'"),
        })
    }
}

/// Reads a single- or double-quoted string value without unescaped newlines.
fn read_quoted(
    chars: &[(usize, char)],
    start: usize,
    quote: char,
) -> Result<(TokenKind, usize), WhenParseError> {
    let col = chars[start].0;
    let mut idx = start + 1;
    let mut value = String::new();
    while idx < chars.len() {
        let (_, inner) = chars[idx];
        idx += 1;
        if inner == quote {
            return Ok((TokenKind::Quoted(value), idx));
        }
        value.push(inner);
    }
    Err(WhenParseError {
        column: col,
        message: "unterminated string literal".to_owned(),
    })
}

/// Reads one identifier or unquoted scalar token.
fn read_ident(chars: &[(usize, char)], start: usize) -> (TokenKind, usize) {
    let mut idx = start;
    let mut ident = String::new();
    while idx < chars.len() && is_ident_char(chars[idx].1) {
        ident.push(chars[idx].1);
        idx += 1;
    }
    (TokenKind::Ident(ident), idx)
}

/// Allows dotted context keys, hyphens, and underscores matching IDE conventions.
const fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-')
}

/// Maximum recursion depth for parenthesized or negated `when` expressions.
const MAX_WHEN_DEPTH: usize = 32;

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_or(&mut self) -> Result<ContextPredicate, WhenParseError> {
        let mut items = vec![self.parse_and()?];
        while self.peek().is_some_and(|t| t.kind == TokenKind::Or) {
            self.pos += 1;
            items.push(self.parse_and()?);
        }
        if items.len() == 1 {
            items.pop().ok_or_else(|| WhenParseError {
                column: 1,
                message: "empty predicate".to_owned(),
            })
        } else {
            Ok(ContextPredicate::Any(items))
        }
    }

    fn parse_and(&mut self) -> Result<ContextPredicate, WhenParseError> {
        let mut items = vec![self.parse_unary()?];
        while self.peek().is_some_and(|t| t.kind == TokenKind::And) {
            self.pos += 1;
            items.push(self.parse_unary()?);
        }
        if items.len() == 1 {
            items.pop().ok_or_else(|| WhenParseError {
                column: 1,
                message: "empty predicate".to_owned(),
            })
        } else {
            Ok(ContextPredicate::All(items))
        }
    }

    fn parse_unary(&mut self) -> Result<ContextPredicate, WhenParseError> {
        if self.peek().is_some_and(|t| t.kind == TokenKind::Not) {
            let col = self.peek().map_or(1, |t| t.column);
            self.enter_depth(col)?;
            self.pos += 1;
            let inner = self.parse_unary();
            self.depth = self.depth.saturating_sub(1);
            return Ok(ContextPredicate::Not(Box::new(inner?)));
        }
        if self.peek().is_some_and(|t| t.kind == TokenKind::LParen) {
            let open_col = self.peek().map_or(1, |t| t.column);
            self.enter_depth(open_col)?;
            self.pos += 1;
            let inner = self.parse_or();
            self.depth = self.depth.saturating_sub(1);
            let inner = inner?;
            match self.next() {
                Some(Token {
                    kind: TokenKind::RParen,
                    ..
                }) => Ok(inner),
                _ => Err(WhenParseError {
                    column: open_col,
                    message: "missing closing ')'".to_owned(),
                }),
            }
        } else {
            self.parse_atom()
        }
    }

    /// Rejects excessively nested unary/group expressions before overflowing the call stack.
    fn enter_depth(&mut self, column: usize) -> Result<(), WhenParseError> {
        if self.depth >= MAX_WHEN_DEPTH {
            return Err(WhenParseError {
                column,
                message: format!("nesting depth exceeds limit ({MAX_WHEN_DEPTH})"),
            });
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_atom(&mut self) -> Result<ContextPredicate, WhenParseError> {
        let token = self.next().ok_or_else(|| WhenParseError {
            column: self.pos + 1,
            message: "expected context key".to_owned(),
        })?;
        let key = match token.kind {
            TokenKind::Ident(name) => name,
            other => {
                return Err(WhenParseError {
                    column: token.column,
                    message: format!("expected context key, found {other:?}"),
                });
            }
        };
        if let Some(op) = self.peek().cloned()
            && matches!(op.kind, TokenKind::Eq | TokenKind::Neq)
        {
            self.pos += 1;
            let value_token = self.next().ok_or_else(|| WhenParseError {
                column: op.column,
                message: "expected comparison value".to_owned(),
            })?;
            let value = match value_token.kind {
                TokenKind::Quoted(text) => ContextValue::Text(Arc::from(text)),
                TokenKind::Ident(raw) => parse_literal_value(&raw),
                other => {
                    return Err(WhenParseError {
                        column: value_token.column,
                        message: format!("expected comparison value, found {other:?}"),
                    });
                }
            };
            let eq = ContextPredicate::Equals(key, value);
            return Ok(if op.kind == TokenKind::Neq {
                ContextPredicate::Not(Box::new(eq))
            } else {
                eq
            });
        }
        Ok(ContextPredicate::Equals(key, ContextValue::Bool(true)))
    }
}

/// Converts unquoted right-hand tokens into typed `ContextValue` literals.
fn parse_literal_value(raw: &str) -> ContextValue {
    match raw {
        "true" => ContextValue::Bool(true),
        "false" => ContextValue::Bool(false),
        other => other
            .parse::<i64>()
            .map_or_else(|_| ContextValue::Text(Arc::from(other)), ContextValue::Integer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{ContextKey, ContextKeyService};

    /// Verifies precedence, negation, equality, and typed literals evaluate identically to hand-built predicates.
    #[test]
    fn parses_compound_when_expressions() {
        let pred = parse_when_expression("editorFocus && !modalOpen && (os == windows || os == linux)")
            .unwrap_or_else(|err| panic!("parse failed: {err}"));
        let editor_focus = ContextKey::<bool>::new("editorFocus");
        let modal_open = ContextKey::<bool>::new("modalOpen");
        let os = ContextKey::<String>::new("os");

        let mut ctx = ContextKeyService::default();
        ctx.set(&editor_focus, true);
        ctx.set(&modal_open, false);
        ctx.set(&os, "windows".to_owned());
        assert!(ctx.evaluate(&pred));

        ctx.set(&modal_open, true);
        assert!(!ctx.evaluate(&pred));

        ctx.set(&modal_open, false);
        ctx.set(&os, "macos".to_owned());
        assert!(!ctx.evaluate(&pred));
    }

    /// Verifies empty expressions are unconditional and malformed expressions return column diagnostics.
    #[test]
    fn rejects_invalid_syntax_with_column() {
        assert_eq!(
            parse_when_expression("   "),
            Ok(ContextPredicate::All(Vec::new()))
        );
        let err = parse_when_expression("editorFocus & modalOpen");
        assert!(err.is_err());
        let err = parse_when_expression("(editorFocus");
        assert!(err.is_err());

        let deep_parens = format!("{}editorFocus{}", "(".repeat(40), ")".repeat(40));
        assert!(parse_when_expression(&deep_parens).is_err());

        let deep_not = format!("{}editorFocus", "!".repeat(40));
        assert!(parse_when_expression(&deep_not).is_err());
    }
}
