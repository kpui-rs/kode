// @author kongweiguang
#![deny(unsafe_code)]

//! Parser and single-transaction executor for Vim Ex commands (`:w`, `:q`, `:wq`, `:e`, `:s`).

/// Parsed Vim Ex command ready for host execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExCommand {
    /// Save the active document (`:w`).
    Write,
    /// Close the active view (`:q`, `:q!`).
    Quit { force: bool },
    /// Save and close the active view (`:wq`, `:x`).
    WriteQuit,
    /// Quit all views (`:qa`, `:qa!`).
    QuitAll { force: bool },
    /// Open or switch to a file path (`:e <path>`).
    EditPath(String),
    /// Jump to a 1-based line number (`:<line>`).
    GoToLine(usize),
    /// Replace pattern across current line, explicit range, or whole buffer (`:s`, `:%s`).
    Substitute(SubstituteSpec),
    /// Unrecognized Ex command forwarded for notice reporting.
    Unknown(String),
}

/// Parsed `:s/pattern/replacement/flags` specification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstituteSpec {
    pub all_lines: bool,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub pattern: String,
    pub replacement: String,
    pub global: bool,
    pub case_insensitive: bool,
    pub confirm: bool,
}

/// Parses one colon Ex command line (with or without leading `:`).
pub fn parse_ex_command(raw: &str) -> Result<ExCommand, String> {
    let trimmed = raw.trim().trim_start_matches(':').trim();
    if trimmed.is_empty() {
        return Err("empty Ex command".to_owned());
    }
    if let Ok(line) = trimmed.parse::<usize>() {
        return Ok(ExCommand::GoToLine(line.max(1)));
    }
    match trimmed {
        "w" | "write" => return Ok(ExCommand::Write),
        "q" | "quit" => return Ok(ExCommand::Quit { force: false }),
        "q!" | "quit!" => return Ok(ExCommand::Quit { force: true }),
        "wq" | "x" | "xit" => return Ok(ExCommand::WriteQuit),
        "qa" | "qall" => return Ok(ExCommand::QuitAll { force: false }),
        "qa!" | "qall!" => return Ok(ExCommand::QuitAll { force: true }),
        _ => {}
    }
    if let Some(rest) = trimmed
        .strip_prefix("e ")
        .or_else(|| trimmed.strip_prefix("edit "))
    {
        let path = rest.trim();
        if path.is_empty() {
            return Err("missing file path after :e".to_owned());
        }
        return Ok(ExCommand::EditPath(path.to_owned()));
    }
    if let Some(spec) = try_parse_substitute(trimmed)? {
        return Ok(ExCommand::Substitute(spec));
    }
    Ok(ExCommand::Unknown(trimmed.to_owned()))
}

/// Applies one `:s` / `:%s` substitution purely so the host commits it as a SINGLE Undo step.
pub fn apply_ex_substitute(
    text: &str,
    spec: &SubstituteSpec,
    cursor_line_1based: usize,
) -> Result<(String, usize), String> {
    if spec.pattern.is_empty() {
        return Err("empty substitute pattern".to_owned());
    }
    let has_trailing_nl = text.ends_with('\n');
    let lines: Vec<&str> = text.split('\n').collect();
    let total = lines.len();
    let (start_idx, end_idx) = if spec.all_lines {
        (0, total.saturating_sub(1))
    } else if let (Some(s), Some(e)) = (spec.start_line, spec.end_line) {
        let s_idx = s.saturating_sub(1).min(total.saturating_sub(1));
        let e_idx = e.saturating_sub(1).min(total.saturating_sub(1));
        (s_idx.min(e_idx), s_idx.max(e_idx))
    } else {
        let cur = cursor_line_1based.saturating_sub(1).min(total.saturating_sub(1));
        (cur, cur)
    };

    let mut out_lines = Vec::with_capacity(total);
    let mut total_replaced = 0_usize;
    for (idx, line) in lines.into_iter().enumerate() {
        if idx >= start_idx && idx <= end_idx {
            let (replaced, count) = replace_in_line(line, spec);
            total_replaced = total_replaced.saturating_add(count);
            out_lines.push(replaced);
        } else {
            out_lines.push(line.to_owned());
        }
    }
    let mut result = out_lines.join("\n");
    if has_trailing_nl && !result.ends_with('\n') {
        result.push('\n');
    }
    Ok((result, total_replaced))
}

