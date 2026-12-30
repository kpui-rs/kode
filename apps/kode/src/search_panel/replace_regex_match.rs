// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded backtracking capture-group matcher backing `replace_regex`.

use std::collections::HashMap;

/// Extracted numbered and named capture values for a concrete matched slice.
pub(super) struct CaptureResult {
    pub(super) numbered: Vec<Option<String>>,
    pub(super) named: HashMap<String, String>,
}

/// Captures numbered and named groups for a concrete matched text slice (bounded backtracking).
pub(super) fn capture_groups_for_match(
    pattern: &str,
    matched_text: &str,
    case_sensitive: bool,
) -> CaptureResult {
    let mut result = CaptureResult {
        numbered: vec![Some(matched_text.to_owned())],
        named: HashMap::new(),
    };
    let Some(tokens) = parse_regex_seq(pattern) else {
        return result;
    };
    let chars: Vec<char> = matched_text.chars().collect();
    let mut steps = 0_usize;
    let mut group_spans: Vec<Option<(usize, usize)>> = Vec::new();
    let mut named_map: HashMap<String, usize> = HashMap::new();
    assign_group_indices(&tokens, &mut group_spans, &mut named_map);
    if match_seq_exact(&tokens, &chars, 0, case_sensitive, &mut group_spans, &mut steps) {
        result.numbered.resize(group_spans.len() + 1, None);
        for (idx, span) in group_spans.iter().enumerate() {
            if let Some((s, e)) = *span {
                let text: String = chars[s..e].iter().collect();
                result.numbered[idx + 1] = Some(text);
            }
        }
        for (name, idx) in named_map {
            if let Some(Some(val)) = result.numbered.get(idx + 1) {
                result.named.insert(name, val.clone());
            }
        }
    }
    result
}

#[derive(Clone)]
enum RxAtom {
    Lit(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Group {
        index: Option<usize>,
        name: Option<String>,
        alts: Vec<Vec<RxNode>>,
    },
    Anchor,
}

#[derive(Clone)]
struct RxNode {
    atom: RxAtom,
    min: usize,
    max: Option<usize>,
    lazy: bool,
}

fn parse_regex_seq(pattern: &str) -> Option<Vec<Vec<RxNode>>> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut pos = 0_usize;
    let mut next_group = 0_usize;
    parse_alts(&chars, &mut pos, &mut next_group, false)
}

fn parse_alts(
    chars: &[char],
    pos: &mut usize,
    next_group: &mut usize,
    stop_paren: bool,
) -> Option<Vec<Vec<RxNode>>> {
    let mut alts = Vec::new();
    let mut cur = Vec::new();
    while *pos < chars.len() {
        match chars[*pos] {
            ')' if stop_paren => {
                *pos += 1;
                alts.push(cur);
                return Some(alts);
            }
            '|' => {
                *pos += 1;
                alts.push(cur);
                cur = Vec::new();
            }
            _ => {
                let atom = parse_atom(chars, pos, next_group)?;
                let (min, max, lazy) = parse_quantifier(chars, pos);
                cur.push(RxNode {
                    atom,
                    min,
                    max,
                    lazy,
                });
            }
        }
    }
    if stop_paren {
        return None;
    }
    alts.push(cur);
    Some(alts)
}

fn parse_atom(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Option<RxAtom> {
    let ch = *chars.get(*pos)?;
    *pos += 1;
    match ch {
        '.' => Some(RxAtom::Any),
        '^' | '$' => Some(RxAtom::Anchor),
        '\\' => parse_escape(chars, pos),
        '[' => parse_class(chars, pos),
        '(' => parse_group(chars, pos, next_group),
        other => Some(RxAtom::Lit(other)),
    }
}

fn parse_escape(chars: &[char], pos: &mut usize) -> Option<RxAtom> {
    let esc = *chars.get(*pos)?;
    *pos += 1;
    Some(match esc {
        'd' => RxAtom::Class(vec![('0', '9')], false),
        'D' => RxAtom::Class(vec![('0', '9')], true),
        'w' => RxAtom::Class(vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], false),
        'W' => RxAtom::Class(vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], true),
        's' => RxAtom::Class(vec![(' ', ' '), ('\t', '\t'), ('\r', '\r'), ('\n', '\n')], false),
        'S' => RxAtom::Class(vec![(' ', ' '), ('\t', '\t'), ('\r', '\r'), ('\n', '\n')], true),
        'n' => RxAtom::Lit('\n'),
        't' => RxAtom::Lit('\t'),
        'b' | 'B' => RxAtom::Anchor,
        other => RxAtom::Lit(other),
    })
}

