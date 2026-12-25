// @author kongweiguang

//! Bounded UTF-8-safe intraline diff computation with CRLF normalization.

/// Maximum normalized line byte length admitted to token-level LCS comparison.
pub const MAX_INTRALINE_BYTES: usize = 2048;

/// Maximum token pair product admitted to the LCS dynamic-programming matrix.
const MAX_TOKEN_PRODUCT: usize = 16_384;

/// Maximum DP table cells (`(n + 1) * (m + 1)`) allocated for token-level LCS.
const MAX_DP_CELLS: usize = 20_000;

/// Highlighted changed slice within a single line, expressed as UTF-8 byte offsets.
///
/// Returned spans are guaranteed to lie on UTF-8 scalar boundaries, be non-empty
/// (`start_byte < end_byte`), sorted in ascending order, and non-overlapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IntralineSpan {
    /// Inclusive starting byte offset into the original line slice.
    pub start_byte: usize,
    /// Exclusive ending byte offset into the original line slice.
    pub end_byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Word,
    Whitespace,
    Single,
}

/// Computes changed UTF-8 byte spans between `old_line` and `new_line`.
///
/// Trailing `\r\n`, `\n`, or `\r` terminators are stripped before comparison so
/// CRLF and LF equivalents produce empty span lists while preserving exact byte
/// offsets for the remaining line content. Lines exceeding `MAX_INTRALINE_BYTES`
/// or `MAX_TOKEN_PRODUCT` fall back cleanly in linear time to marking the
/// differing middle interval (or whole line when prefix and suffix are empty).
#[must_use]
pub fn compute_intraline_diff(
    old_line: &str,
    new_line: &str,
) -> (Vec<IntralineSpan>, Vec<IntralineSpan>) {
    let old_norm = strip_line_ending(old_line);
    let new_norm = strip_line_ending(new_line);

    if old_norm == new_norm {
        return (Vec::new(), Vec::new());
    }

    let prefix = common_prefix_bytes(old_norm, new_norm);
    let old_tail = &old_norm[prefix..];
    let new_tail = &new_norm[prefix..];
    let suffix = common_suffix_bytes(old_tail, new_tail);
    let old_end = old_norm.len().saturating_sub(suffix);
    let new_end = new_norm.len().saturating_sub(suffix);

    if prefix == old_end && prefix == new_end {
        return (Vec::new(), Vec::new());
    }

    if old_norm.len() > MAX_INTRALINE_BYTES || new_norm.len() > MAX_INTRALINE_BYTES {
        return (single_span(prefix, old_end), single_span(prefix, new_end));
    }

    let old_mid = &old_norm[prefix..old_end];
    let new_mid = &new_norm[prefix..new_end];
    if old_mid.is_empty() || new_mid.is_empty() {
        return (single_span(prefix, old_end), single_span(prefix, new_end));
    }

    // Snap prefix/suffix outward to whole ASCII word boundaries so token LCS
    // highlights full identifiers (e.g. `beta`/`gamma`, `old_value`/`new_value`)
    // instead of clipping shared prefixes or suffixes inside a word.
    let prefix = snap_prefix_back(old_norm, new_norm, prefix);
    let suffix = snap_suffix_back(old_norm, new_norm, prefix, suffix);
    let old_end = old_norm.len().saturating_sub(suffix);
    let new_end = new_norm.len().saturating_sub(suffix);

    let old_tokens = tokenize(&old_norm[prefix..old_end], prefix);
    let new_tokens = tokenize(&new_norm[prefix..new_end], prefix);
    let product = old_tokens.len().saturating_mul(new_tokens.len());
    let dp_cells = old_tokens
        .len()
        .saturating_add(1)
        .saturating_mul(new_tokens.len().saturating_add(1));
    if product > MAX_TOKEN_PRODUCT || dp_cells > MAX_DP_CELLS {
        return (single_span(prefix, old_end), single_span(prefix, new_end));
    }

    lcs_token_spans(&old_tokens, &new_tokens)
}

