// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded, cluster-safe grapheme counting, seeking, and boundary stepping over `TextBuffer`.

use kode_buffer::{ByteOffset, TextBuffer};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::util::floor_utf8_boundary;

/// Bounded forward/backward chunk size for streaming grapheme scans.
const CHUNK_BYTES: usize = 4 * 1024;
/// Initial local window size when stepping across a single grapheme boundary.
const INITIAL_BOUNDARY_WINDOW: u64 = 256;
/// Hard cap on a single contiguous grapheme cluster scan to bound memory use.
pub(crate) const MAX_SINGLE_CLUSTER_BYTES: u64 = 1024 * 1024;

/// Counts exact extended grapheme clusters in `[start, end)` using bounded chunk reads.
pub(crate) fn grapheme_column_on_range(buffer: &TextBuffer, start: u64, end: u64) -> usize {
    if end <= start {
        return 0;
    }
    let mut pos = start;
    let mut count = 0_usize;
    let mut carry = String::new();
    while pos < end {
        let Some((chunk, consumed)) = read_utf8_chunk(buffer, pos, end, CHUNK_BYTES) else {
            return count.saturating_add(usize::try_from(end.saturating_sub(pos)).unwrap_or(0));
        };
        if consumed == 0 {
            break;
        }
        pos = pos.saturating_add(consumed);
        let at_eof = pos >= end;
        if carry.is_empty() && is_plain_ascii(&chunk) {
            if at_eof {
                return count.saturating_add(chunk.len());
            }
            let safe = chunk.len().saturating_sub(1);
            count = count.saturating_add(safe);
            carry.push_str(&chunk[safe..]);
            continue;
        }
        carry.push_str(&chunk);
        let bounds = compute_grapheme_boundaries(&carry);
        if at_eof {
            return count.saturating_add(bounds.len().saturating_sub(1));
        }
        if let Some(drain_idx) = safe_drain_count(&carry, &bounds) {
            count = count.saturating_add(drain_idx);
            carry.drain(..bounds[drain_idx]);
        } else if carry.len() as u64 >= MAX_SINGLE_CLUSTER_BYTES {
            let forced = bounds.len().saturating_sub(1).max(1);
            let drain_byte = bounds.get(forced).copied().unwrap_or(carry.len());
            count = count.saturating_add(forced);
            carry.drain(..drain_byte);
        }
    }
    if !carry.is_empty() {
        let bounds = compute_grapheme_boundaries(&carry);
        count = count.saturating_add(bounds.len().saturating_sub(1));
    }
    count
}

/// Resolves a 0-based grapheme column in `[start, end]` without splitting clusters.
///
/// Returns `(byte_offset, actual_grapheme_col)` where `actual_grapheme_col <= target_col`.
pub(crate) fn offset_at_grapheme_col(
    buffer: &TextBuffer,
    start: u64,
    end: u64,
    target_col: usize,
) -> (u64, usize) {
    if target_col == 0 || end <= start {
        return (start, 0);
    }
    let mut pos = start;
    let mut counted = 0_usize;
    let mut carry_start = start;
    let mut carry = String::new();
    while pos < end {
        let Some((chunk, consumed)) = read_utf8_chunk(buffer, pos, end, CHUNK_BYTES) else {
            return (end, counted);
        };
        if consumed == 0 {
            break;
        }
        pos = pos.saturating_add(consumed);
        let at_eof = pos >= end;
        if carry.is_empty() && is_plain_ascii(&chunk) {
            let safe = if at_eof {
                chunk.len()
            } else {
                chunk.len().saturating_sub(1)
            };
            if counted.saturating_add(safe) >= target_col {
                let rel = target_col.saturating_sub(counted);
                return (carry_start.saturating_add(rel as u64), target_col);
            }
            counted = counted.saturating_add(safe);
            carry_start = carry_start.saturating_add(safe as u64);
            if !at_eof {
                carry.push_str(&chunk[safe..]);
            }
            continue;
        }
        carry.push_str(&chunk);
        let bounds = compute_grapheme_boundaries(&carry);
        if at_eof {
            let total = bounds.len().saturating_sub(1);
            if counted.saturating_add(total) >= target_col {
                let idx = target_col.saturating_sub(counted);
                return (carry_start.saturating_add(bounds[idx] as u64), target_col);
            }
            return (end, counted.saturating_add(total));
        }
        if let Some(drain_idx) = safe_drain_count(&carry, &bounds) {
            if counted.saturating_add(drain_idx) >= target_col {
                let idx = target_col.saturating_sub(counted);
                return (carry_start.saturating_add(bounds[idx] as u64), target_col);
            }
            counted = counted.saturating_add(drain_idx);
            carry_start = carry_start.saturating_add(bounds[drain_idx] as u64);
            carry.drain(..bounds[drain_idx]);
        } else if carry.len() as u64 >= MAX_SINGLE_CLUSTER_BYTES {
            let forced = bounds.len().saturating_sub(1).max(1);
            if counted.saturating_add(forced) >= target_col {
                let idx = target_col
                    .saturating_sub(counted)
                    .min(bounds.len().saturating_sub(1));
                return (carry_start.saturating_add(bounds[idx] as u64), target_col);
            }
            let drain_byte = bounds.get(forced).copied().unwrap_or(carry.len());
            counted = counted.saturating_add(forced);
            carry_start = carry_start.saturating_add(drain_byte as u64);
            carry.drain(..drain_byte);
        }
    }
    if !carry.is_empty() {
        let bounds = compute_grapheme_boundaries(&carry);
        let total = bounds.len().saturating_sub(1);
        if counted.saturating_add(total) >= target_col {
            let idx = target_col.saturating_sub(counted);
            return (carry_start.saturating_add(bounds[idx] as u64), target_col);
        }
        return (end, counted.saturating_add(total));
    }
    (end, counted)
}

