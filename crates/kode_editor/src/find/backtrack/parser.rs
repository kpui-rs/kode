// @author kongweiguang
#![deny(unsafe_code)]

//! Parser for the pure-Rust bounded backtracking regex engine.

use super::super::matcher::FindError;
use super::{Atom, Node};

pub(super) struct ParsedPattern {
    pub(super) branches: Vec<Vec<Node>>,
    pub(super) group_count: usize,
    pub(super) named_groups: Vec<(String, usize)>,
}

pub(super) fn parse_pattern(pattern: &str) -> Result<ParsedPattern, FindError> {
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
        group_count: 1,
        named_groups: Vec::new(),
    };
    let branches = parser.parse_branches()?;
    if parser.pos < parser.chars.len() {
        return Err(FindError::InvalidRegex(format!(
            "unexpected '{}' at position {}",
            parser.chars[parser.pos], parser.pos
        )));
    }
    Ok(ParsedPattern {
        branches,
        group_count: parser.group_count,
        named_groups: parser.named_groups,
    })
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    group_count: usize,
    named_groups: Vec<(String, usize)>,
}

impl Parser {
    fn parse_branches(&mut self) -> Result<Vec<Vec<Node>>, FindError> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        Ok(branches)
    }

    fn parse_seq(&mut self) -> Result<Vec<Node>, FindError> {
        let mut nodes = Vec::new();
        while let Some(ch) = self.peek() {
            if matches!(ch, ')' | '|') {
                break;
            }
            let atom = self.parse_atom()?;
            let (min, max, lazy) = self.parse_quantifier()?;
            nodes.push(Node {
                atom,
                min,
                max,
                lazy,
            });
        }
        Ok(nodes)
    }

    fn parse_atom(&mut self) -> Result<Atom, FindError> {
        let ch = self
            .next()
            .ok_or_else(|| FindError::InvalidRegex("unexpected end".into()))?;
        match ch {
            '.' => Ok(Atom::Any { dot_all: false }),
            '^' | '$' => Ok(Atom::Anchor(ch)),
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            '(' => self.parse_group(),
            c if matches!(c, '*' | '+' | '?') => {
                Err(FindError::InvalidRegex(format!("unexpected quantifier '{c}'")))
            }
            c => Ok(Atom::Literal(c)),
        }
    }

    fn parse_group(&mut self) -> Result<Atom, FindError> {
        let atom = if self.peek() == Some('?') {
            self.pos += 1;
            match self.next() {
                Some(':') => Atom::Group {
                    index: None,
                    branches: self.parse_branches()?,
                },
                Some('=') => Atom::Lookaround {
                    positive: true,
                    behind: false,
                    branches: self.parse_branches()?,
                },
                Some('!') => Atom::Lookaround {
                    positive: false,
                    behind: false,
                    branches: self.parse_branches()?,
                },
                Some('<') => match self.next() {
                    Some('=') => Atom::Lookaround {
                        positive: true,
                        behind: true,
                        branches: self.parse_branches()?,
                    },
                    Some('!') => Atom::Lookaround {
                        positive: false,
                        behind: true,
                        branches: self.parse_branches()?,
                    },
                    Some(first) => {
                        let name = self.read_group_name(Some(first))?;
                        let idx = self.group_count;
                        self.group_count += 1;
                        self.named_groups.push((name, idx));
                        Atom::Group {
                            index: Some(idx),
                            branches: self.parse_branches()?,
                        }
                    }
                    None => {
                        return Err(FindError::InvalidRegex(
                            "unclosed lookbehind/named group".into(),
                        ));
                    }
                },
                Some('P') if self.peek() == Some('<') => {
                    self.pos += 1;
                    let name = self.read_group_name(None)?;
                    let idx = self.group_count;
                    self.group_count += 1;
                    self.named_groups.push((name, idx));
                    Atom::Group {
                        index: Some(idx),
                        branches: self.parse_branches()?,
                    }
                }
                _ => return Err(FindError::InvalidRegex("unsupported group flag".into())),
            }
        } else {
            let idx = self.group_count;
            self.group_count += 1;
            Atom::Group {
                index: Some(idx),
                branches: self.parse_branches()?,
            }
        };
        if self.next() != Some(')') {
            return Err(FindError::InvalidRegex("unclosed group".into()));
        }
        Ok(atom)
    }

    fn read_group_name(&mut self, first: Option<char>) -> Result<String, FindError> {
        let mut name = String::new();
        if let Some(c) = first {
            name.push(c);
        }
        while let Some(c) = self.next() {
            if c == '>' {
                return Ok(name);
            }
            name.push(c);
        }
        Err(FindError::InvalidRegex("unclosed group name".into()))
    }

    fn parse_escape(&mut self) -> Result<Atom, FindError> {
        let c = self
            .next()
            .ok_or_else(|| FindError::InvalidRegex("dangling escape".into()))?;
        match c {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => Ok(Atom::Shorthand(c)),
            'b' | 'B' => Ok(Atom::Anchor(c)),
            'n' => Ok(Atom::Literal('\n')),
            'r' => Ok(Atom::Literal('\r')),
            't' => Ok(Atom::Literal('\t')),
            '1'..='9' => Ok(Atom::Backref((c as u8 - b'0') as usize)),
            'k' if self.peek() == Some('<') => {
                self.pos += 1;
                let name = self.read_group_name(None)?;
                let idx = self
                    .named_groups
                    .iter()
                    .find(|(n, _)| n == &name)
                    .map(|(_, i)| *i)
                    .ok_or_else(|| FindError::InvalidRegex(format!("unknown group '{name}'")))?;
                Ok(Atom::Backref(idx))
            }
            other => Ok(Atom::Literal(other)),
        }
    }

    fn parse_class(&mut self) -> Result<Atom, FindError> {
        let negated = self.peek() == Some('^');
        if negated {
            self.pos += 1;
        }
        let mut ranges = Vec::new();
        let mut chars = Vec::new();
        while let Some(c) = self.next() {
            if c == ']' {
                return Ok(Atom::Class {
                    ranges,
                    chars,
                    negated,
                });
            }
            let first = if c == '\\' {
                match self.next() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some(x) => x,
                    None => return Err(FindError::InvalidRegex("dangling class escape".into())),
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&x| x != ']')
            {
                self.pos += 1;
                let last = self
                    .next()
                    .ok_or_else(|| FindError::InvalidRegex("unclosed range".into()))?;
                ranges.push((first, last));
            } else {
                chars.push(first);
            }
        }
        Err(FindError::InvalidRegex("unclosed character class".into()))
    }

    fn parse_quantifier(&mut self) -> Result<(usize, Option<usize>, bool), FindError> {
        let (min, max) = match self.peek() {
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
            Some('{') => self.parse_brace_quant()?,
            _ => return Ok((1, Some(1), false)),
        };
        let lazy = if self.peek() == Some('?') {
            self.pos += 1;
            true
        } else {
            false
        };
        Ok((min, max, lazy))
    }

    fn parse_brace_quant(&mut self) -> Result<(usize, Option<usize>), FindError> {
        self.pos += 1;
        let min = self.read_number()?;
        match self.next() {
            Some('}') => Ok((min, Some(min))),
            Some(',') => {
                if self.peek() == Some('}') {
                    self.pos += 1;
                    Ok((min, None))
                } else {
                    let max = self.read_number()?;
                    if self.next() != Some('}') {
                        return Err(FindError::InvalidRegex("unclosed brace quantifier".into()));
                    }
                    Ok((min, Some(max)))
                }
            }
            _ => Err(FindError::InvalidRegex("invalid brace quantifier".into())),
        }
    }

    fn read_number(&mut self) -> Result<usize, FindError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        s.parse()
            .map_err(|_| FindError::InvalidRegex("invalid quantifier number".into()))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        Some(c)
    }
}