/// Strips a single trailing line terminator (`\r\n`, `\n`, or `\r`) without shifting prefix offsets.
fn strip_line_ending(line: &str) -> &str {
    let without_lf = line.strip_suffix('\n').unwrap_or(line);
    without_lf.strip_suffix('\r').unwrap_or(without_lf)
}

/// Returns the longest common prefix byte length ending on a UTF-8 scalar boundary.
fn common_prefix_bytes(left: &str, right: &str) -> usize {
    left.char_indices()
        .zip(right.char_indices())
        .take_while(|((_, a), (_, b))| a == b)
        .map(|((index, ch), _)| index + ch.len_utf8())
        .last()
        .unwrap_or(0)
}

/// Returns the longest common suffix byte length starting on a UTF-8 scalar boundary.
fn common_suffix_bytes(left: &str, right: &str) -> usize {
    left.chars()
        .rev()
        .zip(right.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum::<usize>()
        .min(left.len())
        .min(right.len())
}

/// Walks `prefix` backward past a split ASCII word so token diffing keeps full identifiers.
fn snap_prefix_back(left: &str, right: &str, mut prefix: usize) -> usize {
    let Some(prev) = left[..prefix].chars().next_back() else {
        return prefix;
    };
    if classify_char(prev) != TokenKind::Word {
        return prefix;
    }
    let splits_word = matches!(
        left[prefix..].chars().next(),
        Some(ch) if classify_char(ch) == TokenKind::Word
    ) || matches!(
        right[prefix..].chars().next(),
        Some(ch) if classify_char(ch) == TokenKind::Word
    );
    if !splits_word {
        return prefix;
    }
    while let Some(ch) = left[..prefix].chars().next_back() {
        if classify_char(ch) != TokenKind::Word {
            break;
        }
        prefix -= ch.len_utf8();
    }
    prefix
}

/// Shrinks `suffix` past a split ASCII word so token diffing keeps full identifiers.
fn snap_suffix_back(left: &str, right: &str, prefix: usize, mut suffix: usize) -> usize {
    let left_end = left.len().saturating_sub(suffix);
    let right_end = right.len().saturating_sub(suffix);
    let Some(next) = left[left_end..].chars().next() else {
        return suffix;
    };
    if classify_char(next) != TokenKind::Word {
        return suffix;
    }
    let splits_word = matches!(
        left[prefix..left_end].chars().next_back(),
        Some(ch) if classify_char(ch) == TokenKind::Word
    ) || matches!(
        right[prefix..right_end].chars().next_back(),
        Some(ch) if classify_char(ch) == TokenKind::Word
    );
    if !splits_word {
        return suffix;
    }
    while suffix > 0 {
        let pos = left.len() - suffix;
        let Some(ch) = left[pos..].chars().next() else {
            break;
        };
        if classify_char(ch) != TokenKind::Word {
            break;
        }
        suffix -= ch.len_utf8();
    }
    suffix
}

/// Emits a one-element span vector when `start < end`, otherwise an empty vector.
fn single_span(start: usize, end: usize) -> Vec<IntralineSpan> {
    if start < end {
        vec![IntralineSpan {
            start_byte: start,
            end_byte: end,
        }]
    } else {
        Vec::new()
    }
}

/// Splits text into ASCII words, whitespace runs, ASCII punctuation, and individual non-ASCII scalars.
fn tokenize<'a>(text: &'a str, base_offset: usize) -> Vec<Token<'a>> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let kind = classify_char(ch);
        let mut end = start + ch.len_utf8();
        if kind != TokenKind::Single {
            while let Some(&(next_start, next_ch)) = chars.peek() {
                if classify_char(next_ch) != kind {
                    break;
                }
                end = next_start + next_ch.len_utf8();
                let _ = chars.next();
            }
        }
        tokens.push(Token {
            start: base_offset + start,
            end: base_offset + end,
            text: &text[start..end],
        });
    }
    tokens
}

