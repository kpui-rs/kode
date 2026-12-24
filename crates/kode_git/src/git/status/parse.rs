// @author kongweiguang

//! Strict NUL-delimited `git status --porcelain=v2 -z` parser routines.

use super::super::error::GitError;
use super::super::identity::{GitObjectId, ObjectFormat};
use super::{
    GitBranchInfo, GitChangeEntry, GitConflictEntry, GitHeadState, GitStatusCode, GitStatusEntry,
    GitStatusSnapshot, GitSubmoduleState,
};

const CMD: &str = "status --porcelain=v2 -z";

/// Parses raw NUL-delimited `git status --porcelain=v2 -z` output using `format`.
pub(in crate::git) fn parse_porcelain_v2_z(
    bytes: &[u8],
    format: ObjectFormat,
) -> Result<GitStatusSnapshot, GitError> {
    let mut branch = GitBranchInfo::default();
    let mut entries = Vec::new();
    let mut cursor = bytes;
    while !cursor.is_empty() {
        let (record, rest) = take_nul_field(cursor)?;
        cursor = rest;
        if let Some(header) = record.strip_prefix(b"# ") {
            parse_branch_header(header, format, &mut branch)?;
        } else if let Some(body) = record.strip_prefix(b"1 ") {
            entries.push(GitStatusEntry::Changed(parse_ordinary(body, format)?));
        } else if let Some(body) = record.strip_prefix(b"2 ") {
            let (orig_path, after_orig) = take_nul_field(cursor)?;
            cursor = after_orig;
            if orig_path.is_empty() {
                return Err(GitError::InvalidGitOutput { command: CMD });
            }
            entries.push(GitStatusEntry::Changed(parse_rename_copy(
                body,
                orig_path.to_vec(),
                format,
            )?));
        } else if let Some(body) = record.strip_prefix(b"u ") {
            entries.push(GitStatusEntry::Unmerged(parse_unmerged(body, format)?));
        } else if let Some(path) = record.strip_prefix(b"? ") {
            if path.is_empty() {
                return Err(GitError::InvalidGitOutput { command: CMD });
            }
            entries.push(GitStatusEntry::Untracked(path.to_vec()));
        } else if let Some(path) = record.strip_prefix(b"! ") {
            if path.is_empty() {
                return Err(GitError::InvalidGitOutput { command: CMD });
            }
            entries.push(GitStatusEntry::Ignored(path.to_vec()));
        } else {
            return Err(GitError::InvalidGitOutput { command: CMD });
        }
    }
    Ok(GitStatusSnapshot { branch, entries })
}

/// Parses known `# branch.*` header lines and skips future extension headers cleanly.
fn parse_branch_header(
    header: &[u8],
    format: ObjectFormat,
    branch: &mut GitBranchInfo,
) -> Result<(), GitError> {
    if let Some(value) = header.strip_prefix(b"branch.oid ") {
        if value == b"(initial)" {
            branch.is_unborn = true;
            branch.head_oid = None;
        } else {
            branch.is_unborn = false;
            branch.head_oid = Some(parse_required_oid(value, format)?);
        }
    } else if let Some(value) = header.strip_prefix(b"branch.head ") {
        if value == b"(detached)" {
            branch.head = Some(GitHeadState::Detached);
            branch.head_raw = None;
        } else {
            branch.head_raw = Some(value.to_vec());
            branch.head = Some(GitHeadState::Branch(
                String::from_utf8_lossy(value).into_owned(),
            ));
        }
    } else if let Some(value) = header.strip_prefix(b"branch.upstream ") {
        branch.upstream_raw = Some(value.to_vec());
        branch.upstream = Some(String::from_utf8_lossy(value).into_owned());
    } else if let Some(value) = header.strip_prefix(b"branch.ab ") {
        let (ahead_raw, behind_raw) = split_space(value)?;
        let ahead = ahead_raw
            .strip_prefix(b"+")
            .ok_or(GitError::InvalidGitOutput { command: CMD })?;
        let behind = behind_raw
            .strip_prefix(b"-")
            .ok_or(GitError::InvalidGitOutput { command: CMD })?;
        branch.ahead = Some(parse_decimal_u64(ahead)?);
        branch.behind = Some(parse_decimal_u64(behind)?);
    }
    Ok(())
}

/// Parses an ordinary changed entry (`<XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>`).
fn parse_ordinary(body: &[u8], format: ObjectFormat) -> Result<GitChangeEntry, GitError> {
    let (xy, rest) = split_space(body)?;
    let (sub, rest) = split_space(rest)?;
    let (m_h, rest) = split_space(rest)?;
    let (m_i, rest) = split_space(rest)?;
    let (m_w, rest) = split_space(rest)?;
    let (h_h, rest) = split_space(rest)?;
    let (h_i, path) = split_space(rest)?;
    if path.is_empty() {
        return Err(GitError::InvalidGitOutput { command: CMD });
    }
    Ok(GitChangeEntry {
        code: parse_status_code(xy)?,
        submodule: parse_submodule_state(sub)?,
        mode_head: parse_octal(m_h)?,
        mode_index: parse_octal(m_i)?,
        mode_worktree: parse_octal(m_w)?,
        oid_head: parse_nullable_oid(h_h, format)?,
        oid_index: parse_nullable_oid(h_i, format)?,
        rename_or_copy: None,
        path: path.to_vec(),
        orig_path: None,
    })
}

