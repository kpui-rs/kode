// @author kongweiguang
#![deny(unsafe_code)]

//! Non-mutating cross-file Replace Preview builder backed by `ReplaceSnapshot` spans.
//!
//! Produces exact before/after preview lines per file before `execute_global_replace`
//! performs guarded atomic writes or dirty-buffer undo transactions.

use std::collections::BTreeMap;
use std::fs;

use crate::search_panel::replace_regex::ReplacementTemplate;
use super::types::{ReplaceMatchSpan, ReplaceSnapshot};

/// Live per-row old -> new preview rendered inside the floating Replace in Files modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModalRowReplacePreview {
    pub(crate) old_text: String,
    pub(crate) new_text: String,
}

/// Matching options controlling capture-group replacement preview expansion and casing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplacePreviewOptions {
    pub(crate) case_sensitive: bool,
    pub(crate) is_regex: bool,
    pub(crate) preserve_case: bool,
}

/// Builds a live capture-group replacement preview for one hit row in Replace in Files.
#[must_use]
pub(crate) fn build_modal_row_replace_preview(
    pattern: &str,
    replacement: &str,
    matched_text: &str,
    options: ReplacePreviewOptions,
) -> ModalRowReplacePreview {
    let template = ReplacementTemplate::new(pattern, replacement, options);
    ModalRowReplacePreview {
        old_text: matched_text.to_owned(),
        new_text: template.resolve(matched_text),
    }
}

/// One line-level before/after diff entry inside a cross-file replace preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplaceLineDiff {
    pub(crate) line: u64,
    pub(crate) before: String,
    pub(crate) after: String,
}

/// Preview metadata and line diffs for a single file affected by global replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplaceFilePreview {
    pub(crate) relative_path: String,
    pub(crate) match_count: usize,
    pub(crate) open_dirty: bool,
    pub(crate) diffs: Vec<ReplaceLineDiff>,
}

/// Complete cross-file replace preview summary computed without mutating disk or buffers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplacePreviewSummary {
    pub(crate) files: Vec<ReplaceFilePreview>,
    pub(crate) total_files: usize,
    pub(crate) total_matches: usize,
}

/// Builds a pure literal before/after preview across all captured `ReplaceSnapshot` entries.
pub(crate) fn build_replace_preview(
    snapshots: &[ReplaceSnapshot],
    replacement: &str,
) -> ReplacePreviewSummary {
    let template = ReplacementTemplate::literal(replacement);
    build_replace_preview_with_template(snapshots, &template)
}

/// Builds a pure template-expanded before/after preview matching `execute_global_replace_with_template`.
pub(crate) fn build_replace_preview_with_template(
    snapshots: &[ReplaceSnapshot],
    template: &ReplacementTemplate,
) -> ReplacePreviewSummary {
    let mut summary = ReplacePreviewSummary::default();
    for snapshot in snapshots {
        let Ok(raw) = fs::read_to_string(&snapshot.canonical_path) else {
            continue;
        };
        let diffs = compute_line_diffs(&raw, &snapshot.matches, template);
        if diffs.is_empty() {
            continue;
        }
        summary.total_files = summary.total_files.saturating_add(1);
        summary.total_matches = summary.total_matches.saturating_add(snapshot.matches.len());
        summary.files.push(ReplaceFilePreview {
            relative_path: snapshot.relative_path.clone(),
            match_count: snapshot.matches.len(),
            open_dirty: snapshot.open_dirty,
            diffs,
        });
    }
    summary
}

/// Applies all `matches` inside `source` grouped by 1-based line number using `template`.
fn compute_line_diffs(
    source: &str,
    matches: &[ReplaceMatchSpan],
    template: &ReplacementTemplate,
) -> Vec<ReplaceLineDiff> {
    let mut line_starts: Vec<usize> = vec![0];
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    let mut by_line: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for span in matches {
        if span.start_byte > span.end_byte || span.end_byte > source.len() {
            continue;
        }
        let line_idx = line_starts
            .partition_point(|&start| start <= span.start_byte)
            .saturating_sub(1);
        let line_start = line_starts[line_idx];
        let line_end = line_starts
            .get(line_idx + 1)
            .map_or(source.len(), |&next| next);
        if span.end_byte > line_end {
            continue;
        }
        by_line
            .entry(line_idx)
            .or_default()
            .push((span.start_byte - line_start, span.end_byte - line_start));
    }
    let mut diffs = Vec::with_capacity(by_line.len());
    for (line_idx, mut spans) in by_line {
        let line_start = line_starts[line_idx];
        let line_end = line_starts
            .get(line_idx + 1)
            .map_or(source.len(), |&next| next);
        let before_raw = source[line_start..line_end].trim_end_matches(['\r', '\n']);
        spans.sort_by_key(|b| std::cmp::Reverse(b.0));
        let mut after = before_raw.to_owned();
        for (s, e) in spans {
            if e <= after.len() && after.is_char_boundary(s) && after.is_char_boundary(e) {
                let resolved = template.resolve(&after[s..e]);
                after.replace_range(s..e, &resolved);
            }
        }
        diffs.push(ReplaceLineDiff {
            line: (line_idx as u64) + 1,
            before: before_raw.to_owned(),
            after,
        });
    }
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search_panel::replace::capture_file_snapshot;

    #[test]
    fn preview_computes_exact_before_after_lines_without_touching_disk() {
        let root = std::env::temp_dir().join(format!(
            "kode-replace-preview-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::create_dir_all(&root);
        let file = root.join("sample.rs");
        let content = "let old = 1;\nlet keep = 2;\nlet sum = old + old;\n";
        fs::write(&file, content).unwrap_or_else(|e| panic!("write failed: {e}"));
        let canonical_root = fs::canonicalize(&root).unwrap_or_else(|e| panic!("canon: {e}"));

        let spans = vec![
            ReplaceMatchSpan { start_byte: 4, end_byte: 7, expected_text: "old".to_owned() },
            ReplaceMatchSpan { start_byte: 37, end_byte: 40, expected_text: "old".to_owned() },
            ReplaceMatchSpan { start_byte: 43, end_byte: 46, expected_text: "old".to_owned() },
        ];
        let snap = capture_file_snapshot(&canonical_root, 1, "sample.rs", spans, None)
            .unwrap_or_else(|e| panic!("snapshot failed: {e:?}"));
        let preview = build_replace_preview(&[snap], "new_val");
        assert_eq!(preview.total_files, 1);
        assert_eq!(preview.total_matches, 3);
        assert_eq!(preview.files[0].diffs.len(), 2);
        assert_eq!(preview.files[0].diffs[0].line, 1);
        assert_eq!(preview.files[0].diffs[0].before, "let old = 1;");
        assert_eq!(preview.files[0].diffs[0].after, "let new_val = 1;");
        assert_eq!(preview.files[0].diffs[1].line, 3);
        assert_eq!(preview.files[0].diffs[1].after, "let sum = new_val + new_val;");
        // Disk must stay strictly unchanged during preview.
        assert_eq!(fs::read_to_string(&file).unwrap_or_default(), content);
        let _ = fs::remove_dir_all(&root);
    }
}
