// @author kongweiguang

//! Differential and memory-layout checks for the progressive sparse index.

use super::*;
use crate::buffer::source::BackingSource;

#[derive(Debug)]
struct BytesSource(Vec<u8>);

impl BackingSource for BytesSource {
    /// Returns the number of bytes held by this reference source.
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    /// Copies a reference-source interval into the requested buffer.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.0.len());
        if start >= self.0.len() {
            return Ok(0);
        }
        let count = destination.len().min(self.0.len() - start);
        destination[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }

    /// Summarizes a valid reference-source range sequentially.
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        let from = usize::try_from(start).unwrap_or(self.0.len());
        let to = usize::try_from(end).unwrap_or(self.0.len());
        let text = std::str::from_utf8(self.0.get(from..to).unwrap_or_default())
            .map_err(std::io::Error::other)?;
        Ok(PieceSummary::from_utf8(text))
    }

    /// Checks whether one reference-source offset starts a UTF-8 scalar.
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        let at = usize::try_from(offset).unwrap_or(self.0.len());
        Ok(at <= self.0.len()
            && (at == 0 || at == self.0.len() || self.0[at] & 0b1100_0000 != 0b1000_0000))
    }
}

#[test]
fn storage_layout_matches_the_frozen_16_gib_budget() {
    let index = ProgressiveSparseIndex::new(16 * 1024 * 1024 * 1024)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(size_of::<CoarseBlock>(), 24);
    assert_eq!(index.aggregation_bytes().unwrap_or_default(), 66_624);
    assert_eq!(index.resident_bytes().unwrap_or_default(), 1_655_872);
}

#[test]
fn progressive_blocks_match_a_reference_summary_across_utf8_and_crlf_edges() {
    let text = format!("{}\r\n🦀λ{}", "a".repeat(256 * 1024 - 1), "z".repeat(24));
    let source = BytesSource(text.as_bytes().to_vec());
    let index =
        ProgressiveSparseIndex::new(text.len() as u64).unwrap_or_else(|error| panic!("{error}"));
    while !index.progress().is_ok_and(IndexProgress::is_complete) {
        index
            .index_next(&source)
            .unwrap_or_else(|error| panic!("{error:?}"));
    }
    assert_eq!(
        index.summary_if_ready(0, text.len() as u64),
        Some(PieceSummary::from_utf8(&text))
    );
    assert_eq!(index.total_line_breaks(), Some(1));
}