/// Parses a renamed or copied entry (`<XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>`).
fn parse_rename_copy(
    body: &[u8],
    orig_path: Vec<u8>,
    format: ObjectFormat,
) -> Result<GitChangeEntry, GitError> {
    let (xy, rest) = split_space(body)?;
    let (sub, rest) = split_space(rest)?;
    let (m_h, rest) = split_space(rest)?;
    let (m_i, rest) = split_space(rest)?;
    let (m_w, rest) = split_space(rest)?;
    let (h_h, rest) = split_space(rest)?;
    let (h_i, rest) = split_space(rest)?;
    let (x_score, path) = split_space(rest)?;
    if path.is_empty() || x_score.len() < 2 {
        return Err(GitError::InvalidGitOutput { command: CMD });
    }
    let kind = match x_score[0] {
        b'R' => 'R',
        b'C' => 'C',
        _ => return Err(GitError::InvalidGitOutput { command: CMD }),
    };
    let score = parse_decimal_u64(&x_score[1..])?;
    let score = u16::try_from(score).map_err(|_| GitError::InvalidGitOutput { command: CMD })?;
    Ok(GitChangeEntry {
        code: parse_status_code(xy)?,
        submodule: parse_submodule_state(sub)?,
        mode_head: parse_octal(m_h)?,
        mode_index: parse_octal(m_i)?,
        mode_worktree: parse_octal(m_w)?,
        oid_head: parse_nullable_oid(h_h, format)?,
        oid_index: parse_nullable_oid(h_i, format)?,
        rename_or_copy: Some((kind, score)),
        path: path.to_vec(),
        orig_path: Some(orig_path),
    })
}

/// Parses an unmerged conflict entry (`<XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>`).
fn parse_unmerged(body: &[u8], format: ObjectFormat) -> Result<GitConflictEntry, GitError> {
    let (xy, rest) = split_space(body)?;
    let (sub, rest) = split_space(rest)?;
    let (m1, rest) = split_space(rest)?;
    let (m2, rest) = split_space(rest)?;
    let (m3, rest) = split_space(rest)?;
    let (mw, rest) = split_space(rest)?;
    let (h1, rest) = split_space(rest)?;
    let (h2, rest) = split_space(rest)?;
    let (h3, path) = split_space(rest)?;
    if path.is_empty() {
        return Err(GitError::InvalidGitOutput { command: CMD });
    }
    Ok(GitConflictEntry {
        code: parse_status_code(xy)?,
        submodule: parse_submodule_state(sub)?,
        modes: [
            parse_octal(m1)?,
            parse_octal(m2)?,
            parse_octal(m3)?,
            parse_octal(mw)?,
        ],
        oids: [
            parse_nullable_oid(h1, format)?,
            parse_nullable_oid(h2, format)?,
            parse_nullable_oid(h3, format)?,
        ],
        path: path.to_vec(),
    })
}

fn parse_status_code(raw: &[u8]) -> Result<GitStatusCode, GitError> {
    GitStatusCode::parse(raw).ok_or(GitError::InvalidGitOutput { command: CMD })
}

fn parse_submodule_state(raw: &[u8]) -> Result<GitSubmoduleState, GitError> {
    GitSubmoduleState::parse(raw).ok_or(GitError::InvalidGitOutput { command: CMD })
}

/// Reads one NUL-terminated field from `bytes`, rejecting an unterminated trailing record.
fn take_nul_field(bytes: &[u8]) -> Result<(&[u8], &[u8]), GitError> {
    let Some(end) = bytes.iter().position(|byte| *byte == 0) else {
        return Err(GitError::InvalidGitOutput { command: CMD });
    };
    Ok((&bytes[..end], &bytes[end + 1..]))
}

/// Splits on the first ASCII space so path fields retain embedded spaces verbatim.
fn split_space(bytes: &[u8]) -> Result<(&[u8], &[u8]), GitError> {
    let Some(pos) = bytes.iter().position(|byte| *byte == b' ') else {
        return Err(GitError::InvalidGitOutput { command: CMD });
    };
    Ok((&bytes[..pos], &bytes[pos + 1..]))
}

fn parse_utf8(bytes: &[u8]) -> Result<&str, GitError> {
    std::str::from_utf8(bytes).map_err(|_| GitError::InvalidGitOutput { command: CMD })
}

fn parse_octal(bytes: &[u8]) -> Result<u32, GitError> {
    u32::from_str_radix(parse_utf8(bytes)?, 8)
        .map_err(|_| GitError::InvalidGitOutput { command: CMD })
}

fn parse_decimal_u64(bytes: &[u8]) -> Result<u64, GitError> {
    parse_utf8(bytes)?
        .parse::<u64>()
        .map_err(|_| GitError::InvalidGitOutput { command: CMD })
}

fn parse_required_oid(bytes: &[u8], format: ObjectFormat) -> Result<GitObjectId, GitError> {
    GitObjectId::parse(parse_utf8(bytes)?.to_owned(), format)
}

fn parse_nullable_oid(bytes: &[u8], format: ObjectFormat) -> Result<Option<GitObjectId>, GitError> {
    let oid = parse_required_oid(bytes, format)?;
    if oid.as_str().bytes().all(|byte| byte == b'0') {
        Ok(None)
    } else {
        Ok(Some(oid))
    }
}