/// Steps backward by one CRLF unit or complete Unicode grapheme cluster without splitting it.
pub(crate) fn prev_editing_boundary(buffer: &TextBuffer, offset: u64) -> u64 {
    if offset == 0 {
        return 0;
    }
    let tail_start = offset.saturating_sub(2);
    if let Ok(tail) = buffer.read_range(ByteOffset(tail_start), ByteOffset(offset)) {
        if tail == b"\r\n" {
            return offset.saturating_sub(2);
        }
        if tail.last() == Some(&b'\n') {
            return offset.saturating_sub(1);
        }
    }
    let mut window = INITIAL_BOUNDARY_WINDOW;
    loop {
        let raw_start = offset.saturating_sub(window);
        let win_start = floor_utf8_boundary(buffer, raw_start).unwrap_or(0);
        let Ok(bytes) = buffer.read_range(ByteOffset(win_start), ByteOffset(offset)) else {
            return floor_utf8_boundary(buffer, offset - 1).unwrap_or(0);
        };
        let (slice_start, slice_bytes, hit_line_start) =
            if let Some(pos) = bytes.iter().rposition(|b| *b == b'\n') {
                let after = pos.saturating_add(1);
                (
                    win_start.saturating_add(after as u64),
                    &bytes[after..],
                    true,
                )
            } else {
                (win_start, bytes.as_slice(), win_start == 0)
            };
        if let Ok(text) = std::str::from_utf8(slice_bytes) {
            let bounds = compute_grapheme_boundaries(text);
            let confirmed = hit_line_start || prev_boundary_is_confirmed(text, &bounds);
            if confirmed && bounds.len() >= 2 {
                return slice_start.saturating_add(bounds[bounds.len() - 2] as u64);
            }
            if (win_start == 0 || window >= MAX_SINGLE_CLUSTER_BYTES) && bounds.len() >= 2 {
                return slice_start.saturating_add(bounds[bounds.len() - 2] as u64);
            }
        }
        if win_start == 0 || window >= MAX_SINGLE_CLUSTER_BYTES {
            return floor_utf8_boundary(buffer, offset - 1).unwrap_or(0);
        }
        window = window.saturating_mul(4).min(MAX_SINGLE_CLUSTER_BYTES);
    }
}

