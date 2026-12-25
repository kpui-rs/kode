// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-Rust bounded backtracking regex engine supporting lookaround (`(?=`, `(?!`, `(?<=`,
//! `(?<!`) and backreferences (`\1..\9`, `\k<name>`) with strict step and timeout guards.

mod parser;

use std::time::{Duration, Instant};

use self::parser::parse_pattern;
use super::matcher::{
    BACKTRACK_LIMIT, BACKTRACK_TIMEOUT_MS, FindError, MatchSpan, is_whole_word, is_word_char,
};

/// Numbered and named capture strings extracted for one matched span.
pub(super) type CaptureStrings = (Vec<String>, Vec<(String, String)>);

/// Dynamic continuation callback avoiding recursive closure monomorphization.
type MatchCont<'a> = dyn FnMut(&mut ExecCtx<'_>, usize, &mut [Option<(usize, usize)>]) -> Result<Option<usize>, FindError>
    + 'a;

#[derive(Clone, Debug)]
pub(super) enum Atom {
    Literal(char),
    Any { dot_all: bool },
    Class { ranges: Vec<(char, char)>, chars: Vec<char>, negated: bool },
    Shorthand(char),
    Anchor(char),
    Backref(usize),
    Group { index: Option<usize>, branches: Vec<Vec<Node>> },
    Lookaround { positive: bool, behind: bool, branches: Vec<Vec<Node>> },
}

#[derive(Clone, Debug)]
pub(super) struct Node {
    pub(super) atom: Atom,
    pub(super) min: usize,
    pub(super) max: Option<usize>,
    pub(super) lazy: bool,
}

/// Compiled bounded-backtracking regex supporting lookaround and backreferences.
#[derive(Clone, Debug)]
pub struct BacktrackRegex {
    branches: Vec<Vec<Node>>,
    group_count: usize,
    named_groups: Vec<(String, usize)>,
    case_sensitive: bool,
}

struct ExecCtx<'a> {
    haystack: &'a str,
    chars: &'a [(usize, char)],
    case_sensitive: bool,
    steps: u64,
    deadline: Instant,
}

impl ExecCtx<'_> {
    #[inline]
    fn tick(&mut self) -> Result<(), FindError> {
        self.steps += 1;
        if self.steps > BACKTRACK_LIMIT {
            return Err(FindError::BacktrackLimitExceeded);
        }
        if (self.steps & 1023) == 0 && Instant::now() >= self.deadline {
            return Err(FindError::RegexTimeout);
        }
        Ok(())
    }

    #[inline]
    fn chars_eq(&self, a: char, b: char) -> bool {
        if self.case_sensitive {
            a == b
        } else {
            a.eq_ignore_ascii_case(&b) || a.to_lowercase().eq(b.to_lowercase())
        }
    }
}

impl BacktrackRegex {
    /// Parses and compiles a regex pattern with lookaround/backref support.
    pub fn compile(pattern: &str, case_sensitive: bool) -> Result<Self, FindError> {
        let parsed = parse_pattern(pattern)?;
        Ok(Self {
            branches: parsed.branches,
            group_count: parsed.group_count,
            named_groups: parsed.named_groups,
            case_sensitive,
        })
    }

    /// Runs a bounded search over `haystack`, enforcing `BACKTRACK_LIMIT` and `BACKTRACK_TIMEOUT_MS`.
    pub fn find_all(
        &self,
        haystack: &str,
        whole_word: bool,
        shift: u64,
        limit: usize,
    ) -> Result<(Vec<MatchSpan>, usize), FindError> {
        let char_vec: Vec<(usize, char)> = haystack.char_indices().collect();
        let mut ctx = ExecCtx {
            haystack,
            chars: &char_vec,
            case_sensitive: self.case_sensitive,
            steps: 0,
            deadline: Instant::now() + Duration::from_millis(BACKTRACK_TIMEOUT_MS),
        };
        let mut matches = Vec::new();
        let mut total = 0_usize;
        let mut idx = 0_usize;
        while idx <= char_vec.len() {
            ctx.tick()?;
            let mut caps = vec![None; self.group_count];
            let start_byte = char_vec.get(idx).map_or(haystack.len(), |(b, _)| *b);
            if let Some(end_idx) = self.match_branches(&mut ctx, &self.branches, idx, &mut caps)? {
                let end_byte = char_vec.get(end_idx).map_or(haystack.len(), |(b, _)| *b);
                if !whole_word || is_whole_word(haystack, start_byte, end_byte) {
                    total += 1;
                    if matches.len() < limit {
                        matches.push(MatchSpan::new(shift + start_byte as u64, shift + end_byte as u64));
                    }
                }
                idx = if end_idx == idx { idx + 1 } else { end_idx };
            } else {
                idx += 1;
            }
        }
        Ok((matches, total))
    }

