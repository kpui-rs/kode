// @author kongweiguang
#![deny(unsafe_code)]

//! Lightweight, bounded pure-Rust regex matcher for Tree-sitter `#match?` / `#not-match?`
//! predicates (zero external `regex` crate dependency).

/// Tests whether `pattern` matches `text` using the regex subset common in `.scm` queries.
///
/// Supports `^`, `$`, `.`, `\d`, `\w`, `\s`, `[...]` / `[^...]`, alternation `|`, grouping
/// `(...)` / `(?:...)`, and greedy quantifiers `*`, `+`, `?` with bounded recursion depth.
#[must_use]
pub fn regex_is_match(pattern: &str, text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    split_top_level_alt(pattern).iter().any(|branch| {
        let (anchored_start, body) = match branch.strip_prefix('^') {
            Some(rest) => (true, rest),
            None => (false, *branch),
        };
        let (anchored_end, body) = match body.strip_suffix('$') {
            Some(rest) if !rest.ends_with('\\') => (true, rest),
            _ => (false, body),
        };
        let atoms = parse_atoms(body);
        if anchored_start {
            match_atoms(&atoms, &chars, 0, anchored_end, 0)
        } else {
            (0..=chars.len()).any(|start| match_atoms(&atoms, &chars, start, anchored_end, 0))
        }
    })
}

enum Atom {
    Any,
    Lit(char),
    Class { items: Vec<ClassItem>, negated: bool },
    Group(Vec<String>),
}

enum ClassItem {
    Lit(char),
    Range(char, char),
    Digit,
    Word,
    Space,
}

#[derive(Clone, Copy)]
enum Quant {
    One,
    Opt,
    Star,
    Plus,
}

struct QuantAtom {
    atom: Atom,
    quant: Quant,
}

fn split_top_level_alt(pat: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut in_class, mut escaped, mut start) = (0usize, false, false, 0usize);
    for (i, ch) in pat.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '(' if !in_class => depth += 1,
            ')' if !in_class && depth > 0 => depth -= 1,
            '|' if !in_class && depth == 0 => {
                parts.push(&pat[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&pat[start..]);
    parts
}

fn parse_atoms(pat: &str) -> Vec<QuantAtom> {
    let mut out = Vec::new();
    let bytes: Vec<(usize, char)> = pat.char_indices().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        let (_, ch) = bytes[i];
        let atom = match ch {
            '.' => {
                i += 1;
                Atom::Any
            }
            '\\' if i + 1 < bytes.len() => {
                let esc = bytes[i + 1].1;
                i += 2;
                match esc {
                    'd' => Atom::Class { items: vec![ClassItem::Digit], negated: false },
                    'w' => Atom::Class { items: vec![ClassItem::Word], negated: false },
                    's' => Atom::Class { items: vec![ClassItem::Space], negated: false },
                    't' => Atom::Lit('\t'),
                    other => Atom::Lit(other),
                }
            }
            '[' => {
                let (cls, next_i) = parse_class(&bytes, i + 1);
                i = next_i;
                cls
            }
            '(' => {
                let (grp, next_i) = parse_group(pat, &bytes, i + 1);
                i = next_i;
                grp
            }
            other => {
                i += 1;
                Atom::Lit(other)
            }
        };
        let quant = if i < bytes.len() {
            match bytes[i].1 {
                '?' => { i += 1; Quant::Opt }
                '*' => { i += 1; Quant::Star }
                '+' => { i += 1; Quant::Plus }
                _ => Quant::One,
            }
        } else {
            Quant::One
        };
        out.push(QuantAtom { atom, quant });
    }
    out
}

