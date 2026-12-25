// @author kongweiguang
#![deny(unsafe_code)]

//! Three-way merge chunk solver (`Base / Current / Incoming`), `AA` fallback, and `-m` mergetool CLI args.

use std::path::PathBuf;
use std::sync::Arc;

/// Resolution action applied to one 3-way merge conflict block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeConflictAction {
    AcceptCurrent,
    AcceptIncoming,
    AcceptBoth { current_first: bool },
    Ignore,
}

/// Resolution status of one conflict chunk in a 3-way merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictResolution {
    Unresolved,
    Resolved(MergeConflictAction),
}

/// One conflict chunk spanning Current (HEAD) and Incoming lines relative to Base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictChunkState {
    pub id: usize,
    pub base_lines: Vec<String>,
    pub current_lines: Vec<String>,
    pub incoming_lines: Vec<String>,
    pub resolution: ConflictResolution,
}

/// One aligned block in a 3-way merge view (`Equal`, auto-merged, or `Conflict`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeChunk {
    Equal(Vec<String>),
    /// Non-conflicting change present only in Current (blue ribbon).
    LocalOnly {
        current_lines: Vec<String>,
        applied: bool,
    },
    /// Non-conflicting change present only in Incoming (green ribbon).
    IncomingOnly {
        incoming_lines: Vec<String>,
        applied: bool,
    },
    /// True conflict requiring explicit user choice (red ribbon).
    Conflict(ConflictChunkState),
}

/// Complete state of a full-width 3-Pane Merge session or read-only Merge Commit review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreeWayMergeState {
    pub path: PathBuf,
    pub base_text: Arc<str>,
    pub current_text: Arc<str>,
    pub incoming_text: Arc<str>,
    pub no_common_ancestor: bool,
    pub readonly_commit_review: bool,
    pub chunks: Vec<MergeChunk>,
}

impl ThreeWayMergeState {
    /// Builds a 3-way merge from stage `1/2/3` contents (`no_common_ancestor = true` for `AA`).
    #[must_use]
    pub fn from_texts(
        path: PathBuf,
        base: &str,
        current: &str,
        incoming: &str,
        no_common_ancestor: bool,
    ) -> Self {
        let chunks = if no_common_ancestor {
            build_aa_chunks(current, incoming)
        } else {
            build_three_way_chunks(base, current, incoming)
        };
        Self {
            path,
            base_text: Arc::from(base),
            current_text: Arc::from(current),
            incoming_text: Arc::from(incoming),
            no_common_ancestor,
            readonly_commit_review: false,
            chunks,
        }
    }

    /// Builds a read-only 3-pane review model for a multi-parent merge commit.
    #[must_use]
    pub fn for_merge_commit_review(
        path: PathBuf,
        parent1: &str,
        merged: &str,
        parent2: &str,
    ) -> Self {
        let mut state = Self::from_texts(path, merged, parent1, parent2, false);
        state.readonly_commit_review = true;
        state
    }

    /// Applies all non-conflicting `LocalOnly` and `IncomingOnly` chunks automatically.
    pub fn apply_non_conflicting(&mut self) -> usize {
        let mut count = 0_usize;
        for chunk in &mut self.chunks {
            match chunk {
                MergeChunk::LocalOnly { applied, .. }
                | MergeChunk::IncomingOnly { applied, .. }
                    if !*applied =>
                {
                    *applied = true;
                    count += 1;
                }
                _ => {}
            }
        }
        count
    }

    /// Resolves conflict `conflict_id` using `action`.
    pub fn resolve_conflict(&mut self, conflict_id: usize, action: MergeConflictAction) -> bool {
        if self.readonly_commit_review {
            return false;
        }
        for chunk in &mut self.chunks {
            if let MergeChunk::Conflict(state) = chunk
                && state.id == conflict_id
            {
                state.resolution = ConflictResolution::Resolved(action);
                return true;
            }
        }
        false
    }

    /// Reverts a previously resolved conflict back to `Unresolved` (`↺` undo button).
    pub fn undo_resolution(&mut self, conflict_id: usize) -> bool {
        if self.readonly_commit_review {
            return false;
        }
        for chunk in &mut self.chunks {
            if let MergeChunk::Conflict(state) = chunk
                && state.id == conflict_id
            {
                state.resolution = ConflictResolution::Unresolved;
                return true;
            }
        }
        false
    }

