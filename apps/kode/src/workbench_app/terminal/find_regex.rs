// @author kongweiguang
#![deny(unsafe_code)]

//! Linear-time Thompson NFA regex parser for terminal scrollback search.
//!
//! Avoids external regex dependencies while preventing catastrophic backtracking by simulating
//! active NFA state sets across Unicode scalar positions.

mod vm;

pub(crate) use self::vm::find_regex_matches;

const MAX_REPEAT: usize = 64;

#[derive(Clone, Debug)]
pub(super) enum CharMatcher {
    Any,
    Literal(char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
        specials: Vec<Self>,
    },
}

impl CharMatcher {
    pub(super) fn matches(&self, ch: char, case_sensitive: bool) -> bool {
        match self {
            Self::Any => ch != '\n' && ch != '\r',
            Self::Literal(target) => chars_eq(ch, *target, case_sensitive),
            Self::Digit => ch.is_ascii_digit(),
            Self::NonDigit => !ch.is_ascii_digit(),
            Self::Word => is_word_char(ch),
            Self::NonWord => !is_word_char(ch),
            Self::Space => ch.is_whitespace(),
            Self::NonSpace => !ch.is_whitespace(),
            Self::Class {
                negated,
                ranges,
                specials,
            } => {
                let hit = ranges
                    .iter()
                    .any(|&(lo, hi)| char_in_range(ch, lo, hi, case_sensitive))
                    || specials.iter().any(|s| s.matches(ch, case_sensitive));
                if *negated { !hit } else { hit }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Anchor {
    Start,
    End,
    WordBoundary,
}

#[derive(Clone, Debug)]
pub(super) enum Atom {
    Matcher(CharMatcher),
    Anchor(Anchor),
    Group(Expr),
}

#[derive(Clone, Debug)]
pub(super) struct Quantified {
    pub(super) atom: Atom,
    pub(super) min: usize,
    pub(super) max: Option<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct Expr {
    pub(super) branches: Vec<Vec<Quantified>>,
}

pub(super) struct Parser {
    pub(super) chars: Vec<char>,
    pub(super) pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    pub(super) fn parse_expr(&mut self, stop_at_paren: bool) -> Result<Expr, String> {
        let mut branches = vec![self.parse_branch(stop_at_paren)?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_branch(stop_at_paren)?);
        }
        if stop_at_paren {
            if self.next() != Some(')') {
                return Err("unclosed '(' in regex".to_string());
            }
        } else if self.peek() == Some(')') {
            return Err("unmatched ')' in regex".to_string());
        }
        Ok(Expr { branches })
    }

    fn parse_branch(&mut self, stop_at_paren: bool) -> Result<Vec<Quantified>, String> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let _ = stop_at_paren;
            let atom = self.parse_atom()?;
            let (min, max) = self.parse_quantifier(&atom)?;
            items.push(Quantified { atom, min, max });
        }
        Ok(items)
    }

    fn parse_atom(&mut self) -> Result<Atom, String> {
        let ch = self
            .next()
            .ok_or_else(|| "unexpected end of regex".to_string())?;
        match ch {
            '(' => Ok(Atom::Group(self.parse_expr(true)?)),
            '[' => Ok(Atom::Matcher(self.parse_class()?)),
            '.' => Ok(Atom::Matcher(CharMatcher::Any)),
            '^' => Ok(Atom::Anchor(Anchor::Start)),
            '$' => Ok(Atom::Anchor(Anchor::End)),
            '\\' => self.parse_escape(),
            '*' | '+' | '?' => Err(format!("unexpected quantifier '{ch}'")),
            other => Ok(Atom::Matcher(CharMatcher::Literal(other))),
        }
    }

    fn parse_escape(&mut self) -> Result<Atom, String> {
        let ch = self
            .next()
            .ok_or_else(|| "trailing backslash in regex".to_string())?;
        Ok(match ch {
            'd' => Atom::Matcher(CharMatcher::Digit),
            'D' => Atom::Matcher(CharMatcher::NonDigit),
            'w' => Atom::Matcher(CharMatcher::Word),
            'W' => Atom::Matcher(CharMatcher::NonWord),
            's' => Atom::Matcher(CharMatcher::Space),
            'S' => Atom::Matcher(CharMatcher::NonSpace),
            't' => Atom::Matcher(CharMatcher::Literal('\t')),
            'n' => Atom::Matcher(CharMatcher::Literal('\n')),
            'r' => Atom::Matcher(CharMatcher::Literal('\r')),
            'b' => Atom::Anchor(Anchor::WordBoundary),
            other => Atom::Matcher(CharMatcher::Literal(other)),
        })
    }

    fn parse_class(&mut self) -> Result<CharMatcher, String> {
        let negated = self.peek() == Some('^');
        if negated {
            self.pos += 1;
        }
        let mut ranges = Vec::new();
        let mut specials = Vec::new();
        let mut first = true;
        while let Some(ch) = self.next() {
            if ch == ']' && !first {
                return Ok(CharMatcher::Class {
                    negated,
                    ranges,
                    specials,
                });
            }
            first = false;
            let start = if ch == '\\' {
                match self.parse_escape()? {
                    Atom::Matcher(CharMatcher::Literal(lit)) => lit,
                    Atom::Matcher(special) => {
                        specials.push(special);
                        continue;
                    }
                    Atom::Anchor(_) | Atom::Group(_) => {
                        return Err("unsupported escape inside character class".to_string());
                    }
                }
            } else {
                ch
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).copied() != Some(']') {
                self.pos += 1;
                let end_raw = self
                    .next()
                    .ok_or_else(|| "unclosed character class".to_string())?;
                let end = if end_raw == '\\' {
                    match self.parse_escape()? {
                        Atom::Matcher(CharMatcher::Literal(lit)) => lit,
                        _ => return Err("invalid range end in character class".to_string()),
                    }
                } else {
                    end_raw
                };
                if end < start {
                    return Err("reversed range in character class".to_string());
                }
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
        }
        Err("unclosed '[' in regex".to_string())
    }

    fn parse_quantifier(&mut self, atom: &Atom) -> Result<(usize, Option<usize>), String> {
        if matches!(atom, Atom::Anchor(_)) {
            return Ok((1, Some(1)));
        }
        let q = match self.peek() {
            Some('*') => {
                self.pos += 1;
                (0, None)
            }
            Some('+') => {
                self.pos += 1;
                (1, None)
            }
            Some('?') => {
                self.pos += 1;
                (0, Some(1))
            }
            Some('{') => self.parse_brace_quantifier()?,
            _ => return Ok((1, Some(1))),
        };
        if self.peek() == Some('?') {
            self.pos += 1;
        }
        Ok(q)
    }

    fn parse_brace_quantifier(&mut self) -> Result<(usize, Option<usize>), String> {
        let saved = self.pos;
        self.pos += 1;
        let min = self.parse_usize()?;
        if min > MAX_REPEAT {
            return Err("regex repeat count too large".to_string());
        }
        match self.peek() {
            Some('}') => {
                self.pos += 1;
                Ok((min, Some(min)))
            }
            Some(',') => {
                self.pos += 1;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Ok((min, None));
                }
                let max = self.parse_usize()?;
                if max > MAX_REPEAT || max < min || self.next() != Some('}') {
                    self.pos = saved;
                    return Err("invalid '{m,n}' quantifier".to_string());
                }
                Ok((min, Some(max)))
            }
            _ => {
                self.pos = saved;
                Err("unclosed '{' quantifier".to_string())
            }
        }
    }

    fn parse_usize(&mut self) -> Result<usize, String> {
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err("expected repeat count".to_string());
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        s.parse::<usize>()
            .map_err(|_| "repeat count overflow".to_string())
    }
}

fn chars_eq(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else {
        a.eq_ignore_ascii_case(&b)
    }
}

fn char_in_range(ch: char, lo: char, hi: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        ch >= lo && ch <= hi
    } else {
        let c = ch.to_ascii_lowercase();
        let l = lo.to_ascii_lowercase();
        let h = hi.to_ascii_lowercase();
        (ch >= lo && ch <= hi) || (c >= l && c <= h)
    }
}

pub(super) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}