fn parse_class(chars: &[char], pos: &mut usize) -> Option<RxAtom> {
    let mut neg = false;
    if chars.get(*pos) == Some(&'^') {
        neg = true;
        *pos += 1;
    }
    let mut ranges = Vec::new();
    while *pos < chars.len() && chars[*pos] != ']' {
        let start = if chars[*pos] == '\\' && *pos + 1 < chars.len() {
            *pos += 1;
            let c = chars[*pos];
            *pos += 1;
            c
        } else {
            let c = chars[*pos];
            *pos += 1;
            c
        };
        if chars.get(*pos) == Some(&'-') && chars.get(*pos + 1).is_some_and(|&c| c != ']') {
            *pos += 1;
            let end = chars[*pos];
            *pos += 1;
            ranges.push((start, end));
        } else {
            ranges.push((start, start));
        }
    }
    (chars.get(*pos) == Some(&']')).then(|| {
        *pos += 1;
        RxAtom::Class(ranges, neg)
    })
}

fn parse_group(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Option<RxAtom> {
    let mut index = None;
    let mut name = None;
    if chars.get(*pos) == Some(&'?') && chars.get(*pos + 1) == Some(&':') {
        *pos += 2;
    } else if chars.get(*pos) == Some(&'?')
        && chars.get(*pos + 1) == Some(&'P')
        && chars.get(*pos + 2) == Some(&'<')
    {
        *pos += 3;
        let mut gname = String::new();
        while *pos < chars.len() && chars[*pos] != '>' {
            gname.push(chars[*pos]);
            *pos += 1;
        }
        if chars.get(*pos) == Some(&'>') {
            *pos += 1;
        }
        index = Some(*next_group);
        *next_group += 1;
        name = Some(gname);
    } else {
        index = Some(*next_group);
        *next_group += 1;
    }
    let alts = parse_alts(chars, pos, next_group, true)?;
    Some(RxAtom::Group { index, name, alts })
}

fn parse_quantifier(chars: &[char], pos: &mut usize) -> (usize, Option<usize>, bool) {
    let (min, max) = match chars.get(*pos) {
        Some('*') => {
            *pos += 1;
            (0, None)
        }
        Some('+') => {
            *pos += 1;
            (1, None)
        }
        Some('?') => {
            *pos += 1;
            (0, Some(1))
        }
        _ => return (1, Some(1), false),
    };
    let lazy = if chars.get(*pos) == Some(&'?') {
        *pos += 1;
        true
    } else {
        false
    };
    (min, max, lazy)
}

fn assign_group_indices(
    alts: &[Vec<RxNode>],
    spans: &mut Vec<Option<(usize, usize)>>,
    named: &mut HashMap<String, usize>,
) {
    for alt in alts {
        for node in alt {
            if let RxAtom::Group { index, name, alts } = &node.atom {
                if let Some(idx) = *index {
                    if idx >= spans.len() {
                        spans.resize(idx + 1, None);
                    }
                    if let Some(gname) = name {
                        named.insert(gname.clone(), idx);
                    }
                }
                assign_group_indices(alts, spans, named);
            }
        }
    }
}

fn match_seq_exact(
    alts: &[Vec<RxNode>],
    chars: &[char],
    pos: usize,
    case_sensitive: bool,
    spans: &mut [Option<(usize, usize)>],
    steps: &mut usize,
) -> bool {
    let env = MatchEnv {
        chars,
        must_end: true,
        case_sensitive,
    };
    alts.iter()
        .any(|seq| match_nodes(seq, 0, env, pos, spans, steps))
}

type GroupSpan = Option<(usize, usize)>;
type RepEnd = (usize, Vec<GroupSpan>);

#[derive(Clone, Copy)]
struct MatchEnv<'a> {
    chars: &'a [char],
    must_end: bool,
    case_sensitive: bool,
}