    /// Captures numbered and named groups for the specific span `[start_byte, end_byte)`.
    pub fn capture_for_span(
        &self,
        haystack: &str,
        start_byte: usize,
        end_byte: usize,
    ) -> Result<CaptureStrings, FindError> {
        let char_vec: Vec<(usize, char)> = haystack.char_indices().collect();
        let start_idx = char_vec
            .iter()
            .position(|(b, _)| *b == start_byte)
            .unwrap_or(char_vec.len());
        let mut ctx = ExecCtx {
            haystack,
            chars: &char_vec,
            case_sensitive: self.case_sensitive,
            steps: 0,
            deadline: Instant::now() + Duration::from_millis(BACKTRACK_TIMEOUT_MS),
        };
        let mut caps = vec![None; self.group_count];
        let _ = self.match_branches(&mut ctx, &self.branches, start_idx, &mut caps)?;
        let mut numbered = vec![haystack[start_byte..end_byte].to_string()];
        for cap in caps.iter().skip(1) {
            let s = cap
                .map(|(a, b)| {
                    let ba = char_vec.get(a).map_or(haystack.len(), |(x, _)| *x);
                    let bb = char_vec.get(b).map_or(haystack.len(), |(x, _)| *x);
                    haystack[ba..bb].to_string()
                })
                .unwrap_or_default();
            numbered.push(s);
        }
        let named = self
            .named_groups
            .iter()
            .map(|(n, idx)| (n.clone(), numbered.get(*idx).cloned().unwrap_or_default()))
            .collect();
        Ok((numbered, named))
    }

    fn match_branches(
        &self,
        ctx: &mut ExecCtx<'_>,
        branches: &[Vec<Node>],
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
    ) -> Result<Option<usize>, FindError> {
        let mut accept =
            |_: &mut ExecCtx<'_>, end_pos: usize, _: &mut [Option<(usize, usize)>]| Ok(Some(end_pos));
        self.match_branches_cont(ctx, branches, pos, caps, &mut accept)
    }

    fn match_branches_cont(
        &self,
        ctx: &mut ExecCtx<'_>,
        branches: &[Vec<Node>],
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
        cont: &mut MatchCont<'_>,
    ) -> Result<Option<usize>, FindError> {
        for branch in branches {
            ctx.tick()?;
            let mut snapshot = caps.to_vec();
            if let Some(end) = self.match_seq_cont(ctx, branch, 0, pos, &mut snapshot, cont)? {
                caps.copy_from_slice(&snapshot);
                return Ok(Some(end));
            }
        }
        Ok(None)
    }

    fn match_seq_cont(
        &self,
        ctx: &mut ExecCtx<'_>,
        seq: &[Node],
        node_idx: usize,
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
        cont: &mut MatchCont<'_>,
    ) -> Result<Option<usize>, FindError> {
        ctx.tick()?;
        if node_idx >= seq.len() {
            return cont(ctx, pos, caps);
        }
        let node = &seq[node_idx];
        self.match_quant_cont(ctx, node, 0, seq, node_idx, pos, caps, cont)
    }

    #[allow(clippy::too_many_arguments, reason = "Continuation-passing regex VM state")]
    fn match_quant_cont(
        &self,
        ctx: &mut ExecCtx<'_>,
        node: &Node,
        count: usize,
        seq: &[Node],
        node_idx: usize,
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
        cont: &mut MatchCont<'_>,
    ) -> Result<Option<usize>, FindError> {
        ctx.tick()?;
        let can_more = node.max.is_none_or(|m| count < m);
        if node.lazy && count >= node.min {
            let mut snap = caps.to_vec();
            if let Some(end) = self.match_seq_cont(ctx, seq, node_idx + 1, pos, &mut snap, cont)? {
                caps.copy_from_slice(&snap);
                return Ok(Some(end));
            }
        }
        if can_more {
            let mut snap = caps.to_vec();
            let mut after_atom = |inner_ctx: &mut ExecCtx<'_>,
                                  next_pos: usize,
                                  inner_caps: &mut [Option<(usize, usize)>]|
             -> Result<Option<usize>, FindError> {
                if next_pos == pos && count >= node.min && node.max.is_none() {
                    return self.match_seq_cont(inner_ctx, seq, node_idx + 1, pos, inner_caps, cont);
                }
                self.match_quant_cont(
                    inner_ctx,
                    node,
                    count + 1,
                    seq,
                    node_idx,
                    next_pos,
                    inner_caps,
                    cont,
                )
            };
            if let Some(end) =
                self.match_atom_cont(ctx, &node.atom, pos, &mut snap, &mut after_atom)?
            {
                caps.copy_from_slice(&snap);
                return Ok(Some(end));
            }
        }
        if !node.lazy && count >= node.min {
            return self.match_seq_cont(ctx, seq, node_idx + 1, pos, caps, cont);
        }
        Ok(None)
    }