    /// Accepts Current for all unresolved conflicts.
    pub fn accept_all_current(&mut self) {
        self.resolve_all_unresolved(MergeConflictAction::AcceptCurrent);
    }

    /// Accepts Incoming for all unresolved conflicts.
    pub fn accept_all_incoming(&mut self) {
        self.resolve_all_unresolved(MergeConflictAction::AcceptIncoming);
    }

    /// Returns total conflict blocks and unresolved count `(resolved, unresolved)`.
    #[must_use]
    pub fn conflict_counts(&self) -> (usize, usize) {
        let mut resolved = 0_usize;
        let mut unresolved = 0_usize;
        for chunk in &self.chunks {
            if let MergeChunk::Conflict(state) = chunk {
                match state.resolution {
                    ConflictResolution::Resolved(_) => resolved += 1,
                    ConflictResolution::Unresolved => unresolved += 1,
                }
            }
        }
        (resolved, unresolved)
    }

    /// Returns the number of unresolved conflict blocks.
    #[must_use]
    pub fn unresolved_count(&self) -> usize {
        self.conflict_counts().1
    }

    /// Assembles the merged output text using all applied changes and resolved conflicts.
    #[must_use]
    pub fn assemble_result(&self) -> String {
        let mut lines = Vec::new();
        for chunk in &self.chunks {
            match chunk {
                MergeChunk::Equal(eq) => lines.extend(eq.iter().cloned()),
                MergeChunk::LocalOnly {
                    current_lines,
                    applied,
                } => {
                    if *applied {
                        lines.extend(current_lines.iter().cloned());
                    }
                }
                MergeChunk::IncomingOnly {
                    incoming_lines,
                    applied,
                } => {
                    if *applied {
                        lines.extend(incoming_lines.iter().cloned());
                    }
                }
                MergeChunk::Conflict(state) => match state.resolution {
                    ConflictResolution::Resolved(MergeConflictAction::AcceptCurrent) => {
                        lines.extend(state.current_lines.iter().cloned());
                    }
                    ConflictResolution::Resolved(MergeConflictAction::AcceptIncoming) => {
                        lines.extend(state.incoming_lines.iter().cloned());
                    }
                    ConflictResolution::Resolved(MergeConflictAction::AcceptBoth {
                        current_first: true,
                    }) => {
                        lines.extend(state.current_lines.iter().cloned());
                        lines.extend(state.incoming_lines.iter().cloned());
                    }
                    ConflictResolution::Resolved(MergeConflictAction::AcceptBoth {
                        current_first: false,
                    }) => {
                        lines.extend(state.incoming_lines.iter().cloned());
                        lines.extend(state.current_lines.iter().cloned());
                    }
                    ConflictResolution::Resolved(MergeConflictAction::Ignore) => {}
                    ConflictResolution::Unresolved => {
                        lines.push("<<<<<<< HEAD".to_owned());
                        lines.extend(state.current_lines.iter().cloned());
                        lines.push("=======".to_owned());
                        lines.extend(state.incoming_lines.iter().cloned());
                        lines.push(">>>>>>> incoming".to_owned());
                    }
                },
            }
        }
        lines.join("\n")
    }

    fn resolve_all_unresolved(&mut self, action: MergeConflictAction) {
        if self.readonly_commit_review {
            return;
        }
        for chunk in &mut self.chunks {
            if let MergeChunk::Conflict(state) = chunk
                && state.resolution == ConflictResolution::Unresolved
            {
                state.resolution = ConflictResolution::Resolved(action);
            }
        }
    }
}

/// Parsed CLI mergetool arguments: `kode -m <base> <local> <remote> <merged>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergetoolArgs {
    pub base: PathBuf,
    pub local: PathBuf,
    pub remote: PathBuf,
    pub merged: PathBuf,
}

impl MergetoolArgs {
    /// Parses `-m <base> <local> <remote> <merged>` from command-line argument slices.
    #[must_use]
    pub fn parse(args: &[String]) -> Option<Self> {
        let pos = args.iter().position(|a| a == "-m" || a == "--mergetool")?;
        let base = PathBuf::from(args.get(pos + 1)?);
        let local = PathBuf::from(args.get(pos + 2)?);
        let remote = PathBuf::from(args.get(pos + 3)?);
        let merged = PathBuf::from(args.get(pos + 4)?);
        Some(Self {
            base,
            local,
            remote,
            merged,
        })
    }
}