fn try_parse_substitute(trimmed: &str) -> Result<Option<SubstituteSpec>, String> {
    let (all_lines, start_line, end_line, after_range) = if let Some(rest) = trimmed.strip_prefix('%') {
        (true, None, None, rest)
    } else if let Some((range, rest)) = split_numeric_range(trimmed) {
        (false, Some(range.0), Some(range.1), rest)
    } else {
        (false, None, None, trimmed)
    };
    let Some(after_s) = after_range
        .strip_prefix("substitute")
        .or_else(|| after_range.strip_prefix('s'))
    else {
        return Ok(None);
    };
    let mut chars = after_s.chars();
    let Some(delim) = chars.next() else {
        return Ok(None);
    };
    if delim.is_ascii_alphanumeric() {
        return Ok(None);
    }
    let body = chars.as_str();
    let (pattern, rest) = take_delimited(body, delim)?;
    let (replacement, flags) = take_delimited_optional_end(rest, delim);
    let mut global = false;
    let mut case_insensitive = false;
    let mut confirm = false;
    for flag in flags.chars() {
        match flag {
            'g' => global = true,
            'i' => case_insensitive = true,
            'c' => confirm = true,
            ' ' | '\t' => {}
            other => return Err(format!("unsupported substitute flag '{other}'")),
        }
    }
    Ok(Some(SubstituteSpec {
        all_lines,
        start_line,
        end_line,
        pattern,
        replacement,
        global,
        case_insensitive,
        confirm,
    }))
}

fn split_numeric_range(input: &str) -> Option<((usize, usize), &str)> {
    let bytes = input.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if idx == 0 {
        return None;
    }
    let first = input[..idx].parse::<usize>().ok()?;
    let rest = &input[idx..];
    if let Some(after_comma) = rest.strip_prefix(',') {
        let mut end = 0;
        let b = after_comma.as_bytes();
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        if end == 0 {
            return None;
        }
        let second = after_comma[..end].parse::<usize>().ok()?;
        Some(((first, second), &after_comma[end..]))
    } else {
        Some(((first, first), rest))
    }
}

fn take_delimited(input: &str, delim: char) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == delim {
            return Ok((out, &input[idx + ch.len_utf8()..]));
        }
        out.push(ch);
    }
    Err(format!("unterminated substitute pattern delimiter '{delim}'"))
}

fn take_delimited_optional_end(input: &str, delim: char) -> (String, &str) {
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == delim {
            return (out, &input[idx + ch.len_utf8()..]);
        }
        out.push(ch);
    }
    (out, "")
}

fn replace_in_line(line: &str, spec: &SubstituteSpec) -> (String, usize) {
    if !spec.case_insensitive {
        if spec.global {
            let count = line.matches(&spec.pattern).count();
            (line.replace(&spec.pattern, &spec.replacement), count)
        } else if line.contains(&spec.pattern) {
            (line.replacen(&spec.pattern, &spec.replacement, 1), 1)
        } else {
            (line.to_owned(), 0)
        }
    } else {
        replace_case_insensitive(line, &spec.pattern, &spec.replacement, spec.global)
    }
}

fn replace_case_insensitive(line: &str, pattern: &str, replacement: &str, global: bool) -> (String, usize) {
    let needle = pattern.to_lowercase();
    let lower = line.to_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut pos = 0_usize;
    let mut count = 0_usize;
    while let Some(rel) = lower.get(pos..).and_then(|s| s.find(&needle)) {
        let start = pos + rel;
        let end = start + needle.len();
        if let (Some(prefix), Some(_)) = (line.get(pos..start), line.get(start..end)) {
            out.push_str(prefix);
            out.push_str(replacement);
            count += 1;
            pos = end;
            if !global {
                break;
            }
        } else {
            break;
        }
    }
    if let Some(tail) = line.get(pos..) {
        out.push_str(tail);
    }
    (out, count)
}