    fn match_atom_cont(
        &self,
        ctx: &mut ExecCtx<'_>,
        atom: &Atom,
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
        cont: &mut MatchCont<'_>,
    ) -> Result<Option<usize>, FindError> {
        if let Atom::Group { index, branches } = atom {
            let mut group_cont = |inner_ctx: &mut ExecCtx<'_>,
                                  end: usize,
                                  inner_caps: &mut [Option<(usize, usize)>]|
             -> Result<Option<usize>, FindError> {
                let prev = index.and_then(|i| inner_caps.get(i).copied().flatten());
                if let Some(i) = index
                    && *i < inner_caps.len()
                {
                    inner_caps[*i] = Some((pos, end));
                }
                let res = cont(inner_ctx, end, inner_caps);
                if matches!(res, Ok(None))
                    && let Some(i) = index
                    && *i < inner_caps.len()
                {
                    inner_caps[*i] = prev;
                }
                res
            };
            return self.match_branches_cont(ctx, branches, pos, caps, &mut group_cont);
        }
        let Some(next_pos) = self.match_atom(ctx, atom, pos, caps)? else {
            return Ok(None);
        };
        cont(ctx, next_pos, caps)
    }

    fn match_atom(
        &self,
        ctx: &mut ExecCtx<'_>,
        atom: &Atom,
        pos: usize,
        caps: &mut [Option<(usize, usize)>],
    ) -> Result<Option<usize>, FindError> {
        match atom {
            Atom::Literal(expected) => match ctx.chars.get(pos) {
                Some(&(_, ch)) if ctx.chars_eq(ch, *expected) => Ok(Some(pos + 1)),
                _ => Ok(None),
            },
            Atom::Any { dot_all } => match ctx.chars.get(pos) {
                Some(&(_, ch)) if *dot_all || ch != '\n' => Ok(Some(pos + 1)),
                _ => Ok(None),
            },
            Atom::Shorthand(kind) => match ctx.chars.get(pos) {
                Some(&(_, ch)) if matches_shorthand(*kind, ch) => Ok(Some(pos + 1)),
                _ => Ok(None),
            },
            Atom::Class { ranges, chars, negated } => match ctx.chars.get(pos) {
                Some(&(_, ch)) => {
                    let hit = chars.iter().any(|&c| ctx.chars_eq(ch, c))
                        || ranges.iter().any(|&(a, b)| {
                            ch >= a && ch <= b
                                || (!ctx.case_sensitive
                                    && (ch.to_ascii_lowercase() >= a.to_ascii_lowercase()
                                        && ch.to_ascii_lowercase() <= b.to_ascii_lowercase()))
                        });
                    Ok((hit != *negated).then_some(pos + 1))
                }
                None => Ok(None),
            },
            Atom::Anchor(kind) => Ok(matches_anchor(ctx, *kind, pos).then_some(pos)),
            Atom::Backref(group) => {
                let Some(Some((gs, ge))) = caps.get(*group).copied() else {
                    return Ok(None);
                };
                let glen = ge.saturating_sub(gs);
                if pos + glen > ctx.chars.len() {
                    return Ok(None);
                }
                let ok = (0..glen).all(|i| ctx.chars_eq(ctx.chars[gs + i].1, ctx.chars[pos + i].1));
                Ok(ok.then_some(pos + glen))
            }
            Atom::Group { index, branches } => {
                let mut snap = caps.to_vec();
                let Some(end) = self.match_branches(ctx, branches, pos, &mut snap)? else {
                    return Ok(None);
                };
                caps.copy_from_slice(&snap);
                if let Some(i) = index
                    && *i < caps.len()
                {
                    caps[*i] = Some((pos, end));
                }
                Ok(Some(end))
            }
            Atom::Lookaround { positive, behind, branches } => {
                let matched = if *behind {
                    let mut found = false;
                    for start in (0..=pos).rev() {
                        ctx.tick()?;
                        let mut snap = caps.to_vec();
                        if let Some(end) = self.match_branches(ctx, branches, start, &mut snap)?
                            && end == pos
                        {
                            found = true;
                            break;
                        }
                    }
                    found
                } else {
                    let mut snap = caps.to_vec();
                    self.match_branches(ctx, branches, pos, &mut snap)?.is_some()
                };
                Ok((matched == *positive).then_some(pos))
            }
        }
    }
}

fn matches_shorthand(kind: char, ch: char) -> bool {
    match kind {
        'd' => ch.is_ascii_digit(),
        'D' => !ch.is_ascii_digit(),
        'w' => is_word_char(ch),
        'W' => !is_word_char(ch),
        's' => ch.is_whitespace(),
        'S' => !ch.is_whitespace(),
        _ => false,
    }
}

fn matches_anchor(ctx: &ExecCtx<'_>, kind: char, pos: usize) -> bool {
    let before = pos.checked_sub(1).and_then(|i| ctx.chars.get(i)).map(|&(_, c)| c);
    let after = ctx.chars.get(pos).map(|&(_, c)| c);
    match kind {
        '^' => pos == 0 || before == Some('\n'),
        '$' => after.is_none() || after == Some('\n'),
        'b' => before.is_some_and(is_word_char) != after.is_some_and(is_word_char),
        'B' => before.is_some_and(is_word_char) == after.is_some_and(is_word_char),
        _ => {
            let _ = ctx.haystack;
            false
        }
    }
}
