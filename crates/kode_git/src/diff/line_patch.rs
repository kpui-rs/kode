// @author kongweiguang
#![deny(unsafe_code)]

//! Exact zero-context line/hunk patch builder preserving CRLF, LF, UTF-8 BOM, and missing EOF newlines.

#[path = "line_patch_fenced.rs"]
pub mod fenced;

pub use self::fenced::{
    LinePatchApplyError, LinePatchFence, LinePatchRequest, apply_fenced_line_patch,
};

use std::collections::BTreeSet;

use crate::DiffError;

/// Line ending style detected from source bytes before patch synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchEol {
    Lf,
    CrLf,
    Mixed,
}

/// Direction of a partial line patch applied via `git apply --cached --unidiff-zero`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchDirection {
    /// Stage selected working-tree changes into the index.
    Stage,
    /// Reverse-apply (unstage) selected changes from the index (`-R`).
    Unstage,
}

/// One change line inside a mixed hunk selectable by an `18px` line checkbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchLineKind {
    Added,
    Removed,
}

/// One raw source line paired with its exact content and original terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawLine<'a> {
    content: &'a str,
    eol: &'a str,
}

/// A single atomic zero-context change entry inside a diff between `old_text` and `new_text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectableDiffLine {
    /// 0-based index within the hunk/diff selectable list.
    pub index: usize,
    /// Whether the line is added or removed.
    pub kind: PatchLineKind,
    /// 1-based line number on the owning side (`old` for Removed, `new` for Added).
    pub line_number: usize,
    /// Line text without its trailing terminator.
    pub text: String,
    /// Exact original line terminator (`""`, `"\n"`, or `"\r\n"`).
    pub eol: String,
}

/// Complete built zero-context patch payload ready for `git apply --cached --unidiff-zero`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltLinePatch {
    /// Raw UTF-8 patch bytes preserving exact original line terminators and no-EOF-newline markers.
    pub bytes: Vec<u8>,
    /// Number of selected change lines encoded in this patch.
    pub selected_count: usize,
    /// Whether the source starts with a UTF-8 BOM (`EF BB BF`).
    pub has_utf8_bom: bool,
    /// Detected EOL style of the target file.
    pub eol: PatchEol,
    /// CLI flags required when feeding this patch to `git apply`.
    pub git_apply_args: Vec<&'static str>,
}

/// Extracts selectable add/remove lines from a file pair using LCS alignment.
#[must_use]
pub fn collect_selectable_lines(old_text: &str, new_text: &str) -> Vec<SelectableDiffLine> {
    let old_lines = split_raw_lines(old_text);
    let new_lines = split_raw_lines(new_text);
    let ops = diff_raw_ops(&old_lines, &new_lines);
    let mut out = Vec::new();
    let mut idx = 0_usize;
    for op in ops {
        match op {
            RawOp::Equal(_) => {}
            RawOp::Remove(oi) => {
                let line = &old_lines[oi];
                out.push(SelectableDiffLine {
                    index: idx,
                    kind: PatchLineKind::Removed,
                    line_number: oi + 1,
                    text: line.content.to_owned(),
                    eol: line.eol.to_owned(),
                });
                idx += 1;
            }
            RawOp::Add(ni) => {
                let line = &new_lines[ni];
                out.push(SelectableDiffLine {
                    index: idx,
                    kind: PatchLineKind::Added,
                    line_number: ni + 1,
                    text: line.content.to_owned(),
                    eol: line.eol.to_owned(),
                });
                idx += 1;
            }
        }
    }
    out
}