/// Steps forward by one CRLF unit or complete Unicode grapheme cluster without splitting it.
pub(crate) fn next_editing_boundary(buffer: &TextBuffer, offset: u64, doc_len: u64) -> u64 {
    if offset >= doc_len {
        return doc_len;
    }
    let head_end = offset.saturating_add(2).min(doc_len);
    if let Ok(head) = buffer.read_range(ByteOffset(offset), ByteOffset(head_end)) {
        if head == b"\r\n" {
            return offset.saturating_add(2).min(doc_len);
        }
        if head.first() == Some(&b'\n') {
            return offset.saturating_add(1).min(doc_len);
        }
    }
    let mut window = INITIAL_BOUNDARY_WINDOW;
    loop {
        let win_end = offset.saturating_add(window).min(doc_len);
        let Ok(bytes) = buffer.read_range(ByteOffset(offset), ByteOffset(win_end)) else {
            return next_utf8_boundary(buffer, offset, doc_len);
        };
        let (slice_bytes, hit_line_end) = if let Some(pos) = bytes.iter().position(|b| *b == b'\n')
        {
            (&bytes[..pos], true)
        } else {
            (bytes.as_slice(), win_end >= doc_len)
        };
        let valid_len = match std::str::from_utf8(slice_bytes) {
            Ok(valid) => valid.len(),
            Err(error) => error.valid_up_to(),
        };
        if let Ok(text) = std::str::from_utf8(&slice_bytes[..valid_len]) {
            let bounds = compute_grapheme_boundaries(text);
            let confirmed = hit_line_end || next_boundary_is_confirmed(text, &bounds);
            if confirmed && bounds.len() >= 2 {
                return offset.saturating_add(bounds[1] as u64).min(doc_len);
            }
            if (win_end >= doc_len || window >= MAX_SINGLE_CLUSTER_BYTES) && bounds.len() >= 2 {
                return offset.saturating_add(bounds[1] as u64).min(doc_len);
            }
        }
        if win_end >= doc_len || window >= MAX_SINGLE_CLUSTER_BYTES {
            return next_utf8_boundary(buffer, offset, doc_len);
        }
        window = window.saturating_mul(4).min(MAX_SINGLE_CLUSTER_BYTES);
    }
}

/// Steps forward by one UTF-8 scalar boundary using at most 4 bytes.
fn next_utf8_boundary(buffer: &TextBuffer, offset: u64, doc_len: u64) -> u64 {
    for step in 1..=4_u64 {
        let candidate = offset.saturating_add(step).min(doc_len);
        if buffer
            .is_boundary(ByteOffset(candidate))
            .ok()
            .unwrap_or(false)
        {
            return candidate;
        }
        if candidate == doc_len {
            return doc_len;
        }
    }
    doc_len
}

/// Reads a UTF-8 aligned chunk starting at `start`, extending up to 3 bytes if split mid-scalar.
fn read_utf8_chunk(
    buffer: &TextBuffer,
    start: u64,
    limit_end: u64,
    target_len: usize,
) -> Option<(String, u64)> {
    let base_end = start.saturating_add(target_len as u64).min(limit_end);
    let mut bytes = buffer
        .read_range(ByteOffset(start), ByteOffset(base_end))
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    if let Err(error) = std::str::from_utf8(&bytes)
        && error.error_len().is_none()
        && base_end < limit_end
    {
        let extra_end = base_end.saturating_add(3).min(limit_end);
        if let Ok(extra) = buffer.read_range(ByteOffset(base_end), ByteOffset(extra_end)) {
            bytes.extend_from_slice(&extra);
        }
    }
    match std::str::from_utf8(&bytes) {
        Ok(valid) => Some((valid.to_string(), bytes.len() as u64)),
        Err(error) => {
            let valid_len = error.valid_up_to();
            if valid_len == 0 {
                return None;
            }
            let valid = &bytes[..valid_len];
            let text = std::str::from_utf8(valid).ok()?;
            Some((text.to_string(), valid_len as u64))
        }
    }
}

/// Returns whether a string contains only non-line-break ASCII bytes.
fn is_plain_ascii(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte < 0x80 && byte != b'\r' && byte != b'\n')
}

/// Returns how many leading clusters in `carry` are confirmed independent of future bytes.
fn safe_drain_count(carry: &str, bounds: &[usize]) -> Option<usize> {
    if bounds.len() < 3 {
        return None;
    }
    let mut idx = bounds.len() - 2;
    while idx > 0 {
        let cluster = &carry[bounds[idx - 1]..bounds[idx]];
        if is_join_sensitive(cluster) {
            idx -= 1;
        } else {
            break;
        }
    }
    (idx > 0).then_some(idx)
}

/// Returns whether `bounds[bounds.len() - 2]` is safely isolated from earlier window truncation.
fn prev_boundary_is_confirmed(text: &str, bounds: &[usize]) -> bool {
    if bounds.len() < 3 {
        return false;
    }
    let target_cluster = &text[bounds[bounds.len() - 2]..bounds[bounds.len() - 1]];
    let _ = target_cluster.chars().any(is_backward_sensitive_char);
    // Only confirm a backward boundary once a plain grounding anchor precedes the candidate
    // cluster so truncated Extend/ZWJ/RI/pictographic chains always expand the window.
    bounds
        .windows(2)
        .take(bounds.len() - 2)
        .any(|pair| is_plain_anchor_cluster(&text[pair[0]..pair[1]]))
}