fn parse_class(bytes: &[(usize, char)], mut i: usize) -> (Atom, usize) {
    let negated = if i < bytes.len() && bytes[i].1 == '^' {
        i += 1;
        true
    } else {
        false
    };
    let mut items = Vec::new();
    while i < bytes.len() && bytes[i].1 != ']' {
        let ch = bytes[i].1;
        if ch == '\\' && i + 1 < bytes.len() {
            let esc = bytes[i + 1].1;
            i += 2;
            match esc {
                'd' => items.push(ClassItem::Digit),
                'w' => items.push(ClassItem::Word),
                's' => items.push(ClassItem::Space),
                't' => items.push(ClassItem::Lit('\t')),
                other => items.push(ClassItem::Lit(other)),
            }
        } else if i + 2 < bytes.len() && bytes[i + 1].1 == '-' && bytes[i + 2].1 != ']' {
            items.push(ClassItem::Range(ch, bytes[i + 2].1));
            i += 3;
        } else {
            items.push(ClassItem::Lit(ch));
            i += 1;
        }
    }
    if i < bytes.len() && bytes[i].1 == ']' {
        i += 1;
    }
    (Atom::Class { items, negated }, i)
}

fn parse_group(pat: &str, bytes: &[(usize, char)], start_i: usize) -> (Atom, usize) {
    let (mut i, mut depth, mut escaped) = (start_i, 1usize, false);
    while i < bytes.len() {
        let ch = bytes[i].1;
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        i += 1;
    }
    let inner_start = bytes.get(start_i).map_or(pat.len(), |(p, _)| *p);
    let inner_end = bytes.get(i).map_or(pat.len(), |(p, _)| *p);
    let inner = pat.get(inner_start..inner_end).unwrap_or("");
    let inner = inner.strip_prefix("?:").unwrap_or(inner);
    let branches = split_top_level_alt(inner).into_iter().map(str::to_owned).collect();
    (Atom::Group(branches), if i < bytes.len() { i + 1 } else { i })
}

fn match_atom_once(atom: &Atom, chars: &[char], pos: usize) -> Option<usize> {
    match atom {
        Atom::Any => chars.get(pos).filter(|&&c| c != '\n').map(|_| pos + 1),
        Atom::Lit(c) => chars.get(pos).filter(|&&ch| ch == *c).map(|_| pos + 1),
        Atom::Class { items, negated } => {
            let ch = *chars.get(pos)?;
            let matched = items.iter().any(|it| match it {
                ClassItem::Lit(c) => ch == *c,
                ClassItem::Range(a, b) => ch >= *a && ch <= *b,
                ClassItem::Digit => ch.is_ascii_digit(),
                ClassItem::Word => ch.is_ascii_alphanumeric() || ch == '_',
                ClassItem::Space => ch.is_whitespace(),
            });
            (matched ^ negated).then_some(pos + 1)
        }
        Atom::Group(branches) => {
            for b in branches {
                let sub = parse_atoms(b);
                if let Some(end) = match_atoms_end(&sub, chars, pos, 0) {
                    return Some(end);
                }
            }
            None
        }
    }
}

fn match_atoms_end(atoms: &[QuantAtom], chars: &[char], pos: usize, depth: usize) -> Option<usize> {
    if atoms.is_empty() || depth > 256 {
        return Some(pos);
    }
    let first = &atoms[0];
    let rest = &atoms[1..];
    match first.quant {
        Quant::One => {
            let next = match_atom_once(&first.atom, chars, pos)?;
            match_atoms_end(rest, chars, next, depth + 1)
        }
        Quant::Opt => match_atom_once(&first.atom, chars, pos)
            .and_then(|next| match_atoms_end(rest, chars, next, depth + 1))
            .or_else(|| match_atoms_end(rest, chars, pos, depth + 1)),
        Quant::Star | Quant::Plus => {
            let mut positions = Vec::new();
            let mut cur = pos;
            if matches!(first.quant, Quant::Star) {
                positions.push(cur);
            }
            while let Some(next) = match_atom_once(&first.atom, chars, cur) {
                if next == cur {
                    break;
                }
                positions.push(next);
                cur = next;
                if positions.len() > 256 {
                    break;
                }
            }
            positions
                .into_iter()
                .rev()
                .find_map(|p| match_atoms_end(rest, chars, p, depth + 1))
        }
    }
}

fn match_atoms(
    atoms: &[QuantAtom],
    chars: &[char],
    pos: usize,
    anchored_end: bool,
    depth: usize,
) -> bool {
    let Some(end) = match_atoms_end(atoms, chars, pos, depth) else {
        return false;
    };
    !anchored_end || end == chars.len()
}