fn classify_char(ch: char) -> TokenKind {
    if ch.is_ascii_alphanumeric() || ch == '_' {
        TokenKind::Word
    } else if ch.is_whitespace() {
        TokenKind::Whitespace
    } else {
        TokenKind::Single
    }
}

/// Runs bounded LCS over token slices and coalesces adjacent unmatched tokens.
fn lcs_token_spans(
    old_tokens: &[Token<'_>],
    new_tokens: &[Token<'_>],
) -> (Vec<IntralineSpan>, Vec<IntralineSpan>) {
    let n = old_tokens.len();
    let m = new_tokens.len();
    let cols = m + 1;
    let mut dp = vec![0_u32; (n + 1) * cols];

    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let value = if old_tokens[i].text == new_tokens[j].text {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
            dp[i * cols + j] = value;
        }
    }

    let mut old_matched = vec![false; n];
    let mut new_matched = vec![false; m];
    let mut i = 0;
    let mut j = 0;
    while i < n && j < m {
        if old_tokens[i].text == new_tokens[j].text {
            old_matched[i] = true;
            new_matched[j] = true;
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }

    (
        collect_unmatched_spans(old_tokens, &old_matched),
        collect_unmatched_spans(new_tokens, &new_matched),
    )
}

/// Converts unmatched token flags into sorted, non-overlapping, coalesced byte spans.
fn collect_unmatched_spans(tokens: &[Token<'_>], matched: &[bool]) -> Vec<IntralineSpan> {
    let mut spans: Vec<IntralineSpan> = Vec::new();
    for (token, is_matched) in tokens.iter().zip(matched.iter()) {
        if *is_matched || token.start >= token.end {
            continue;
        }
        if let Some(last) = spans.last_mut()
            && last.end_byte == token.start
        {
            last.end_byte = token.end;
            continue;
        }
        spans.push(IntralineSpan {
            start_byte: token.start,
            end_byte: token.end,
        });
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_spans_valid(line: &str, spans: &[IntralineSpan]) {
        let mut prev_end = 0;
        for span in spans {
            assert!(span.start_byte < span.end_byte, "empty span: {span:?}");
            assert!(span.end_byte <= line.len(), "span out of bounds: {span:?}");
            assert!(
                span.start_byte >= prev_end,
                "spans unsorted or overlapping: {spans:?}"
            );
            assert!(line.is_char_boundary(span.start_byte));
            assert!(line.is_char_boundary(span.end_byte));
            prev_end = span.end_byte;
        }
    }

    fn slice_all<'a>(line: &'a str, spans: &[IntralineSpan]) -> Vec<&'a str> {
        spans
            .iter()
            .map(|span| &line[span.start_byte..span.end_byte])
            .collect()
    }

    #[test]
    fn ascii_word_edit_highlights_only_changed_tokens() {
        let old = "let count = compute_alpha(item, old_value);";
        let new = "let total = compute_beta(item, new_value);";
        let (old_spans, new_spans) = compute_intraline_diff(old, new);
        assert_spans_valid(old, &old_spans);
        assert_spans_valid(new, &new_spans);
        assert_eq!(
            slice_all(old, &old_spans),
            vec!["count", "compute_alpha", "old_value"]
        );
        assert_eq!(
            slice_all(new, &new_spans),
            vec!["total", "compute_beta", "new_value"]
        );
    }

    #[test]
    fn cjk_edit_preserves_utf8_boundaries() {
        let old = "你好世界，修改前测试完成";
        let new = "你好世界，修改后测试完成";
        let (old_spans, new_spans) = compute_intraline_diff(old, new);
        assert_spans_valid(old, &old_spans);
        assert_spans_valid(new, &new_spans);
        assert_eq!(slice_all(old, &old_spans), vec!["前"]);
        assert_eq!(slice_all(new, &new_spans), vec!["后"]);

        let old_insert = "你好世界";
        let new_insert = "你好Rust世界";
        let (old_ins_spans, new_ins_spans) = compute_intraline_diff(old_insert, new_insert);
        assert_spans_valid(old_insert, &old_ins_spans);
        assert_spans_valid(new_insert, &new_ins_spans);
        assert!(old_ins_spans.is_empty());
        assert_eq!(slice_all(new_insert, &new_ins_spans), vec!["Rust"]);
    }

    #[test]
    fn pure_insertion_and_pure_deletion() {
        let (old_ins, new_ins) = compute_intraline_diff("", "inserted");
        assert!(old_ins.is_empty());
        assert_eq!(slice_all("inserted", &new_ins), vec!["inserted"]);

        let (old_del, new_del) = compute_intraline_diff("deleted", "");
        assert_eq!(slice_all("deleted", &old_del), vec!["deleted"]);
        assert!(new_del.is_empty());

        let old_mid = "fn main() {}";
        let new_mid = "fn main(args: &[str]) {}";
        let (old_mid_spans, new_mid_spans) = compute_intraline_diff(old_mid, new_mid);
        assert!(old_mid_spans.is_empty());
        assert_spans_valid(new_mid, &new_mid_spans);
        assert_eq!(slice_all(new_mid, &new_mid_spans), vec!["args: &[str]"]);
    }

    #[test]
    fn crlf_and_lf_lines_compare_equal() {
        let (old_spans, new_spans) = compute_intraline_diff("hello world\r\n", "hello world\n");
        assert!(old_spans.is_empty());
        assert!(new_spans.is_empty());

        let (old_cr, new_cr) = compute_intraline_diff("hello world\r", "hello world");
        assert!(old_cr.is_empty());
        assert!(new_cr.is_empty());

        let old_diff = "alpha beta\r\n";
        let new_diff = "alpha gamma\n";
        let (old_d, new_d) = compute_intraline_diff(old_diff, new_diff);
        assert_spans_valid(old_diff, &old_d);
        assert_spans_valid(new_diff, &new_d);
        assert_eq!(slice_all(old_diff, &old_d), vec!["beta"]);
        assert_eq!(slice_all(new_diff, &new_d), vec!["gamma"]);
    }

    #[test]
    fn oversized_minified_line_falls_back_cleanly_without_panic() {
        let prefix = "const data=[".to_owned() + &"1,".repeat(1100);
        let suffix = "2,".repeat(1100) + "];";
        let old = format!("{prefix}AAA{suffix}");
        let new = format!("{prefix}BBBB{suffix}");
        assert!(old.len() > MAX_INTRALINE_BYTES);
        assert!(new.len() > MAX_INTRALINE_BYTES);

        let (old_spans, new_spans) = compute_intraline_diff(&old, &new);
        assert_spans_valid(&old, &old_spans);
        assert_spans_valid(&new, &new_spans);
        assert_eq!(old_spans.len(), 1);
        assert_eq!(new_spans.len(), 1);
        assert_eq!(slice_all(&old, &old_spans), vec!["AAA"]);
        assert_eq!(slice_all(&new, &new_spans), vec!["BBBB"]);

        let old_utf8 = format!("{}你{}", "a".repeat(1500), "b".repeat(1500));
        let new_utf8 = format!("{}好{}", "a".repeat(1500), "b".repeat(1500));
        let (ou, nu) = compute_intraline_diff(&old_utf8, &new_utf8);
        assert_spans_valid(&old_utf8, &ou);
        assert_spans_valid(&new_utf8, &nu);
        assert_eq!(slice_all(&old_utf8, &ou), vec!["你"]);
        assert_eq!(slice_all(&new_utf8, &nu), vec!["好"]);
    }

    #[test]
    fn token_product_budget_falls_back_cleanly() {
        let old = "a,".repeat(400);
        let new = "b;".repeat(400);
        assert!(old.len() <= MAX_INTRALINE_BYTES);
        assert!(new.len() <= MAX_INTRALINE_BYTES);

        let (old_spans, new_spans) = compute_intraline_diff(&old, &new);
        assert_spans_valid(&old, &old_spans);
        assert_spans_valid(&new, &new_spans);
        assert_eq!(old_spans.len(), 1);
        assert_eq!(new_spans.len(), 1);
    }
}