/// Builds an exact zero-context unified patch containing ONLY the requested line indices.
///
/// Unselected additions are omitted completely and unselected deletions remain intact in the
/// simulated baseline so `git apply --cached --unidiff-zero` stages only the chosen lines without
/// perturbing EOLs, UTF-8 BOMs, or missing EOF newlines.
pub fn build_line_patch(
    repo_relative_path: &str,
    old_text: &str,
    new_text: &str,
    selected_indices: &BTreeSet<usize>,
    direction: PatchDirection,
) -> Result<BuiltLinePatch, DiffError> {
    if old_text.as_bytes().contains(&0) || new_text.as_bytes().contains(&0) {
        return Err(DiffError::BinaryFile);
    }
    let has_utf8_bom = old_text.starts_with('\u{FEFF}') || new_text.starts_with('\u{FEFF}');
    let eol = detect_eol(new_text)
        .or_else(|| detect_eol(old_text))
        .unwrap_or(PatchEol::Lf);
    let old_lines = split_raw_lines(old_text);
    let new_lines = split_raw_lines(new_text);
    let ops = diff_raw_ops(&old_lines, &new_lines);
    let (patch_hunks, emitted_selected) =
        render_selected_hunks(&ops, &old_lines, &new_lines, selected_indices);
    let mut out = String::new();
    if emitted_selected > 0 {
        let normalized_path = repo_relative_path.replace('\\', "/");
        out.push_str(&format!(
            "--- a/{normalized_path}\n+++ b/{normalized_path}\n"
        ));
        out.push_str(&patch_hunks);
    }
    let mut git_apply_args = vec!["apply", "--cached", "--unidiff-zero"];
    if direction == PatchDirection::Unstage {
        git_apply_args.push("-R");
    }
    Ok(BuiltLinePatch {
        bytes: out.into_bytes(),
        selected_count: emitted_selected,
        has_utf8_bom,
        eol,
        git_apply_args,
    })
}

fn render_selected_hunks(
    ops: &[RawOp],
    old_lines: &[RawLine<'_>],
    new_lines: &[RawLine<'_>],
    selected_indices: &BTreeSet<usize>,
) -> (String, usize) {
    let mut patch_hunks = String::new();
    let mut change_idx = 0_usize;
    let mut old_cursor = 0_usize;
    let mut emitted_selected = 0_usize;
    let mut running_delta = 0_isize;
    let mut i = 0_usize;
    while i < ops.len() {
        match ops[i] {
            RawOp::Equal(oi) => {
                old_cursor = oi + 1;
                i += 1;
            }
            RawOp::Remove(_) | RawOp::Add(_) => {
                let block_old_start = old_cursor;
                let mut block_old = Vec::<&RawLine<'_>>::new();
                let mut block_new = Vec::<&RawLine<'_>>::new();
                let mut block_has_selected = false;
                while i < ops.len() {
                    match ops[i] {
                        RawOp::Equal(_) => break,
                        RawOp::Remove(oi) => {
                            let line = &old_lines[oi];
                            block_old.push(line);
                            if selected_indices.contains(&change_idx) {
                                block_has_selected = true;
                                emitted_selected += 1;
                            } else {
                                block_new.push(line);
                            }
                            change_idx += 1;
                            old_cursor = oi + 1;
                            i += 1;
                        }
                        RawOp::Add(ni) => {
                            let line = &new_lines[ni];
                            if selected_indices.contains(&change_idx) {
                                block_new.push(line);
                                block_has_selected = true;
                                emitted_selected += 1;
                            }
                            change_idx += 1;
                            i += 1;
                        }
                    }
                }
                if block_has_selected {
                    running_delta = emit_selected_block(
                        &mut patch_hunks,
                        &block_old,
                        &block_new,
                        block_old_start,
                        running_delta,
                    );
                }
            }
        }
    }
    (patch_hunks, emitted_selected)
}

/// Applies a zero-context `BuiltLinePatch` directly to a text snapshot for pure-Rust verification.
#[must_use]
pub fn detect_eol(text: &str) -> Option<PatchEol> {
    let mut has_lf = false;
    let mut has_crlf = false;
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            if idx > 0 && bytes[idx - 1] == b'\r' {
                has_crlf = true;
            } else {
                has_lf = true;
            }
        }
    }
    match (has_lf, has_crlf) {
        (false, false) => None,
        (true, false) => Some(PatchEol::Lf),
        (false, true) => Some(PatchEol::CrLf),
        (true, true) => Some(PatchEol::Mixed),
    }
}