/// Line span of one inline Git conflict marker block (`<<<<<<<` / `=======` / `>>>>>>>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineConflictSpan {
    pub start_line: usize,
    pub separator_line: usize,
    pub end_line: usize,
}

/// Scans text for inline Git conflict marker blocks for editor action-strip overlay.
#[must_use]
pub fn find_inline_conflicts(text: &str) -> Vec<InlineConflictSpan> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut sep: Option<usize> = None;
    for (idx, line) in text.lines().enumerate() {
        if line.starts_with("<<<<<<<") {
            start = Some(idx);
            sep = None;
        } else if line.starts_with("=======") && start.is_some() {
            sep = Some(idx);
        } else if line.starts_with(">>>>>>>")
            && let (Some(s), Some(mid)) = (start.take(), sep.take())
        {
            out.push(InlineConflictSpan {
                start_line: s,
                separator_line: mid,
                end_line: idx,
            });
        }
    }
    out
}

fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.lines().map(str::to_owned).collect()
    }
}

fn build_aa_chunks(current: &str, incoming: &str) -> Vec<MergeChunk> {
    let cur = split_lines(current);
    let inc = split_lines(incoming);
    if cur == inc {
        return vec![MergeChunk::Equal(cur)];
    }
    vec![MergeChunk::Conflict(ConflictChunkState {
        id: 0,
        base_lines: Vec::new(),
        current_lines: cur,
        incoming_lines: inc,
        resolution: ConflictResolution::Unresolved,
    })]
}

fn build_three_way_chunks(base: &str, current: &str, incoming: &str) -> Vec<MergeChunk> {
    let b = split_lines(base);
    let c = split_lines(current);
    let i = split_lines(incoming);
    let max_len = b.len().max(c.len()).max(i.len());
    let mut chunks = Vec::new();
    let mut conflict_id = 0_usize;
    let mut idx = 0_usize;
    while idx < max_len {
        let (bl, cl, il) = (b.get(idx), c.get(idx), i.get(idx));
        if bl == cl && bl == il {
            chunks.push(MergeChunk::Equal(take_while_lines(&b, &mut idx, max_len, |k| {
                b.get(k) == c.get(k) && b.get(k) == i.get(k)
            })));
        } else if bl == il && bl != cl {
            chunks.push(MergeChunk::LocalOnly {
                current_lines: take_while_lines(&c, &mut idx, max_len, |k| {
                    b.get(k) == i.get(k) && b.get(k) != c.get(k)
                }),
                applied: false,
            });
        } else if bl == cl && bl != il {
            chunks.push(MergeChunk::IncomingOnly {
                incoming_lines: take_while_lines(&i, &mut idx, max_len, |k| {
                    b.get(k) == c.get(k) && b.get(k) != i.get(k)
                }),
                applied: false,
            });
        } else if cl == il {
            chunks.push(MergeChunk::Equal(take_while_lines(&c, &mut idx, max_len, |k| {
                c.get(k) == i.get(k) && b.get(k) != c.get(k)
            })));
        } else {
            let start = idx;
            while idx < max_len
                && b.get(idx) != c.get(idx)
                && b.get(idx) != i.get(idx)
                && c.get(idx) != i.get(idx)
            {
                idx += 1;
            }
            chunks.push(MergeChunk::Conflict(ConflictChunkState {
                id: conflict_id,
                base_lines: slice_range(&b, start, idx),
                current_lines: slice_range(&c, start, idx),
                incoming_lines: slice_range(&i, start, idx),
                resolution: ConflictResolution::Unresolved,
            }));
            conflict_id += 1;
        }
    }
    chunks
}

fn take_while_lines(
    src: &[String],
    idx: &mut usize,
    max_len: usize,
    pred: impl Fn(usize) -> bool,
) -> Vec<String> {
    let mut out = Vec::new();
    while *idx < max_len && pred(*idx) {
        if let Some(line) = src.get(*idx) {
            out.push(line.clone());
        }
        *idx += 1;
    }
    out
}

fn slice_range(src: &[String], start: usize, end: usize) -> Vec<String> {
    (start..end).filter_map(|k| src.get(k).cloned()).collect()
}
