// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded 4-page (`256 KiB`) LRU cache, byte-order inspector, and offset parser for Hex views.

use std::collections::VecDeque;

use super::{HEX_PAGE_BYTES, HexError, HexPage, HexViewer};

/// Hard ceiling of resident 64 KiB pages (`4 * 64 KiB = 256 KiB`).
pub const MAX_HEX_RESIDENT_PAGES: usize = 4;

/// Decoded little-endian inspector values starting at the selected byte offset.
#[derive(Clone, Debug, PartialEq)]
pub struct HexByteInspection {
    /// Unsigned 8-bit value.
    pub u8_val: u8,
    /// Signed 16-bit little-endian value, when at least 2 bytes are available.
    pub i16_le: Option<i16>,
    /// Unsigned 32-bit little-endian value, when at least 4 bytes are available.
    pub u32_le: Option<u32>,
    /// 32-bit IEEE float little-endian value, when at least 4 bytes are available.
    pub f32_le: Option<f32>,
    /// First decoded UTF-8 character preview, if valid.
    pub utf8_char: Option<char>,
}

/// Decodes byte-order inspection values at `bytes[0..]`.
#[must_use]
pub fn inspect_bytes(bytes: &[u8]) -> Option<HexByteInspection> {
    let u8_val = *bytes.first()?;
    let i16_le = bytes.get(..2).map(|b| i16::from_le_bytes([b[0], b[1]]));
    let u32_le = bytes
        .get(..4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let f32_le = bytes
        .get(..4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let utf8_char = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.chars().next())
        .or_else(|| (u8_val.is_ascii()).then_some(char::from(u8_val)));
    Some(HexByteInspection {
        u8_val,
        i16_le,
        u32_le,
        f32_le,
        utf8_char,
    })
}

/// Parses a `Ctrl+G` jump target supporting decimal (`4096`) and `0x` hex (`0x40000`).
#[must_use]
pub fn parse_hex_offset(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else {
        trimmed.parse::<u64>().ok()
    }
}

/// Seek-backed [`HexViewer`] wrapped in a strict `<= 4`-page (`256 KiB`) LRU cache.
#[derive(Debug)]
pub struct PagedHexCache {
    viewer: HexViewer,
    lru: VecDeque<(u64, HexPage)>,
}

impl PagedHexCache {
    /// Creates an empty 4-page LRU cache around `viewer`.
    #[must_use]
    pub fn new(viewer: HexViewer) -> Self {
        Self {
            viewer,
            lru: VecDeque::with_capacity(MAX_HEX_RESIDENT_PAGES),
        }
    }

    /// Returns total logical file size in bytes.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.viewer.len()
    }

    /// Reports whether the underlying source is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.viewer.is_empty()
    }

    /// Returns the number of currently resident `64 KiB` pages (always `<= 4`).
    #[must_use]
    pub fn resident_pages(&self) -> usize {
        self.lru.len()
    }

    /// Returns the page at `page_index`, promoting hits and evicting LRU past 4 pages.
    pub fn read_page_lru(&mut self, page_index: u64) -> Result<Option<&HexPage>, HexError> {
        if let Some(pos) = self.lru.iter().position(|(idx, _)| *idx == page_index) {
            if let Some(entry) = self.lru.remove(pos) {
                self.lru.push_back(entry);
            }
            return Ok(self.lru.back().map(|(_, p)| p));
        }
        let Some(page) = self.viewer.read_page(page_index)? else {
            return Ok(None);
        };
        if self.lru.len() >= MAX_HEX_RESIDENT_PAGES {
            self.lru.pop_front();
        }
        self.lru.push_back((page_index, page));
        Ok(self.lru.back().map(|(_, p)| p))
    }

    /// Returns the page containing byte `offset` using the bounded LRU cache.
    pub fn read_at_offset(&mut self, offset: u64) -> Result<Option<(&HexPage, usize)>, HexError> {
        if offset >= self.viewer.len() {
            return Ok(None);
        }
        let page_index = offset / (HEX_PAGE_BYTES as u64);
        let in_page = usize::try_from(offset % (HEX_PAGE_BYTES as u64))
            .map_err(|_| HexError::InvalidRange)?;
        let Some(page) = self.read_page_lru(page_index)? else {
            return Ok(None);
        };
        Ok(Some((page, in_page)))
    }

    /// Drops all cached pages immediately (e.g., on tab close or memory pressure).
    pub fn clear(&mut self) {
        self.lru.clear();
    }
}