/// Trims identical edges from a selected block and emits one zero-context hunk header.
fn emit_selected_block(
    out: &mut String,
    block_old: &[&RawLine<'_>],
    block_new: &[&RawLine<'_>],
    block_old_start: usize,
    running_delta: isize,
) -> isize {
    let old_kept = block_old.len();
    let new_kept = block_new.len();
    let mut prefix = 0_usize;
    while prefix < old_kept && prefix < new_kept && raw_eq(block_old[prefix], block_new[prefix]) {
        prefix += 1;
    }
    let mut suffix = 0_usize;
    while suffix < (old_kept - prefix)
        && suffix < (new_kept - prefix)
        && raw_eq(
            block_old[old_kept - 1 - suffix],
            block_new[new_kept - 1 - suffix],
        )
    {
        suffix += 1;
    }
    let sub_old = &block_old[prefix..old_kept - suffix];
    let sub_new = &block_new[prefix..new_kept - suffix];
    if sub_old.is_empty() && sub_new.is_empty() {
        return running_delta;
    }
    let eff_old_pos = block_old_start + prefix;
    let eff_new_pos = (eff_old_pos as isize + running_delta) as usize;
    let old_hdr_start = if sub_old.is_empty() {
        eff_old_pos
    } else {
        eff_old_pos + 1
    };
    let new_hdr_start = if sub_new.is_empty() {
        eff_new_pos
    } else {
        eff_new_pos + 1
    };
    out.push_str(&format!(
        "@@ -{old_hdr_start},{} +{new_hdr_start},{} @@\n",
        sub_old.len(),
        sub_new.len()
    ));
    for line in sub_old {
        write_patch_line(out, '-', line);
    }
    for line in sub_new {
        write_patch_line(out, '+', line);
    }
    running_delta + sub_new.len() as isize - sub_old.len() as isize
}

fn write_patch_line(out: &mut String, prefix: char, line: &RawLine<'_>) {
    out.push(prefix);
    out.push_str(line.content);
    if line.eol.is_empty() {
        out.push_str("\n\\ No newline at end of file\n");
    } else {
        out.push_str(line.eol);
    }
}

fn split_raw_lines(text: &str) -> Vec<RawLine<'_>> {
    let mut lines = Vec::new();
    let mut start = 0_usize;
    for (idx, _) in text.match_indices('\n') {
        let end = idx + 1;
        let raw = &text[start..end];
        if let Some(content) = raw.strip_suffix("\r\n") {
            lines.push(RawLine {
                content,
                eol: "\r\n",
            });
        } else if let Some(content) = raw.strip_suffix('\n') {
            lines.push(RawLine { content, eol: "\n" });
        } else {
            lines.push(RawLine {
                content: raw,
                eol: "",
            });
        }
        start = end;
    }
    if start < text.len() {
        lines.push(RawLine {
            content: &text[start..],
            eol: "",
        });
    }
    lines
}

fn raw_eq(a: &RawLine<'_>, b: &RawLine<'_>) -> bool {
    a.content == b.content && a.eol == b.eol
}

#[derive(Clone, Copy, Debug)]
enum RawOp {
    Equal(usize),
    Remove(usize),
    Add(usize),
}

/// Computes exact ordered line edit ops via prefix/suffix trim + LCS DP fallback.
fn diff_raw_ops(old: &[RawLine<'_>], new: &[RawLine<'_>]) -> Vec<RawOp> {
    let mut prefix = 0_usize;
    while prefix < old.len() && prefix < new.len() && raw_eq(&old[prefix], &new[prefix]) {
        prefix += 1;
    }
    let mut suffix = 0_usize;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && raw_eq(&old[old.len() - 1 - suffix], &new[new.len() - 1 - suffix])
    {
        suffix += 1;
    }
    let mid_old = &old[prefix..old.len() - suffix];
    let mid_new = &new[prefix..new.len() - suffix];
    let mut ops = Vec::with_capacity(old.len() + new.len());
    for idx in 0..prefix {
        ops.push(RawOp::Equal(idx));
    }
    let m = mid_old.len();
    let n = mid_new.len();
    if m.saturating_mul(n) <= 4_000_000 {
        let mut dp = vec![0_u32; (m + 1) * (n + 1)];
        let stride = n + 1;
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * stride + j] = if raw_eq(&mid_old[i], &mid_new[j]) {
                    dp[(i + 1) * stride + j + 1] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0_usize, 0_usize);
        while i < m && j < n {
            if raw_eq(&mid_old[i], &mid_new[j]) {
                ops.push(RawOp::Equal(prefix + i));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
                ops.push(RawOp::Remove(prefix + i));
                i += 1;
            } else {
                ops.push(RawOp::Add(prefix + j));
                j += 1;
            }
        }
        while i < m {
            ops.push(RawOp::Remove(prefix + i));
            i += 1;
        }
        while j < n {
            ops.push(RawOp::Add(prefix + j));
            j += 1;
        }
    } else {
        for i in 0..m {
            ops.push(RawOp::Remove(prefix + i));
        }
        for j in 0..n {
            ops.push(RawOp::Add(prefix + j));
        }
    }
    let tail_old = old.len() - suffix;
    for k in 0..suffix {
        ops.push(RawOp::Equal(tail_old + k));
    }
    ops
}