#[allow(clippy::too_many_arguments, reason = "Backtracking matcher avoids heap context structs per step")]
fn match_nodes(
    seq: &[RxNode],
    node_idx: usize,
    env: MatchEnv<'_>,
    pos: usize,
    spans: &mut [GroupSpan],
    steps: &mut usize,
) -> bool {
    *steps += 1;
    if *steps > 8_000 {
        return false;
    }
    if node_idx >= seq.len() {
        return !env.must_end || pos == env.chars.len();
    }
    let node = &seq[node_idx];
    let max_reps = node.max.unwrap_or(env.chars.len().saturating_sub(pos));
    let mut ends = Vec::new();
    collect_rep_ends(
        &node.atom,
        env.chars,
        pos,
        node.min,
        max_reps,
        env.case_sensitive,
        spans,
        steps,
        &mut ends,
    );
    if !node.lazy {
        ends.reverse();
    }
    for (end_pos, saved_spans) in ends {
        spans.copy_from_slice(&saved_spans);
        if match_nodes(seq, node_idx + 1, env, end_pos, spans, steps) {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments, reason = "Recursive repetition collector threads spans without heap wrapping")]
fn collect_rep_ends(
    atom: &RxAtom,
    chars: &[char],
    pos: usize,
    min: usize,
    max: usize,
    case_sensitive: bool,
    spans: &mut [GroupSpan],
    steps: &mut usize,
    out: &mut Vec<RepEnd>,
) {
    if min == 0 {
        out.push((pos, spans.to_vec()));
    }
    if max == 0 || *steps > 8_000 {
        return;
    }
    let mut next_positions = Vec::new();
    match_atom(atom, chars, pos, case_sensitive, spans, steps, &mut next_positions);
    for (np, sp) in next_positions {
        if np == pos && min == 0 {
            continue;
        }
        let mut child_spans = sp;
        collect_rep_ends(
            atom,
            chars,
            np,
            min.saturating_sub(1),
            max.saturating_sub(1),
            case_sensitive,
            &mut child_spans,
            steps,
            out,
        );
    }
}

fn match_atom(
    atom: &RxAtom,
    chars: &[char],
    pos: usize,
    case_sensitive: bool,
    spans: &[GroupSpan],
    steps: &mut usize,
    out: &mut Vec<RepEnd>,
) {
    match atom {
        RxAtom::Anchor => out.push((pos, spans.to_vec())),
        RxAtom::Any => {
            if pos < chars.len() && chars[pos] != '\n' {
                out.push((pos + 1, spans.to_vec()));
            }
        }
        RxAtom::Lit(expected) => {
            if let Some(&actual) = chars.get(pos)
                && chars_equal(actual, *expected, case_sensitive)
            {
                out.push((pos + 1, spans.to_vec()));
            }
        }
        RxAtom::Class(ranges, neg) => {
            if let Some(&actual) = chars.get(pos) {
                let hit = ranges.iter().any(|&(lo, hi)| {
                    if case_sensitive {
                        actual >= lo && actual <= hi
                    } else {
                        let a = actual.to_ascii_lowercase();
                        a >= lo.to_ascii_lowercase() && a <= hi.to_ascii_lowercase()
                    }
                });
                if hit != *neg {
                    out.push((pos + 1, spans.to_vec()));
                }
            }
        }
        RxAtom::Group { index, alts, .. } => {
            for alt in alts {
                let mut child = spans.to_vec();
                let mut group_ends = Vec::new();
                collect_seq_ends(alt, 0, chars, pos, case_sensitive, &mut child, steps, &mut group_ends);
                for (end, mut final_spans) in group_ends {
                    if let Some(idx) = *index {
                        final_spans[idx] = Some((pos, end));
                    }
                    out.push((end, final_spans));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments, reason = "Backtracking collector yields all valid group end positions")]
fn collect_seq_ends(
    seq: &[RxNode],
    node_idx: usize,
    chars: &[char],
    pos: usize,
    case_sensitive: bool,
    spans: &mut [Option<(usize, usize)>],
    steps: &mut usize,
    out: &mut Vec<RepEnd>,
) {
    *steps += 1;
    if *steps > 8_000 {
        return;
    }
    if node_idx >= seq.len() {
        out.push((pos, spans.to_vec()));
        return;
    }
    let node = &seq[node_idx];
    let max_reps = node.max.unwrap_or(chars.len().saturating_sub(pos));
    let mut ends = Vec::new();
    collect_rep_ends(
        &node.atom,
        chars,
        pos,
        node.min,
        max_reps,
        case_sensitive,
        spans,
        steps,
        &mut ends,
    );
    // Keep ascending order because collect_rep_ends callers reverse for greedy priority.
    if node.lazy {
        ends.reverse();
    }
    for (end_pos, saved) in ends {
        spans.copy_from_slice(&saved);
        collect_seq_ends(seq, node_idx + 1, chars, end_pos, case_sensitive, spans, steps, out);
    }
}

fn chars_equal(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}
