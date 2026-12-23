// @author kongweiguang

//! Bounded 4 KiB micro-cache pages for local line-break lookup.

use std::collections::VecDeque;

use crate::buffer::index::SourceError;
use crate::buffer::index::{MAX_MICRO_CACHE_PAGES, MICRO_CACHE_STRIDE_BYTES};
use crate::buffer::source::{BackingSource, ReadClass};

const MICRO_ENTRIES_PER_PAGE: usize = MICRO_CACHE_STRIDE_BYTES as usize / 8;

#[derive(Debug)]
struct MicroCachePage {
    page_number: u32,
    line_breaks_and_edges: Box<[u32; MICRO_ENTRIES_PER_PAGE]>,
}

/// FIFO cache that holds no more than 1,024 fixed 2,048-byte summary payloads.
#[derive(Debug, Default)]
pub(super) struct MicroCache {
    pages: VecDeque<MicroCachePage>,
}

impl MicroCache {
    /// Reads and stores one page, replacing an existing key or evicting the oldest page.
    pub(super) fn cache_page(
        &mut self,
        source: &dyn BackingSource,
        total_bytes: u64,
        page_number: u64,
    ) -> Result<(), SourceError> {
        let byte_offset = page_number
            .checked_mul(MICRO_CACHE_STRIDE_BYTES)
            .ok_or(SourceError::Io)?;
        if byte_offset >= total_bytes {
            return Err(SourceError::Io);
        }
        let page_number = u32::try_from(page_number).map_err(|_| SourceError::Io)?;
        let wanted = (total_bytes - byte_offset).min(MICRO_CACHE_STRIDE_BYTES) as usize;
        let mut bytes = vec![0_u8; wanted];
        let mut copied = 0;
        while copied < wanted {
            let count = source
                .read_at_with_class(
                    byte_offset + copied as u64,
                    &mut bytes[copied..],
                    ReadClass::Interactive,
                )
                .map_err(|_| SourceError::Io)?;
            if count == 0 {
                return Err(SourceError::Io);
            }
            copied += count;
        }
        let mut line_breaks_and_edges = Box::new([0_u32; MICRO_ENTRIES_PER_PAGE]);
        let mut previous_cr = false;
        for (index, chunk) in bytes.chunks(8).enumerate() {
            let starts_lf = chunk.first() == Some(&b'\n');
            let mut breaks = 0_u32;
            for byte in chunk {
                if *byte == b'\r' || (*byte == b'\n' && !previous_cr) {
                    breaks += 1;
                }
                previous_cr = *byte == b'\r';
            }
            line_breaks_and_edges[index] =
                breaks | (u32::from(starts_lf) << 8) | (u32::from(previous_cr) << 9);
        }
        if let Some(existing) = self
            .pages
            .iter_mut()
            .find(|page| page.page_number == page_number)
        {
            existing.line_breaks_and_edges = line_breaks_and_edges;
            return Ok(());
        }
        if self.pages.len() == MAX_MICRO_CACHE_PAGES {
            self.pages.pop_front();
        }
        self.pages.push_back(MicroCachePage {
            page_number,
            line_breaks_and_edges,
        });
        Ok(())
    }

    /// Returns the fixed summary payload currently resident in the micro-cache.
    pub(super) fn resident_bytes(&self) -> usize {
        self.pages.len() * MICRO_ENTRIES_PER_PAGE * size_of::<u32>()
    }
}
