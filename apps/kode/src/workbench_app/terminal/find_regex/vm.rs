// @author kongweiguang
#![deny(unsafe_code)]

//! Thompson NFA compiler and linear-time simulator for `find_regex.rs`.

use super::{Anchor, Atom, CharMatcher, Expr, Parser, Quantified, is_word_char};

const MAX_PATTERN_BYTES: usize = 512;
const MAX_STATES: usize = 512;

#[derive(Clone, Debug)]
enum State {
    Match,
    Consume { matcher: CharMatcher, next: usize },
    Split { a: usize, b: usize },
    Anchor { kind: Anchor, next: usize },
}

struct Compiler {
    states: Vec<State>,
}

impl Compiler {
    fn push(&mut self, state: State) -> Result<usize, String> {
        if self.states.len() >= MAX_STATES {
            return Err("regex too complex".to_string());
        }
        let idx = self.states.len();
        self.states.push(state);
        Ok(idx)
    }

    fn compile_expr(&mut self, expr: &Expr, next: usize) -> Result<usize, String> {
        let mut iter = expr.branches.iter().rev();
        let Some(last) = iter.next() else {
            return Ok(next);
        };
        let mut acc = self.compile_seq(last, next)?;
        for branch in iter {
            let start = self.compile_seq(branch, next)?;
            acc = self.push(State::Split { a: start, b: acc })?;
        }
        Ok(acc)
    }

    fn compile_seq(&mut self, items: &[Quantified], next: usize) -> Result<usize, String> {
        let mut acc = next;
        for item in items.iter().rev() {
            acc = self.compile_quantified(item, acc)?;
        }
        Ok(acc)
    }

    fn compile_quantified(&mut self, item: &Quantified, next: usize) -> Result<usize, String> {
        match (item.min, item.max) {
            (1, Some(1)) => self.compile_atom(&item.atom, next),
            (0, Some(1)) => {
                let body = self.compile_atom(&item.atom, next)?;
                self.push(State::Split { a: body, b: next })
            }
            (0, None) => {
                let split = self.push(State::Split { a: next, b: next })?;
                let body = self.compile_atom(&item.atom, split)?;
                self.states[split] = State::Split { a: body, b: next };
                Ok(split)
            }
            (1, None) => {
                let split = self.push(State::Split { a: next, b: next })?;
                let body = self.compile_atom(&item.atom, split)?;
                self.states[split] = State::Split { a: body, b: next };
                Ok(body)
            }
            (min, Some(max)) => {
                let mut acc = next;
                for _ in min..max {
                    let body = self.compile_atom(&item.atom, acc)?;
                    acc = self.push(State::Split { a: body, b: acc })?;
                }
                for _ in 0..min {
                    acc = self.compile_atom(&item.atom, acc)?;
                }
                Ok(acc)
            }
            (min, None) => {
                let mut acc = self.compile_quantified(
                    &Quantified {
                        atom: item.atom.clone(),
                        min: 0,
                        max: None,
                    },
                    next,
                )?;
                for _ in 0..min {
                    acc = self.compile_atom(&item.atom, acc)?;
                }
                Ok(acc)
            }
        }
    }

    fn compile_atom(&mut self, atom: &Atom, next: usize) -> Result<usize, String> {
        match atom {
            Atom::Matcher(matcher) => self.push(State::Consume {
                matcher: matcher.clone(),
                next,
            }),
            Atom::Anchor(kind) => self.push(State::Anchor { kind: *kind, next }),
            Atom::Group(expr) => self.compile_expr(expr, next),
        }
    }
}

/// Finds non-overlapping regex match byte spans `(start, end)` inside one line.
pub(crate) fn find_regex_matches(
    pattern: &str,
    case_sensitive: bool,
    line: &str,
) -> Result<Vec<(usize, usize)>, String> {
    if pattern.is_empty() {
        return Ok(Vec::new());
    }
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err("regex pattern too long".to_string());
    }
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
    };
    let expr = parser.parse_expr(false)?;
    let mut compiler = Compiler { states: Vec::new() };
    let match_state = compiler.push(State::Match)?;
    let start_state = compiler.compile_expr(&expr, match_state)?;
    let states = compiler.states;

    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut out = Vec::new();
    let mut start_idx = 0_usize;
    while start_idx <= chars.len() {
        if let Some(end_idx) = match_from(&states, start_state, &chars, start_idx, case_sensitive) {
            let start_byte = chars.get(start_idx).map_or(line.len(), |(b, _)| *b);
            let end_byte = chars.get(end_idx).map_or(line.len(), |(b, _)| *b);
            if end_byte > start_byte {
                out.push((start_byte, end_byte));
                start_idx = end_idx;
                continue;
            }
        }
        if start_idx == chars.len() {
            break;
        }
        start_idx += 1;
    }
    Ok(out)
}

fn match_from(
    states: &[State],
    start_state: usize,
    chars: &[(usize, char)],
    start_idx: usize,
    case_sensitive: bool,
) -> Option<usize> {
    let mut current = Vec::new();
    let mut visited = vec![false; states.len()];
    add_epsilon(states, start_state, chars, start_idx, &mut current, &mut visited);
    let mut best = current
        .iter()
        .any(|&s| matches!(states[s], State::Match))
        .then_some(start_idx);
    let mut idx = start_idx;
    while idx < chars.len() && !current.is_empty() {
        let ch = chars[idx].1;
        let mut next_states = Vec::new();
        visited.fill(false);
        for &state_id in &current {
            if let State::Consume { matcher, next } = &states[state_id]
                && matcher.matches(ch, case_sensitive)
            {
                add_epsilon(states, *next, chars, idx + 1, &mut next_states, &mut visited);
            }
        }
        idx += 1;
        if next_states
            .iter()
            .any(|&s| matches!(states[s], State::Match))
        {
            best = Some(idx);
        }
        current = next_states;
    }
    best
}

fn add_epsilon(
    states: &[State],
    state_id: usize,
    chars: &[(usize, char)],
    pos: usize,
    out: &mut Vec<usize>,
    visited: &mut [bool],
) {
    if state_id >= states.len() || visited[state_id] {
        return;
    }
    visited[state_id] = true;
    match &states[state_id] {
        State::Split { a, b } => {
            add_epsilon(states, *a, chars, pos, out, visited);
            add_epsilon(states, *b, chars, pos, out, visited);
        }
        State::Anchor { kind, next } if anchor_matches(*kind, chars, pos) => {
            add_epsilon(states, *next, chars, pos, out, visited);
        }
        State::Anchor { .. } => {}
        State::Match | State::Consume { .. } => out.push(state_id),
    }
}

fn anchor_matches(kind: Anchor, chars: &[(usize, char)], pos: usize) -> bool {
    match kind {
        Anchor::Start => pos == 0,
        Anchor::End => pos == chars.len(),
        Anchor::WordBoundary => {
            let left = pos > 0 && is_word_char(chars[pos - 1].1);
            let right = pos < chars.len() && is_word_char(chars[pos].1);
            left != right
        }
    }
}