/// Finds the smallest confirmed grapheme boundary in `[raw_target, limit]` without splitting
/// a cluster that straddles `raw_target`.
pub(crate) fn ceil_grapheme_boundary(
    buffer: &TextBuffer,
    line_start: u64,
    raw_target: u64,
    limit: u64,
) -> u64 {
    if raw_target <= line_start {
        return line_start;
    }
    if raw_target >= limit {
        return limit;
    }
    let anchor_start = find_confirmed_anchor_before(buffer, line_start, raw_target);
    let mut forward_window = INITIAL_BOUNDARY_WINDOW;
    loop {
        let fwd_end = raw_target.saturating_add(forward_window).min(limit);
        let Ok(bytes) = buffer.read_range(ByteOffset(anchor_start), ByteOffset(fwd_end)) else {
            return next_utf8_boundary(buffer, raw_target, limit);
        };
        let valid_len = match std::str::from_utf8(&bytes) {
            Ok(valid) => valid.len(),
            Err(error) => error.valid_up_to(),
        };
        let Ok(text) = std::str::from_utf8(&bytes[..valid_len]) else {
            return next_utf8_boundary(buffer, raw_target, limit);
        };
        let bounds = compute_grapheme_boundaries(text);
        let target_rel = raw_target.saturating_sub(anchor_start) as usize;
        if let Some(pos) = bounds.iter().position(|&b| b >= target_rel) {
            let at_limit = fwd_end >= limit || forward_window >= MAX_SINGLE_CLUSTER_BYTES;
            let confirmed = at_limit
                || (pos + 1 < bounds.len()
                    && is_plain_anchor_cluster(&text[bounds[pos]..bounds[pos + 1]]));
            if confirmed {
                return anchor_start.saturating_add(bounds[pos] as u64).min(limit);
            }
        }
        if fwd_end >= limit || forward_window >= MAX_SINGLE_CLUSTER_BYTES {
            return limit;
        }
        forward_window = forward_window
            .saturating_mul(4)
            .min(MAX_SINGLE_CLUSTER_BYTES);
    }
}

/// Locates a confirmed plain-anchor cluster start at or before `offset` within `line_start..`.
fn find_confirmed_anchor_before(buffer: &TextBuffer, line_start: u64, offset: u64) -> u64 {
    let mut window = INITIAL_BOUNDARY_WINDOW;
    loop {
        let raw_start = offset.saturating_sub(window).max(line_start);
        let win_start = floor_utf8_boundary(buffer, raw_start)
            .unwrap_or(line_start)
            .max(line_start);
        let Ok(bytes) = buffer.read_range(ByteOffset(win_start), ByteOffset(offset)) else {
            return line_start;
        };
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let bounds = compute_grapheme_boundaries(text);
            if let Some(pair) = bounds
                .windows(2)
                .rev()
                .find(|pair| is_plain_anchor_cluster(&text[pair[0]..pair[1]]))
            {
                return win_start.saturating_add(pair[0] as u64);
            }
        }
        if win_start <= line_start || window >= MAX_SINGLE_CLUSTER_BYTES {
            return line_start;
        }
        window = window.saturating_mul(4).min(MAX_SINGLE_CLUSTER_BYTES);
    }
}

/// Returns whether `bounds[1]` is safely isolated from later window truncation.
fn next_boundary_is_confirmed(text: &str, bounds: &[usize]) -> bool {
    if bounds.len() < 3 {
        return false;
    }
    let first = &text[bounds[0]..bounds[1]];
    let second = &text[bounds[1]..bounds[2]];
    !is_join_sensitive(first) && !is_join_sensitive(second)
}

/// Returns whether a cluster starts with a scalar that reliably breaks backward chaining.
///
/// Any cluster containing ZWJ or RI, or starting outside plain printable ASCII and BMP
/// letters/ideographs, is treated as non-grounding so backward scans expand to safe context.
fn is_plain_anchor_cluster(cluster: &str) -> bool {
    let Some(first) = cluster.chars().next() else {
        return false;
    };
    if is_join_sensitive(cluster) {
        return false;
    }
    if first.is_ascii() {
        return first >= ' ' && first != '\x7f';
    }
    matches!(
        first,
        '\u{00C0}'..='\u{02AF}'
            | '\u{0370}'..='\u{052F}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{4E00}'..='\u{9FFF}'
    )
}

/// Returns whether a scalar participates in backward-dependent grapheme rules.
fn is_backward_sensitive_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200D}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{1F1E6}'..='\u{1F1FF}'
            | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{1F300}'..='\u{1FAFF}'
    )
}

/// Returns whether a cluster contains regional indicators or ZWJ characters that depend on neighbors.
fn is_join_sensitive(cluster: &str) -> bool {
    cluster
        .chars()
        .any(|ch| matches!(ch, '\u{1F1E6}'..='\u{1F1FF}' | '\u{200D}'))
}
