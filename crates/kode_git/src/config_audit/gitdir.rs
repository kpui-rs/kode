// @author kongweiguang
#![deny(unsafe_code)]

//! Conservative evaluator for the supported `includeIf gitdir` condition subset.

use std::path::Path;

#[derive(Clone, Debug)]
pub(super) struct GitdirCondition {
    pattern: String,
    ignore_ascii_case: bool,
}

pub(super) fn parse_condition(raw: &str, home: &Path) -> Result<GitdirCondition, ()> {
    let (condition, pattern) = if let Some(pattern) = raw.strip_prefix("gitdir:") {
        (false, pattern)
    } else if let Some(pattern) = raw.strip_prefix("gitdir/i:") {
        (true, pattern)
    } else {
        return Err(());
    };
    let pattern = normalize_pattern(pattern, home)?;
    Ok(GitdirCondition {
        pattern,
        ignore_ascii_case: condition,
    })
}

pub(super) fn condition_matches(condition: &GitdirCondition, git_dir: &Path) -> Result<bool, ()> {
    let candidate = normalize_candidate(git_dir);
    if candidate.len() > 8192 || condition.pattern.len().saturating_mul(candidate.len()) > 4_000_000
    {
        return Err(());
    }
    if glob_matches(
        condition.pattern.as_bytes(),
        candidate.as_bytes(),
        condition.ignore_ascii_case,
    ) {
        return Ok(true);
    }
    let with_directory_separator = format!("{}/", candidate.trim_end_matches('/'));
    Ok(glob_matches(
        condition.pattern.as_bytes(),
        with_directory_separator.as_bytes(),
        condition.ignore_ascii_case,
    ))
}

fn normalize_pattern(raw: &str, home: &Path) -> Result<String, ()> {
    if raw.is_empty() || raw.contains(['?', '[', ']']) {
        return Err(());
    }
    let mut normalized = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\\' {
            if matches!(chars.peek(), Some('*' | '?' | '[' | ']' | '\\')) {
                return Err(());
            }
            normalized.push('/');
        } else {
            normalized.push(character);
        }
    }

    if normalized == "~" || normalized.starts_with("~/") {
        if !home.is_absolute() {
            return Err(());
        }
        let suffix = normalized.strip_prefix('~').ok_or(())?;
        normalized = format!("{}{}", normalize_candidate(home), suffix);
    } else if normalized.starts_with('~') {
        return Err(());
    }

    while normalized.starts_with("./") {
        normalized.drain(..2);
    }
    if normalized == "." || normalized.starts_with("../") || normalized == ".." {
        return Err(());
    }
    if normalized.is_empty() {
        return Err(());
    }

    if normalized.ends_with('/') {
        normalized.push_str("**");
    }
    if !is_absolute_pattern(&normalized) {
        normalized.insert_str(0, "**/");
    }
    Ok(normalized)
}

fn is_absolute_pattern(pattern: &str) -> bool {
    pattern.starts_with('/')
        || pattern.starts_with("//")
        || (pattern.as_bytes().get(1) == Some(&b':')
            && pattern.as_bytes()[0].is_ascii_alphabetic()
            && pattern.as_bytes().get(2) == Some(&b'/'))
}

fn normalize_candidate(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn glob_matches(pattern: &[u8], candidate: &[u8], ignore_ascii_case: bool) -> bool {
    let mut reachable = vec![false; candidate.len() + 1];
    reachable[0] = true;
    let mut index = 0;
    while index < pattern.len() {
        if pattern[index] == b'*' {
            let double_star = pattern.get(index + 1) == Some(&b'*');
            if double_star && pattern.get(index + 2) == Some(&b'/') {
                index += 3;
                let mut next = vec![false; candidate.len() + 1];
                let mut can_consume_directory = false;
                for offset in 0..=candidate.len() {
                    if reachable[offset] {
                        next[offset] = true;
                        can_consume_directory = true;
                    }
                    if offset > 0 && candidate[offset - 1] == b'/' && can_consume_directory {
                        next[offset] = true;
                    }
                }
                reachable = next;
                continue;
            }
            index += if double_star { 2 } else { 1 };
            let mut next = vec![false; candidate.len() + 1];
            for offset in 0..=candidate.len() {
                if reachable[offset] {
                    next[offset] = true;
                }
                if offset > 0 && next[offset - 1] && (double_star || candidate[offset - 1] != b'/')
                {
                    next[offset] = true;
                }
            }
            reachable = next;
            continue;
        }

        let mut next = vec![false; candidate.len() + 1];
        for offset in 0..candidate.len() {
            if reachable[offset]
                && bytes_match(pattern[index], candidate[offset], ignore_ascii_case)
            {
                next[offset + 1] = true;
            }
        }
        reachable = next;
        index += 1;
    }
    reachable[candidate.len()]
}

fn bytes_match(pattern: u8, candidate: u8, ignore_ascii_case: bool) -> bool {
    if ignore_ascii_case {
        pattern.eq_ignore_ascii_case(&candidate)
    } else {
        pattern == candidate
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{condition_matches, parse_condition};

    #[test]
    fn evaluates_gitdir_globs_and_case_modes() {
        let root = if cfg!(windows) {
            "C:/Users/Alice"
        } else {
            "/Users/Alice"
        };
        let git_dir =
            std::path::PathBuf::from(format!("{root}/Projects/Repo/.git/worktrees/Feature"));
        let home = Path::new(root);
        let absolute = format!("gitdir:{root}/Projects/Repo/");
        let cases = [
            (absolute.as_str(), true),
            ("gitdir:Repo/**/Feature", true),
            ("gitdir:Projects/*/Repo", false),
            ("gitdir:**/worktrees/*", true),
            ("gitdir/i:users/alice/projects/repo/**", true),
            ("gitdir:~/Projects/Repo/", true),
            ("gitdir:./Repo/**", true),
        ];
        for (condition, expected) in cases {
            let parsed = parse_condition(condition, home).expect("supported condition");
            assert_eq!(
                condition_matches(&parsed, &git_dir),
                Ok(expected),
                "{condition}"
            );
        }
        let one_star_target = std::path::PathBuf::from(format!("{root}/Projects/Tools/Repo/.git"));
        let one_star =
            parse_condition("gitdir:Projects/*/Repo/", home).expect("single-star condition");
        assert_eq!(condition_matches(&one_star, &one_star_target), Ok(true));
    }

    #[test]
    fn rejects_unsupported_condition_syntax() {
        let home = Path::new("/home/test");
        for condition in [
            "onbranch:main",
            "hasconfig:remote.*.url:https://example.invalid",
            "gitdir:/repo/[ab]",
            "gitdir:/repo/?",
            r"gitdir:/repo/\*",
            "gitdir:../outside",
        ] {
            assert!(parse_condition(condition, home).is_err(), "{condition}");
        }
    }
}
